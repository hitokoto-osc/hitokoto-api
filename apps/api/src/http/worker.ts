// A cluster worker: loads the config and the sentence snapshot, then serves
// HTTP. Modules that read the config when they are evaluated (tracing, the
// middlewares, the routes) are imported only after it is loaded.
import Koa from 'koa'
import type { DefaultContext, DefaultState } from 'koa'
import type Router from '@koa/router'
import chalk from 'chalk'
import nconf from 'nconf'
import {
  messages,
  SentenceStore,
  sentencesConfig,
} from '@hitokoto/sentence-store'
import type { Pointer } from '@hitokoto/sentence-store'
import * as bridges from '../bridge.ts'
import logging from '../logger.ts'
import * as paths from '../paths.ts'
import * as prestart from '../prestart.ts'
import * as status from '../requests/status.ts'
import * as serving from '../sentences/serving.ts'
import { send } from '../utils/worker/ipc.ts'
import { listenOptions } from './accept.ts'
import type { AcceptMode } from './accept.ts'

const app = new Koa()

// Load Route
async function registerRoutes(
  routes: Promise<Router<DefaultState, DefaultContext>>,
) {
  try {
    await routes
      .then((router) => {
        app.use(router.routes()).use(router.allowedMethods())
      })
      .catch((err) => {
        logging.logger.error(chalk.red(err.stack))
        process.exit(1)
      })
    logging.logger.verbose('[init] koa routes are loaded.')
  } catch (e) {
    logging.logger.error(chalk.red((e as Error).stack))
    process.exit(1)
  }
}

async function StartWebServer(
  isDev: boolean,
  port: number,
  accept: AcceptMode,
  hosts: string[],
) {
  const middleware = await import('../middleware.ts')
  await middleware.register(app, isDev) // Register middlewares
  const { default: Routes } = await import('../route.ts')
  await registerRoutes(new Routes().routes())
  // TODO: optimize tracing entrypoint
  const { Sentry } = await import('../tracing.ts')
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
  // resolve once listening on every address; a bind error fails the
  // worker's start
  const targets = hosts.length ? hosts : [undefined]
  await Promise.all(
    targets.map(
      (host) =>
        new Promise<void>((resolve, reject) => {
          const server = app.listen(listenOptions(accept, port, host), resolve)
          server.once('error', reject)
        }),
    ),
  )
}

// Load the snapshot named by the pointer file before listening, and report
// every later (re)load to the primary.
async function startSentences() {
  const { send } = bridges.clusterWorker
  const config = sentencesConfig((key) => nconf.get(key), paths.DATA_DIR)
  const store = new SentenceStore({
    root: config.root,
    integrity: config.integrity,
    jitterMs: config.reloadJitterMs,
  })
  store.on('loaded', (data) => send({ key: messages.LOADED, data }))
  store.on('loadFailed', (data) => send({ key: messages.LOAD_FAILED, data }))
  await store.init()
  serving.set(store)
}

function notifyMasterWorkerStarted() {
  send(
    {
      key: 'started',
    },
    'http.Worker',
  )
}

// TODO: how to auto recover?

const isDev = process.env?.dev === 'true'
const configFile = process.env?.config_file

process.on('uncaughtException', function (err, origin) {
  logging.logger.error(`${origin} occur uncaughtException: ${err.stack}`)
  // a client resetting its connection is reported, but the worker stays
  const fatal = err.message !== 'read ECONNRESET'
  if (nconf.get('telemetry:error') && !isDev) {
    import('../tracing.ts').then((tracing) => {
      tracing.CaptureUncaughtException(err)
      if (fatal) {
        tracing.Sentry.close().then(() => {
          process.exit(1)
        })
      }
    })
  } else if (fatal) {
    process.exit(1)
  }
})

// the /status request counters pushed by the primary
status.listen()
// a new snapshot was committed: load it in the background
bridges.clusterWorker.onMessage(
  messages.UPDATED,
  (pointer: Pointer) => serving.get()?.update(pointer),
)

process.on('message', ({ key, data }: { key?: string; data?: any }) => {
  if (key === 'start_server') {
    prestart
      .loadAsync(configFile, true, isDev)
      .then(async () => {
        await startSentences()
        await StartWebServer(isDev, data.port, data.accept, data.hosts ?? [])
        logging.logger.verbose(
          '[http.Worker] server worker is started successfully.',
        )
        notifyMasterWorkerStarted()
      })
      .catch((err) => {
        logging.logger.error(
          `[http.Worker] can't start worker. err detail: \n ${err.stack}`,
        )
        process.exit(1)
      })
  }
})

// listening for start_server: ask the primary for it
send({ key: 'worker_ready' }, 'http.Worker')
