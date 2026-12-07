const nconf = require('nconf')
const { logger } = require('./logger')

class Route {
  constructor() {
    const Controller = require('./controller')
    this.controller = new Controller()
    const Middleware = require('./middleware').fetch(!!nconf.get('dev'))
    this.middleware = {}
    Middleware.forEach((v) => {
      if (v && v[0] && v[1]) {
        this.middleware[v[0]] = v[1]
      }
    })
  }

  async routes() {
    try {
      const controller = await this.controller
      // RouteMap
      const Router = require('koa-router')
      return require('../adapter/routes')(
        new Router(),
        this.middleware,
        controller,
      )
    } catch (err) {
      logger.error(err)
      process.exit(1)
    }
  }
}
module.exports = Route
