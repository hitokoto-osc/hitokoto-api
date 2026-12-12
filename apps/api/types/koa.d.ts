// What the middlewares (@hitokoto/koa-respond, ours, @koa/router) add to the
// Koa context.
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

    ok(body?: unknown): void
    created(body?: unknown): void
    noContent(body?: unknown): void
    badRequest(body?: unknown): void
    unauthorized(body?: unknown): void
    forbidden(body?: unknown): void
    notFound(body?: unknown): void
    internalServerError(body?: unknown): void
    send(status: number, body?: unknown): void
  }
}
