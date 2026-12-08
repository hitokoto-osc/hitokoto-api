// Redis connection settings and failure handling for src/cache.js.
import chalk from 'chalk'
import nconf from 'nconf'
import type { Redis, RedisOptions } from 'ioredis'
import logging from '../logger.ts'

// Only reconnect on a READONLY error (a replica promoted elsewhere)
export const reconnectOnError = (err: Error) => err.message.includes('READONLY')

/** ioredis options from the `redis:*` config (read when called). */
export function connectionConfig(): RedisOptions {
  const config: RedisOptions = {
    host: nconf.get('redis:host') || '127.0.0.1',
    port: nconf.get('redis:port') || 6379,
    db: nconf.get('redis:database') || 0,
    family: nconf.get('redis:family') || 4,
    reconnectOnError,
  }
  const password = nconf.get('redis:password')
  if (password) config.password = password
  return config
}

const MAX_FAILED_ATTEMPTS = 3

/**
 * Log connection errors; exit when Redis stays unreachable for more than
 * MAX_FAILED_ATTEMPTS attempts in a row (ioredis reconnects by itself).
 */
export function watchConnection(client: Redis): Redis {
  const { logger } = logging
  let failed = 0
  client.on('connect', () => {
    failed = 0
  })
  client.on('error', (err: Error) => {
    logger.error(chalk.red(err.stack))
    failed++
    if (failed > MAX_FAILED_ATTEMPTS) {
      logger.error(
        `[cache] could not connect to Redis ${failed} times in a row, process exiting.`,
      )
      process.exit(1)
    }
    logger.error('[cache] failed to connect to redis, we will attempt again...')
  })
  return client
}
