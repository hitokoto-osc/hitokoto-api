import nconf from 'nconf'
import { DEFAULTS } from '@hitokoto/sentence-store'
import logging from '../logger.ts'
import type { CronSpec } from '../cron.ts'
import { RunTask } from '../task/updateSentencesTask.ts'

// [cronTime, onTick, onComplete, start, timeZone, restart on complete]
// (src/cron.ts); read when the cron child loads its jobs, after the config
const job: CronSpec = [
  nconf.get('sentences:sync_cron') || DEFAULTS.sync_cron, // Cron 配置
  () => {
    RunTask()
  },
  () => {
    // 该方法会在计划任务停止时执行
    logging.logger.error(
      'auto updating sentence job is stoppped. Try to RESTART it.',
    )
  },
  true, // 是否立即启动计划任务
  'Asia/Shanghai', // 时区
  true, // 开启 自动重启？
]

export default job
