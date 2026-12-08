// This module is intended to get DJ details
import type { Context } from 'koa'
import Joi from 'joi'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
import { getDJDetailWithCache } from './_sdk_dj_wrapper.ts'
import { recoverRequest } from './_sdk_utils.ts'
const schema = Joi.object({
  rid: Joi.number().min(1).max(1000000000000).required(),
  nocache: Joi.boolean().default(false),
})

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const { rid, nocache } = params
  let data
  try {
    data = await getDJDetailWithCache(rid, ctx.get('X-Real-IP'), nocache)
  } catch (error) {
    data = recoverRequest(error)
  }
  ctx.status = 200
  ctx.body = data
}
