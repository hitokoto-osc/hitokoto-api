// This module is intended to impl warppers of songs in NeteaseCloudMusicApi
import { sdk } from '../../extensions/netease_sdk.ts'
import { APIRememberCaller, SDKRequestGenerator } from './_sdk_utils.ts'
import Cache from '../../cache.ts'
import { md5 } from '../../utils/crypto.ts'

/**
 * Get Songs' URLs by ids
 * @param {number[]|string|number} ids Song ids array
 * @param {number} br select in 999000, 320000, 128000. default is 320000
 * @param {string|undefined} realIP Client RealIP
 */
export const getSongsURLs = async (
  ids: number[] | string | number,
  realIP: string | undefined,
  br: number = 320000,
) => {
  if (Array.isArray(ids)) {
    ids = ids.join(',')
  } else if (!['string', 'number'].includes(typeof ids)) {
    throw new Error('ids 类型错误')
  }
  return SDKRequestGenerator(sdk.song_url, {
    id: String(ids),
    realIP,
    br,
  })
}

/**
 * Get Songs' Detail
 * @param {string} ids Song ids string, like 1,12,123
 * @param {string|undefined} realIP Client RealIP
 */
export const getSongsDetail = (ids: string, realIP: string | undefined) => {
  return SDKRequestGenerator(sdk.song_detail, {
    ids,
    realIP,
  })
}

/**
 * Get Songs' Detail with Cache
 * @param {string} ids Song ids string, like 1,12,123
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const getSongsDetailWithCache = (
  ids: string,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    'nm:detail:' + md5(ids),
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getSongsDetail, [ids, realIP]],
    true,
    { nocache },
  )
}

/**
 * Get Song's lyric
 * @param {number} id Song id
 * @param {string|undefined} realIP Client RealIP
 */
export const getLyric = (id: number, realIP: string | undefined) => {
  return SDKRequestGenerator(sdk.lyric, { id, realIP })
}

/**
 * Get Song's lyric with Cache
 * @param {number} id Song id
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const getLyricWithCache = (
  id: number,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    'nm:lyric:v2:' + id,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getLyric, [id, realIP]],
    true,
    { nocache },
  )
}

/**
 * Get Song's comments
 * @param {number} id Song id
 * @param {number} limit (optional) body limit
 * @param {number} offset (optional) offset
 * @param {number} before (optional) refer to: 分页参数，取上一页最后一项的 time 获取下一页数据(获取超过5000条评论的时候需要用到)
 * @param {string|undefined} realIP Client RealIP
 */
export const getSongComment = (
  id: number,
  limit: number,
  offset: number,
  before: number | undefined,
  realIP: string | undefined,
) => {
  return SDKRequestGenerator(sdk.comment_music, {
    id,
    limit,
    offset,
    before,
    realIP,
  })
}

/**
 * Get Song's comments with Cache
 * @param {number} id Song id
 * @param {number} limit (optional) body limit
 * @param {number} offset (optional) offset
 * @param {number} before (optional) refer to: 分页参数，取上一页最后一项的 time 获取下一页数据(获取超过5000条评论的时候需要用到)
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const getSongCommentWithCache = (
  id: number,
  limit: number,
  offset: number,
  before: number | undefined,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    `nm:comment:${id}:${limit}:${offset}:${before ?? ''}`,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getSongComment, [id, limit, offset, before, realIP]],
    true,
    { nocache },
  )
}
