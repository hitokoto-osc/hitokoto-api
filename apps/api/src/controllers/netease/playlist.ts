// This module is intended to search songs
import type { Context } from 'koa'
import Joi from 'joi'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
import { getPlaylistDetailWithCache } from './_sdk_uncategorized_wrapper.ts'
import { recoverRequest } from './_sdk_utils.ts'
const schema = Joi.object({
  id: Joi.number().min(1).max(1000000000000).required(),
  s: Joi.number().min(1).max(10000).default(8),
  nocache: Joi.boolean().default(false),
})

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const { id, s, nocache } = params
  let data
  try {
    data = await getPlaylistDetailWithCache(
      id,
      s,
      ctx.get('X-Real-IP'),
      nocache,
    )
  } catch (err) {
    data = recoverRequest(err)
  }
  ctx.status = 200
  ctx.body = data
}
