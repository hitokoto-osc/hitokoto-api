// The primary process: loads the config, starts the cron child and the
// HTTP workers. Modules that read the config when they are evaluated are
// imported after it is loaded.
import type { ChildProcess } from 'node:child_process'
import chalk from 'chalk'
import nconf from 'nconf'
import {
  messages,
  prepareStartup,
  sentencesConfig,
} from '@hitokoto/sentence-store'
import Cache from './src/cache.ts'
import { parse } from './src/commander.ts'
import logging from './src/logger.ts'
import { DATA_DIR } from './src/paths.ts'
import * as preStart from './src/prestart.ts'
import { ProcessInteract, staticProcess } from './src/process.ts'

preStart.check() // Check Env
// Read Command
const { opts } = parse()
// PreStart
preStart.loadAsync(opts.config_file || null, false, opts.dev).then(async () => {
  const { logger } = logging
  if (opts.dev) {
    logger.verbose(
      chalk.yellowBright('[debug] you are running at Development mode.'),
    )
  }
  // Load childProcesses
  let childProcessList: Array<{ instance: ChildProcess; name: string }> = []
  async function registerProcesses() {
    const { processes: processesMap, receivers } = await import(
      './adapter/processes.ts'
    )
    const processesToStart: typeof processesMap = []
    const isDev = opts.dev
    processesMap.forEach((process) => {
      if (
        (process.isDev && isDev) ||
        (process.isProd && !isDev) ||
        (!process.isDev && !process.isDev)
      ) {
        processesToStart.push(process)
      }
    })
    processesToStart.forEach((v) =>
      staticProcess().spawnProcess(v.path, v.name, v.messageListener),
    )
    childProcessList = staticProcess().ProcessList

    // load receivers
    const processInteract = new ProcessInteract(receivers)
    processInteract.register()
  }

  // Sentences (doc#79 Q26): start from a local snapshot when there is one;
  // only without any, sync first (with retries) and fail if that fails
  async function prepareSentences() {
    const config = sentencesConfig((key) => nconf.get(key), DATA_DIR)
    const { pointer, synced } = await prepareStartup({ ...config, logger })
    logger.info(
      `[sentences] serving v${pointer.bundle_version} from ${pointer.dir}` +
        (synced ? ' (just synced)' : ''),
    )
  }

  // Web Server Master
  const primary = await import('./src/http/primary.ts')
  const { startWorkersPool, WorkersBridge } = primary

  function reportSentenceLoads() {
    const bridge = WorkersBridge.messages
    bridge.onMessage(messages.LOADED, (data, from) => {
      logger.verbose(
        `[sentences] worker ${from} serves ${data.dir} (${data.total} sentences, built in ${data.ms}ms)`,
      )
    })
    bridge.onMessage(messages.LOAD_FAILED, (data, from) => {
      logger.error(
        `[sentences] worker ${from} could not load ${data.dir} (${data.code}): ${data.message}; it keeps its current sentences`,
      )
    })
  }

  function notifyChildProcessesExit() {
    try {
      primary.saveRequestsSync()
    } catch (err) {
      logger.error(`[requests] could not save the totals: ${err}`)
    }
    childProcessList.forEach((child) => {
      child.instance.kill('SIGTERM') // teng-koa exit signal code
    })
    for (const workerID in WorkersBridge.workers.workers) {
      WorkersBridge.workers.workers[workerID].process.kill('SIGTERM') // force kill
    }
  }
  // handle the process exit event
  function handleProcessExitSignal(signal: NodeJS.Signals) {
    logger.verbose(
      '[core] received signal: ' +
        chalk.yellow(signal) +
        ', start the exit produce.',
    )
    notifyChildProcessesExit()
    logger.info('[core] Web server is shut down, Bye!')
    process.exit(0)
  }
  process.on('uncaughtException', function (err) {
    logger.error(`uncaughtException: ${err.stack}`)
    if (nconf.get('telemetry:error') && !nconf.get('dev')) {
      import('./src/tracing.ts')
        .then(({ Sentry, CaptureUncaughtException }) => {
          CaptureUncaughtException(err)
          return Sentry.close()
        })
        .then(notifyChildProcessesExit)
        .then(() => {
          process.exit(1)
        })
    } else {
      notifyChildProcessesExit()
      process.exit(1)
    }
  })
  process.on('SIGINT', handleProcessExitSignal) // Ctrl + C
  process.on('SIGTERM', handleProcessExitSignal)
  process.on('exit', (code) => {
    // handle unexpected exit event
    if (code) {
      // ignore zero exit code
      logger.error(
        '[core] received exit code: ' + code + ', process will be destroyed.',
      )
      notifyChildProcessesExit()
      logger.info('[core] Web server is shut down, Bye!')
    }
  })

  // Start Server
  async function start() {
    try {
      // HITOKOTO_NO_UPDATE_CHECK=1 skips the GitHub release check (tests run offline)
      if (!process.env.HITOKOTO_NO_UPDATE_CHECK) {
        await preStart.checkProgramUpdates()
      }
      await prepareSentences()
      logger.info(
        Cache.redisConfigured()
          ? '[cache] NetEase responses are cached in Redis'
          : '[cache] no Redis configured: NetEase responses are cached in each worker',
      )
      await registerProcesses()
      reportSentenceLoads()
      await startWorkersPool()
      logger.verbose('[init] All init steps are exceeded.')
    } catch (e) {
      logger.error(chalk.red((e as Error).stack))
      logger.error(
        '[init] error was thrown while initializing, processes exiting.',
      )
      process.exit(1)
    }
  }

  start().catch((e) => {
    logger.error(e)
    throw e
  })
})
