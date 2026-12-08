// The global Koa middlewares (adapter/plugins.ts, plus adapter/plugins.dev.ts
// in development). Imported once the config is loaded.
import chalk from 'chalk'
import type Koa from 'koa'
import plugins from '../adapter/plugins.ts'
import type { Plugins } from '../adapter/plugins.ts'
import devPlugins from '../adapter/plugins.dev.ts'
import logging from './logger.ts'

function checkMiddlewaresFileValid(middlewares: unknown) {
  if (!Array.isArray(middlewares)) {
    logging.logger.error(
      '[middleware] common/dev koa plugins(middlewares) file is invalid, process existing.',
    )
    process.exit(1)
  }
}

/** The middlewares to use: `[name, middleware]`, or a placeholder. */
export function fetch(isDev: boolean): Plugins {
  let middlewares = plugins
  checkMiddlewaresFileValid(middlewares)
  if (isDev) {
    checkMiddlewaresFileValid(devPlugins)
    middlewares = middlewares.concat(devPlugins)
  }
  return middlewares
}

export function register(app: Koa, isDev: boolean) {
  const { logger } = logging
  try {
    const middlewares = fetch(isDev)
    middlewares.forEach((middleware) => {
      if (
        Array.isArray(middleware) &&
        middleware[1] &&
        typeof middleware[1] === 'function'
      ) {
        // skip invalid middleware
        logger.verbose(
          '[middleware] global loaded: ' + chalk.yellow(middleware[0]),
        )
        app.use(middleware[1])
      }
    })
    logger.verbose('[init] global koa plugins(middlewares) are loaded.')
  } catch (e) {
    logger.error(
      `[init] loading middlewares failed. error:\n${(e as Error).stack}`,
    )
    process.exit(1)
  }
}
