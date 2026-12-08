// This module is intended to get DJ Program details
import type { Context } from 'koa'
import Joi from 'joi'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
import { getDJProgramWithCache } from './_sdk_dj_wrapper.ts'
import { recoverRequest } from './_sdk_utils.ts'
const schema = Joi.object({
  rid: Joi.number().min(1).max(1000000000000).required(),
  limit: Joi.number().min(1).max(10000).default(30),
  offset: Joi.number().min(0).default(0),
  asc: Joi.boolean().default(false),
  nocache: Joi.boolean().default(false),
})

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const { rid, limit, offset, asc, nocache } = params
  let data
  try {
    data = await getDJProgramWithCache(
      rid,
      limit,
      offset,
      asc,
      ctx.get('X-Real-IP'),
      nocache,
    )
  } catch (err) {
    data = recoverRequest(err)
  }
  ctx.status = 200
  ctx.body = data
}
