// This module is intended to impl warppers of songs in NeteaseCloudMusicApi
import { sdk } from '../../extensions/netease_sdk.ts'
import { APIRememberCaller, SDKRequestGenerator } from './_sdk_utils.ts'
import Cache from '../../cache.js'

/**
 * Get MV URL
 * @param {number} mvid mv id
 * @param {string|undefined} realIP Client RealIP
 */
export const getMVURL = async (mvid: number, realIP: string | undefined) => {
  return SDKRequestGenerator(sdk.mv_url, {
    mvid,
    realIP,
  })
}

/**
 * Get MV Info witch Cache
 * @param {number} mvid mv id
 * @param {string|undefined} realIP Client RealIP\
 * @param {boolean} nocache
 */
export const getMVURLWithCache = async (
  mvid: number,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    `nm:mv:url:${mvid}`,
    60 * 5, // 2 Mins
    APIRememberCaller,
    [getMVURL, [mvid, realIP]],
    true,
    { nocache },
  )
}

/**
 * Get Songs' Detail with Cache
 * @param {string} mvid Song ids string, like 1,12,123
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const getMVDetailWithCache = (
  mvid: string,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    'nm:mv:' + mvid,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getMVDetailWithCache, [mvid, realIP]],
    true,
    { nocache },
  )
}
/**
 * Get MV's Detail
 * @param {string} mvid Song ids string, like 1,12,123
 * @param {string|undefined} realIP Client RealIP
 */
export const getMVDetail = (mvid: string, realIP: string | undefined) => {
  return SDKRequestGenerator(sdk.mv_detail, {
    mvid,
    realIP,
  })
}
