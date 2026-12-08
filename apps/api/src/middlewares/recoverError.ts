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
}

// Kept as it has always been: `!isIgnoredErrType` negates the function
// itself, so this is always false and errors are neither logged nor
// reported here. Whether to report them is part of the Sentry rework
// (doc#79 Q10).
const shouldEmitError = (err: HttpError, status: number) => {
  return !err.expose && status >= 500 && !isIgnoredErrType
}

const RecoverError: Middleware = async (ctx, next) => {
  try {
    await next()
    // future proof status
    if (shouldThrow404(ctx.status, ctx.body)) ctx.throw(404)
  } catch (err) {
    const e = err as HttpError
    // Format and set body
    const body = (utils.formatError(e) || {}) as Record<string, unknown>
    if (!isDev) delete body.stack
    ctx.body = body
    // Set status
    ctx.status = e.status || e.statusCode || 500
    // Emit the error if we really care
    if (shouldEmitError(e, ctx.status)) {
      // only emit in production env
      logging.logger.error(e.stack)
      if (isTelemetryErrorEnabled && !isDev) {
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
