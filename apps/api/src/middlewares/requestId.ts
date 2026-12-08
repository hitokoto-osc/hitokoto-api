import type { Middleware } from 'koa'
import { v4 as uuidV4 } from 'uuid'

export interface RequestIdOptions {
  /** request and response header name */
  header?: string
  /** context property name */
  propertyName?: string
  /** id generator */
  generator?: () => string
}

/**
 * Middleware that takes the request id from a header or generates a new
 * one, and echoes it in the response.
 */
export default function requestId(options: RequestIdOptions = {}): Middleware {
  const {
    header = 'X-Request-Id',
    propertyName = 'reqId',
    generator = uuidV4,
  } = options

  return async (ctx, next) => {
    const reqId = ctx.request.get(header) || generator()
    ;(ctx as unknown as Record<string, unknown>)[propertyName] = reqId
    ctx.set(header, reqId)
    await next()
  }
}
