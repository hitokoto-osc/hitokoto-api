// The router of a worker: adapter/routes.ts with the controllers and the
// named middlewares. Imported once the config is loaded.
import Router from '@koa/router'
import type { DefaultContext, DefaultState, Middleware } from 'koa'
import nconf from 'nconf'
import routes from '../adapter/routes.ts'
import controllers from './controller.ts'
import logging from './logger.ts'
import { fetch } from './middleware.ts'

export default class Route {
  middleware: Record<string, Middleware> = {}

  constructor() {
    fetch(!!nconf.get('dev')).forEach((v) => {
      if (Array.isArray(v) && v[0] && v[1]) {
        this.middleware[v[0]] = v[1]
      }
    })
  }

  async routes() {
    try {
      return routes(
        new Router<DefaultState, DefaultContext>(),
        this.middleware,
        controllers,
      )
    } catch (err) {
      logging.logger.error(err)
      process.exit(1)
    }
  }
}
