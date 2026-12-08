'use strict'

// Import Packages
const chalk = require('chalk')
const preStart = require('./src/prestart')
preStart.check() // Check Env
// Read Command
const commander = require('./src/commander')
const { opts } = commander.process()
// PreStart
preStart.loadAsync(opts.config_file || null, false, opts.dev).then(() => {
  const { logger } = require('./src/logger')
  if (opts.dev) {
    logger.verbose(
      chalk.yellowBright('[debug] you are running at Development mode.'),
    )
  }
  // Load childProcesses
  let childProcessList = []
  async function registerProcesses() {
    const {
      processes: processesMap,
      receivers,
    } = require('./adapter/processes')
    const processesToStart = []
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
    const { staticProcess, ProcessInteract } = require('./src/process')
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
    const nconf = require('nconf')
    const { DATA_DIR } = require('./src/paths')
    const { sentencesConfig } = require('./src/sentences/config')
    const { prepareStartup } = require('./src/sentences/snapshot')
    const config = sentencesConfig((key) => nconf.get(key), DATA_DIR)
    const { pointer, synced } = await prepareStartup({ ...config, logger })
    logger.info(
      `[sentences] serving v${pointer.bundle_version} from ${pointer.dir}` +
        (synced ? ' (just synced)' : ''),
    )
  }

  // Web Server Master
  const { startWorkersPool, WorkersBridge } = require('./src/http/primary')

  function reportSentenceLoads() {
    const messages = require('./src/sentences/messages')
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
      require('./src/http/primary').saveRequestsSync()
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
  function handleProcessExitSignal(signal) {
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
    const { Sentry, CaptureUncaughtException } = require('./src/tracing')
    const nconf = require('nconf')
    if (nconf.get('telemetry:error') && !nconf.get('dev')) {
      CaptureUncaughtException(err)
      Sentry.close()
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
        require('./src/cache').redisConfigured()
          ? '[cache] NetEase responses are cached in Redis'
          : '[cache] no Redis configured: NetEase responses are cached in each worker',
      )
      await registerProcesses()
      reportSentenceLoads()
      await startWorkersPool()
      logger.verbose('[init] All init steps are exceeded.')
    } catch (e) {
      logger.error(chalk.red(e.stack))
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
