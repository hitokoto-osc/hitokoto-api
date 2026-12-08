// This module is intended to get MV Detail
import type { Context } from 'koa'
import Joi from 'joi'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
import { getMVDetailWithCache } from './_sdk_mv_wrapper.ts'
import { recoverRequest } from './_sdk_utils.ts'
const schema = Joi.object({
  mvid: Joi.number().min(1).max(1000000000000).required(),
  nocache: Joi.boolean().default(false),
})

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const { mvid, nocache } = params
  let data
  try {
    data = await getMVDetailWithCache(mvid, ctx.get('X-Real-IP'), nocache)
  } catch (err) {
    data = recoverRequest(err)
  }
  ctx.status = 200
  ctx.body = data
}
