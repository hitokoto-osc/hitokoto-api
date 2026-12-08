const serving = require('../../sentences/serving.ts')
const { fail, getParamEncode, getParamCategory, ok } = require('./_utils')

module.exports = async (ctx) => {
  // one index for the whole request, even if a reload swaps it meanwhile
  const index = serving.index()
  if (!index) {
    throw new Error('Runtime Error: no sentence index is loaded.')
  }
  if (!ctx.query) {
    throw new Error('Runtime Error: `ctx.query` is not defined.')
  }
  // Query Params
  const tmp = {
    max: parseInt(ctx.query.max_length),
    min: parseInt(ctx.query.min_length),
  }
  const params = {
    c: getParamCategory(ctx.query.c),
    encode: getParamEncode(ctx.query.encode),
    select: ctx.query.select ?? '.hitokoto',
  }
  params.min_length = tmp.min && tmp.min >= 0 ? tmp.min : 0
  params.max_length =
    tmp.max && tmp.max <= 1000 && tmp.max > params.min_length
      ? parseInt(ctx.query.max_length)
      : 30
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
