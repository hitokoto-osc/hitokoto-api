const Koa = require('koa')
const chalk = require('chalk')
const nconf = require('nconf')
const app = new Koa()
// Load Route
async function registerRoutes(routes) {
  const { logger } = require('../logger')
  try {
    await routes
      .then((router) => {
        app.use(router.routes()).use(router.allowedMethods())
      })
      .catch((err) => {
        logger.error(chalk.red(err.stack))
        process.exit(1)
      })
    logger.verbose('[init] koa routes are loaded.')
  } catch (e) {
    logger.error(chalk.red(e.stack))
    process.exit(1)
  }
}
async function StartWebServer(isDev, port, accept) {
  await require('../middleware').register(app, isDev) // Register middlewares
  const Routes = require('../route')
  await registerRoutes(new Routes().routes())
  // TODO: optimize tracing entrypoint
  const { Sentry } = require('../tracing')
  const isTelemetryErrorEnabled = nconf.get('telemetry:error')
  if (isTelemetryErrorEnabled && !isDev) {
    app.on('error', (err, ctx) => {
      Sentry.withScope(function (scope) {
        scope.addEventProcessor(function (event) {
          return Sentry.Handlers.parseRequest(event, ctx.request)
        })
        Sentry.captureException(err)
      })
    })
  }
  const { listenOptions } = require('./accept')
  // resolve once listening; a bind error fails the worker's start
  await new Promise((resolve, reject) => {
    const server = app.listen(listenOptions(accept, port), resolve)
    server.once('error', reject)
  })
}

// Load the snapshot named by the pointer file before listening, and report
// every later (re)load to the primary.
async function startSentences() {
  const nconf = require('nconf')
  const { send } = require('../bridge').clusterWorker
  const { DATA_DIR } = require('../paths')
  const { sentencesConfig } = require('../sentences/config')
  const { SentenceStore } = require('../sentences/store')
  const messages = require('../sentences/messages')
  const config = sentencesConfig((key) => nconf.get(key), DATA_DIR)
  const store = new SentenceStore({
    root: config.root,
    jitterMs: config.reloadJitterMs,
  })
  store.on('loaded', (data) => send({ key: messages.LOADED, data }))
  store.on('loadFailed', (data) => send({ key: messages.LOAD_FAILED, data }))
  await store.init()
  require('../sentences/serving').set(store)
}

function notifyMasterWorkerStarted() {
  const { send } = require('../utils/worker/ipc')
  send({
    key: 'started',
  })
}

// TODO: how to auto recover?

// PreStart
const { loadAsync } = require('../prestart')
const isDev = process.env?.dev === 'true'
const configFile = process.env?.config_file

process.on('uncaughtException', function (err, origin) {
  const nconf = require('nconf')
  const { logger } = require('../logger')
  const { Sentry, CaptureUncaughtException } = require('../tracing')
  logger.error(`${origin} occur uncaughtException: ${err.stack}`)
  if (nconf.get('telemetry:error') && !isDev) {
    CaptureUncaughtException(err)
    if (err.message !== 'read ECONNRESET') {
      Sentry.close().then(() => {
        process.exit(1)
      })
    }
  } else {
    if (err.message !== 'read ECONNRESET') {
      process.exit(1)
    }
  }
})

// the /status request counters pushed by the primary
require('../requests/status').listen()
// a new snapshot was committed: load it in the background
require('../bridge').clusterWorker.onMessage(
  require('../sentences/messages').UPDATED,
  (pointer) => require('../sentences/serving').get()?.update(pointer),
)

process.on('message', ({ key, data }) => {
  if (key === 'start_server') {
    loadAsync(configFile, true, isDev)
      .then(async () => {
        await startSentences()
        await StartWebServer(isDev, data.port, data.accept)
      })
      .finally(() => {
        const { logger } = require('../logger')
        logger.verbose('[http.Worker] server worker is started successfully.')
        notifyMasterWorkerStarted()
      })
      .catch((err) => {
        const { logger } = require('../logger')
        logger.error(
          `[http.Worker] can't start worker. err detail: \n ${err.stack}`,
        )
        process.exit(1)
      })
  }
})
