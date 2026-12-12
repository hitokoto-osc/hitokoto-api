import nconf from 'nconf'
import type { Middleware } from 'koa'
import * as utils from '../utils.ts'
import * as tracing from '../tracing.ts'
import logging from '../logger.ts'

const isTelemetryErrorEnabled = nconf.get('telemetry:error')
const isDev = nconf.get('dev')

const shouldThrow404 = (status: number, body: unknown) => {
  return !status || (status === 404 && body == null)
}

const IgnoredErrType = new Set(['RecoverRequestFailed'])

const isIgnoredErrType = (type: string) => {
  return IgnoredErrType.has(type)
}

interface HttpError extends Error {
  expose?: boolean
  status?: number
  statusCode?: number
  type?: string
}

// Every 5xx is written to the error log. It is reported to Sentry only when
// error telemetry is on (off by default, doc#79 Q10), outside development,
// for errors not meant for the client and not of an ignored type (an
// upstream NetEase failure is not ours to fix).
const shouldReport = (err: HttpError) =>
  isTelemetryErrorEnabled &&
  !isDev &&
  !err.expose &&
  !isIgnoredErrType(String(err.type))

const RecoverError: Middleware = async (ctx, next) => {
  try {
    await next()
    // future proof status
    if (shouldThrow404(ctx.status, ctx.body)) ctx.throw(404)
    if (ctx.status >= 500)
      logging.logger.error(`${ctx.method} ${ctx.path} returned ${ctx.status}`)
  } catch (err) {
    const e = err as HttpError
    // Format and set body
    const body = (utils.formatError(e) || {}) as Record<string, unknown>
    if (!isDev) delete body.stack
    ctx.body = body
    // Set status
    ctx.status = e.status || e.statusCode || 500
    if (ctx.status >= 500) {
      logging.logger.error(e.stack)
      if (shouldReport(e)) {
        const { Sentry } = tracing
        Sentry.withScope(function (scope) {
          scope.addEventProcessor(function (event) {
            return Sentry.Handlers.parseRequest(event, ctx.request)
          })
          Sentry.captureException(e)
        })
      }
    }
  }
}

export default function init(): Middleware {
  return RecoverError
}
