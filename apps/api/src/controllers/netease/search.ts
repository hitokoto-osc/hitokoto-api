// This module is intended to search songs
import type { Context } from 'koa'
import Joi from 'joi'
import { searchWithCache } from './_sdk_uncategorized_wrapper.ts'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
import { recoverRequest } from './_sdk_utils.ts'
const schema = Joi.object({
  keyword: Joi.string().min(1).max(10000).required(),
  limit: Joi.number().min(1).max(10000).default(30),
  offset: Joi.number().min(0).default(0),
  type: Joi.string()
    .uppercase()
    .valid(
      'ALBUM',
      'ARTIST',
      'DJ',
      'LYRIC',
      'MV',
      'PLAYLIST',
      'SONG',
      'USER',
      'VIDEO',
      'COMPLEX',
    )
    .default('SONG'),
  nocache: Joi.boolean().default(false),
})

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const { keyword, limit, offset, type, nocache } = params
  let data
  try {
    data = await searchWithCache(
      keyword,
      limit,
      offset,
      typeMap[type as keyof typeof typeMap],
      ctx.get('X-Real-IP'),
      nocache,
    )
  } catch (err) {
    data = recoverRequest(err)
  }
  ctx.status = 200
  ctx.body = data
}

const typeMap = {
  SONG: 1,
  ALBUM: 10,
  ARTIST: 100,
  PLAYLIST: 1000,
  USER: 1002,
  MV: 1004,
  LYRIC: 1006,
  DJ: 1009,
  VIDEO: 1014,
  COMPLEX: 1018,
}
