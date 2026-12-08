// This module is intended to redirect the ncm path
import type { Context } from 'koa'
import Joi from 'joi'
// validation schema
import { ValidateParams } from '../../utils/response.ts'
import { getSongsURLs } from './_sdk_song_wrapper.ts'
const schema = Joi.object({
  id: Joi.number().integer().min(1).max(1000000000000000).required(), // the max number is intended to prevent the Number(int) overflow
  br: Joi.number().valid(999000, 320000, 128000).default(320000), // flac, 320k, 128k
})

// the upstream's error code, when it answered with one
const upstreamCode = (err: unknown): unknown => {
  const code = (
    err as { detail?: { responseBody?: { code?: unknown } } } | undefined
  )?.detail?.responseBody?.code
  return code === undefined ? 500 : code
}

export default async (ctx: Context) => {
  const params = Object.assign({}, ctx.params, ctx.query, ctx.request.body)
  if (!(await ValidateParams(params, schema, ctx))) {
    // validateParams
    return
  }
  const { id, br } = params
  try {
    const body = await getSongsURLs(id, ctx.get('X-Real-IP'), br)
    ctx.status = 302
    if (!body?.data?.[0]?.url) {
      throw Object.assign(new Error('歌曲为 VIP 歌曲或没有版权'), {
        detail: body,
      })
    }
    ctx.redirect(
      body.data[0].url.replace(/http:\/\/m(\d+)[a-zA-Z]*/, 'https://m$1'),
    )
  } catch (caught) {
    const err = caught as Error & { type?: string; detail?: unknown }
    ctx.status = 500
    ctx.body = {
      status: upstreamCode(err),
      message: '获取地址时触发错误',
      data: {
        error: {
          msg: err.message,
          type: err.type,
          detail: err.detail,
        },
      },
    }
  }
}
