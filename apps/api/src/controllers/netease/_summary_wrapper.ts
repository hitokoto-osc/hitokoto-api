// This module is intended to impl series wrappers of exported func that will be used in summary.
import Cache from '../../cache.ts'
import { getLyricWithCache as getSongLyricWithCache } from './_sdk_song_wrapper.ts'
import { ResponseValidationException } from './_sdk_exception.ts'

export interface LyricParams {
  realIP?: string
  isSerious?: boolean
  nocache?: boolean
}

export const getLyric = async (id: number, params: LyricParams) => {
  const { realIP } = params
  const lyricCache = await Cache.get('nm:lyric:' + id)
  const lyric =
    lyricCache && lyricCache.code && lyricCache.code === 200
      ? lyricCache
      : await getSongLyricWithCache(id, realIP)
  if (!lyric || !lyric.code || lyric.code !== 200) {
    throw new ResponseValidationException('获取歌词错误，操作失败。', {
      statusCode: lyric ? lyric.code : -1,
      responseBody: lyric,
    })
  }
  return {
    id,
    lyric: {
      base:
        lyric.lrc && lyric.lrc.lyric
          ? lyric.lrc.lyric
          : '[00:00.00] 纯音乐，敬请聆听。\n',
      translate: lyric.tlyric && lyric.tlyric.lyric ? lyric.tlyric.lyric : null,
    },
  }
}

export const getLyricWithCache = (id: number, params: LyricParams) => {
  const { isSerious, nocache } = params
  return Cache.remember(
    'nm:lyricSeries:' + id,
    isSerious
      ? 60 * 60 * 24 * 7 // 7 Days
      : 60 * 60 * 2, // 2 Hours
    getLyric,
    [id, params],
    true,
    { nocache },
  )
}
