// The cron child process (HITOKOTO_ROLE=cronJob): runs the jobs listed in
// adapter/crons.ts and syncs the sentences once at start. Modules that read
// the config when they are evaluated (the jobs, tracing) are imported after
// it is loaded.
import { CronJob } from 'cron'
import nconf from 'nconf'
import logging from './logger.ts'
import * as prestart from './prestart.ts'
import { RunTask } from './task/updateSentencesTask.ts'

/**
 * A job: [cronTime, onTick, onComplete, start, timeZone, restart when it
 * completes].
 */
export type CronSpec = [
  string,
  () => void,
  () => void,
  boolean,
  string,
  boolean,
]
export type CronJobs = Record<string, CronSpec>

function reportError(e: unknown) {
  process.send?.({
    key: 'error',
    to: 'core',
    data: (e as Error).stack,
    matchFrom: true,
  })
  process.exit(1)
}

async function load() {
  try {
    const { default: crons } = await import('./crons/_manifest.ts')
    const { default: select } = await import('../adapter/crons.ts')
    for (const item of select(crons)) {
      // Register CronJob
      const job: CronJob = new CronJob(
        item[0],
        item[1],
        () => {
          // 检测是否启动自动重启任务
          Promise.resolve() // 异步按序执行
            .then(item[2]) // 已定义的 onComplete 函数
            .then(() => {
              // 检测是否开启自动重启
              if (item[5]) {
                job.start()
              }
            })
        },
        item[3],
        item[4],
      )
      job.start()
    }
    process.send?.({
      key: 'loaded',
      to: 'core',
      data: null,
      matchFrom: true,
    })
  } catch (e) {
    reportError(e)
  }
}

const isDev = process.env?.dev === 'true'

prestart.loadAsync(process.env.config_file, true, isDev).then(async () => {
  await load()
  // sync once right away (doc#79 Q26): the service may have started from
  // an older local snapshot
  RunTask()
  logging.logger.verbose('[cronJob] cronJob process is started.')
})
process.on('uncaughtException', function (err) {
  logging.logger.error(`uncaughtException: ${err.stack}`)
  if (nconf.get('telemetry:error') && !isDev) {
    import('./tracing.ts').then(({ Sentry, CaptureUncaughtException }) => {
      CaptureUncaughtException(err)
      Sentry.close().then(() => {
        process.exit(1)
      })
    })
  } else {
    process.exit(1)
  }
})

process.on('exit', (code) => {
  if (code && code === 1000) {
    logging.logger.info(
      '[cronJob] receiving exiting signal, cronJob process exits.',
    )
  }
})
