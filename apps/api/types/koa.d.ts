// What our middlewares and @koa/router add to the Koa context.
import 'koa'

declare module 'koa' {
  interface DefaultContext {
    /** set by src/middlewares/requestId.ts */
    reqId?: string
    /** set by src/middlewares/performanceTracing.ts */
    __sentry_transaction?: unknown
    /** set by @koa/router */
    _matchedRoute?: string
    mountPath?: string
  }
}
