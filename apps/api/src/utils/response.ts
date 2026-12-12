import type { Context } from 'koa'
import type { Schema, ValidationError } from 'joi'

/**
 * Validate request parameters; on failure answer 400 with the details and
 * return false.
 */
export async function ValidateParams(
  rawObject: Record<string, unknown>,
  schema: Schema,
  ctx: Context,
): Promise<boolean> {
  try {
    // Callers pass a fresh object merged from route, query and body.
    const value = await schema.validateAsync(rawObject)
    Object.assign(rawObject, value)
    return true
  } catch (err) {
    const e = err as ValidationError
    ctx.status = 400
    ctx.body = {
      status: 400,
      message: '请求参数错误',
      data: {
        raw_data: e._original,
        details: e.details,
      },
      ts: Date.now(),
    }
    return false
  }
}
