// This module is intended to get album details
import type { Context } from 'koa'
import Joi from 'joi'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
import { getLyricWithCache } from './_sdk_song_wrapper.ts'
import { recoverRequest } from './_sdk_utils.ts'
const schema = Joi.object({
  id: Joi.number().min(1).max(1000000000000).required(),
  pure: Joi.boolean().default(false),
  nocache: Joi.boolean().default(false),
})

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const { id, nocache, pure } = params
  let data
  try {
    data = await getLyricWithCache(id, ctx.get('X-Real-IP'), nocache)
    if (pure) data = data?.lrc?.lyric ?? '[99:00.00]本音乐暂无歌词哦~\n'
  } catch (err) {
    data = recoverRequest(err)
  }
  ctx.status = 200
  ctx.body = data
}
