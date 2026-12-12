import { sdk } from '../../extensions/netease_sdk.ts'
import Cache from '../../cache.ts'
import { SDKRequestGenerator, APIRememberCaller } from './_sdk_utils.ts'
import { md5 } from '../../utils/crypto.ts'

/**
 * Get Album Info
 * @param {string|number} id Album ID
 * @param {string|undefined} realIP Client RealIP
 */
export const getAlbum = (id: string | number, realIP: string | undefined) => {
  return SDKRequestGenerator(sdk.album, {
    id,
    realIP,
  })
}

/**
 * Get Album Info with Cache
 * @param {string|number} id Album ID
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const getAlbumWitchCache = (
  id: string | number,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    'nm:album:' + id,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getAlbum, [id, realIP]],
    true,
    { nocache },
  )
}

/**
 * Get Artists info
 * @param {string|number} id artist ID
 * @param {string|undefined} realIP Client RealIP
 */
export const getArtists = (
  id: string | number,
  ...options: Array<string | undefined>
) => {
  const [realIP] = options
  return SDKRequestGenerator(sdk.artists, {
    id: String(id),
    realIP,
  })
}

/**
 * Get Artists info
 * @param {string|number} id artist ID
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const getArtistsWitchCache = (
  id: string | number,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    'nm:artist:' + id,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getArtists, [id, realIP]],
    true,
    { nocache },
  )
}

/**
 * Get Playlist Detail
 * @param {string|number} id Playlist ID
 * @param {string|number} s recent star users' record
 * @param {string|undefined} realIP Client RealIP
 */
export const getPlaylistDetail = (
  id: string | number,
  s: string | number,
  realIP: string | undefined,
) => {
  return SDKRequestGenerator(sdk.playlist_detail, {
    id,
    s,
    realIP,
  })
}

/**
 * Get Playlist Detail with Cache
 * @param {string|number} id Playlist ID
 * @param {string|number} s recent star users' record
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const getPlaylistDetailWithCache = (
  id: string | number,
  s: string | number,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    `nm:playlist:${id}:${s}`,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [getPlaylistDetail, [id, s, realIP]],
    true,
    { nocache },
  )
}

/**
 * Search
 * @param {string} keywords
 * @param {number} limit Body limit
 * @param {number} offset
 * @param {number} type Search Type
 * @param {string|undefined} realIP Client RealIP
 */
export const search = (
  keywords: string,
  limit: number,
  offset: number,
  type: number,
  realIP: string | undefined,
) => {
  return SDKRequestGenerator(sdk.search, {
    keywords,
    limit,
    offset,
    type,
    realIP,
  })
}

/**
 * Search with Cache
 * @param {string} keywords
 * @param {number} limit Body limit
 * @param {number} offset
 * @param {number} type Search Type
 * @param {string|undefined} realIP Client RealIP
 * @param {boolean} nocache
 */
export const searchWithCache = (
  keywords: string,
  limit: number,
  offset: number,
  type: number,
  realIP: string | undefined,
  nocache: boolean = false,
) => {
  return Cache.remember(
    `nm:search:${md5(keywords)}:${limit}:${offset}:${type}`,
    60 * 60 * 2, // 2 Hours
    APIRememberCaller,
    [search, [keywords, limit, offset, type, realIP]],
    true,
    { nocache },
  )
}
