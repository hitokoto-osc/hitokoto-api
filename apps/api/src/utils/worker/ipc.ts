import chalk from 'chalk'
import logging from '../../logger.ts'

/** Send a message to the primary; throws when there is no IPC channel. */
export function send(message: unknown, tag: string): void {
  const { logger } = logging
  if (!process.send) {
    logger.error(
      `[${tag}] ${chalk.blue(
        'process.send',
      )} is undefined. Maybe server is running by a inappropriate method?`,
    )
    throw new Error('process.send is undefined')
  }
  if (!process.send(message)) {
    logger.error(
      `[${tag}] ${chalk.blue(
        'process.send',
      )} return false. Maybe master process is killed?`,
    )
    throw new Error('process.send return false')
  }
}
