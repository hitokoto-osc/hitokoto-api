import type { Context } from 'koa'
import * as serving from '../../sentences/serving.ts'
import { fail, getParamEncode, getParamCategory, ok } from './_utils.ts'

export default async (ctx: Context) => {
  // one index for the whole request, even if a reload swaps it meanwhile
  const index = serving.index()
  if (!index) {
    throw new Error('Runtime Error: no sentence index is loaded.')
  }
  if (!ctx.query) {
    throw new Error('Runtime Error: `ctx.query` is not defined.')
  }
  // Query Params
  // a repeated parameter arrives as an array: String() joins it with
  // commas, as the template strings and parseInt always did
  const tmp = {
    max: parseInt(String(ctx.query.max_length)),
    min: parseInt(String(ctx.query.min_length)),
  }
  const minLength = tmp.min && tmp.min >= 0 ? tmp.min : 0
  const params = {
    c: getParamCategory(ctx.query.c),
    encode: getParamEncode(ctx.query.encode),
    select: String(ctx.query.select ?? '.hitokoto'),
    min_length: minLength,
    max_length:
      tmp.max && tmp.max <= 1000 && tmp.max > minLength ? tmp.max : 30,
  }
  // 检查句子长度配置
  if (params.max_length < params.min_length) {
    return fail(ctx, '`max_length` 不能小于 `min_length`！', 400)
  }
  // uniform over the categories with a sentence in range, then within one
  const hit = index.pick(params.min_length, params.max_length, params.c)
  if (!hit) {
    return fail(ctx, '很抱歉，没有分类有句子符合长度区间。', 400)
  }
  ok(ctx, hit, params.encode, params.select)
}
