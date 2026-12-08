'use strict'
const nconf = require('nconf')
const { logger } = require('../logger')
const { RunTask } = require('../task/updateSentencesTask')
const { DEFAULTS } = require('@hitokoto/sentence-store')

module.exports = [
  nconf.get('sentences:sync_cron') || DEFAULTS.sync_cron, // Cron 配置
  () => {
    RunTask()
  },
  () => {
    // 该方法会在计划任务停止时执行
    logger.error('auto updating sentence job is stoppped. Try to RESTART it.')
  },
  true, // 是否立即启动计划任务
  'Asia/Shanghai', // 时区
  true, // 开启 自动重启？
]
