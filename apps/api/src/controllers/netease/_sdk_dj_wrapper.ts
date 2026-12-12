// This module is intended to impl warppers of songs in NeteaseCloudMusicApi
import { sdk } from '../../extensions/netease_sdk.ts'
import { APIRememberCaller, SDKRequestGenerator } from './_sdk_utils.ts'
import Cache from '../../cache.js'

/**
 * Get DJ' Detail
 * @param {string} rid DJ ID
 * @param {string|undefined} realIP Client RealIP
 */
export const getDJDetail = (rid: string, realIP: string | undefined) => {
  return SDKRequestGenerator(sdk.dj_detail, {
    rid,
    realIP,
  })
}

/**
 * Get DJ' Detail with Cache
 * @param {string} rid DJ ID
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache NoCache
 */
export const getDJDetailWithCache = (
  rid: string,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    'nm:dj:detail:' + rid,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getDJDetail, [rid, realIP]],
    true,
    {
      nocache,
    },
  )
}

/**
 * Get DJ Program Detail
 * @param {number} id DJ Program ID
 * @param {string|undefined} realIP Client RealIP
 */
export const getDJProgramDetail = (id: number, realIP: string | undefined) => {
  return SDKRequestGenerator(sdk.dj_program_detail, { id, realIP })
}

/**
 * Get DJ Program Detail with Cache
 * @param {number} id DJ Program ID
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache NoCache
 */
export const getDJProgramDetailWithCache = (
  id: number,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    'nm:dj:program:info:' + id,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getDJProgramDetail, [id, realIP]],
    true,
    {
      nocache,
    },
  )
}

/**
 * Get DJ Program
 * @param {number} rid DJ ID
 * @param {number} limit (optional) body limit
 * @param {number} offset (optional) offset
 * @param {boolean} asc (optional) order type
 * @param {string|undefined} realIP Client RealIP
 */
export const getDJProgram = (
  rid: number,
  limit: number,
  offset: number,
  asc: boolean,
  realIP: string | undefined,
) => {
  return SDKRequestGenerator(sdk.dj_program, {
    rid,
    limit,
    offset,
    asc,
    realIP,
  })
}

/**
 * Get DJ Program With Cache
 * @param {number} rid DJ ID
 * @param {number} limit (optional) body limit
 * @param {number} offset (optional) offset
 * @param {boolean} asc (optional) order type
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache NoCache
 */
export const getDJProgramWithCache = (
  rid: number,
  limit: number,
  offset: number,
  asc: boolean,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    `nm:dj:program:${rid}:${offset}:${limit}:${asc}`,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getDJProgram, [rid, limit, offset, asc, realIP]],
    true,
    { nocache },
  )
}
