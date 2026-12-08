// Sentence sync run by the cron child (doc#79 §5.3): commit a new snapshot
// when the source has a newer bundle, then tell the primary, which tells
// the workers. A failure only logs: the current snapshot keeps serving and
// the next run retries.
import nconf from 'nconf'
import chalk from 'chalk'
import { messages, sentencesConfig, sync } from '@hitokoto/sentence-store'
import logging from '../logger.ts'
import * as paths from '../paths.ts'

export async function Task() {
  const { logger } = logging
  const config = sentencesConfig((key) => nconf.get(key), paths.DATA_DIR)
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

let running: Promise<unknown> | null = null

/** Run the sync unless one is already running; never throws. */
export function RunTask() {
  running ??= Task()
    .catch((err) => {
      if (err.code === 'UnsupportedProtocol') {
        logging.logger.error(
          '[sentencesUpdateTask] the source publishes a bundle protocol this version does not support; upgrade hitokoto-api. Keeping the current sentences.',
        )
      } else {
        logging.logger.error(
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
