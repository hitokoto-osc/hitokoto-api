'use strict'
// Sentence sync run by the cron child (doc#79 §5.3): commit a new snapshot
// when the source has a newer bundle, then tell the primary, which tells
// the workers. A failure only logs: the current snapshot keeps serving and
// the next run retries.
const nconf = require('nconf')
const chalk = require('chalk')
const { logger } = require('../logger')
const { DATA_DIR } = require('../paths')
const { sync } = require('@hitokoto/sentence-store')
const { sentencesConfig } = require('@hitokoto/sentence-store')
const { messages } = require('@hitokoto/sentence-store')

async function Task() {
  const config = sentencesConfig((key) => nconf.get(key), DATA_DIR)
  const result = await sync({ ...config, logger })
  const { pointer } = result
  if (result.status !== 'updated') {
    logger.verbose(
      `[sentencesUpdateTask] ${result.status}: ${pointer.bundle_version} (${pointer.updated_at})`,
    )
    return result
  }
  logger.info(
    `[sentencesUpdateTask] updated to ${chalk.yellow(
      'v' + pointer.bundle_version,
    )} (${result.total} sentences, integrity: ${pointer.integrity})`,
  )
  process.send?.({
    key: messages.UPDATED,
    to: 'core',
    data: pointer,
    matchFrom: true,
  })
  return result
}

let running = null

/** Run the sync unless one is already running; never throws. */
function RunTask() {
  running ??= Task()
    .catch((err) => {
      if (err.code === 'UnsupportedProtocol') {
        logger.error(
          '[sentencesUpdateTask] the source publishes a bundle protocol this version does not support; upgrade hitokoto-api. Keeping the current sentences.',
        )
      } else {
        logger.error(
          `[sentencesUpdateTask] sync failed (${err.code ?? err.name}): ${
            err.message
          }. Keeping the current sentences; the next run retries.`,
        )
      }
    })
    .finally(() => {
      running = null
    })
  return running
}

module.exports = { RunTask, Task }
