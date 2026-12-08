// What @hitokoto/koa-respond adds to the Koa context.
import 'koa'

declare module 'koa' {
  interface DefaultContext {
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
