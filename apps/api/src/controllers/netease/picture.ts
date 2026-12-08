// This module is intended to get picture url
import type { Context } from 'koa'
import Joi from 'joi'
import { getPictureURL } from './_sdk_wrapper.ts'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
const schema = Joi.object({
  id: Joi.string().required(),
  height: Joi.number().default(300),
})

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const pictureURL = getPictureURL(params.id, params.height)
  ctx.body = {
    url: pictureURL,
  }
}
