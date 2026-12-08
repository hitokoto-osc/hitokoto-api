// This module contains collections of util that will be used in summary API.
import Cache from '../../cache.ts'
import async from 'async'
import nconf from 'nconf'
import { getSongsURLs, getSongsDetailWithCache } from './_sdk_song_wrapper.ts'
import { getAlbumWitchCache } from './_sdk_uncategorized_wrapper.ts'
import { getPictureURL } from './_sdk_wrapper.ts'
import { getLyricWithCache } from './_summary_wrapper.ts'
import { ResponseValidationException } from './_sdk_exception.ts'
import { md5 } from '../../utils/crypto.ts'

export interface SummaryParams {
  ids: number[]
  br: number
  lyric: boolean
  common: boolean
  nocache: boolean
  quick: boolean
  extraInfo: boolean
  realIP?: string
  isSerious?: boolean
}

// NetEase song detail, as far as it is read here
interface SongDetail {
  code?: number
  songs?: Array<{
    name: string
    ar: Array<{ name: string }>
    al: { id: number; name: string; pic_str?: string }
    djId?: number
  }>
}

interface Summary {
  id: number
  url: string
  name?: string
  artists?: string[]
  album?: { id: number; name: string; picture?: string }
  status?: number
  type?: 'dj' | 'song'
  extraInformation?: { artists?: unknown; djId?: number }
}

type Part = { id: number } & Record<string, unknown>

const url = nconf.get('url')

const getSummery = async (
  params: SummaryParams,
  isSeriousSearch: boolean,
  realIP?: string,
) => {
  let { ids, br, lyric, common } = params
  if (isSeriousSearch) {
    ids = await getValidSongIds(ids, br, realIP)
  }
  const data = await async.mapLimit(ids, 5, async (id: number) => {
    return Promise.all<Part>(
      lyric
        ? [getSummaryByID(id, params), getLyricWithCache(id, params)]
        : [getSummaryByID(id, params)],
    )
  })
  return handleResult(data, common)
}

interface SummaryResult {
  songs?: Array<Record<string, unknown>>
  ids?: number[]
  code?: number
  message?: string
  [id: number]: Record<string, unknown>
}

const handleResult = (result: Part[][], common = false) => {
  const data: SummaryResult = {}
  const ids: number[] = []
  if (common) {
    data.songs = []
  }
  for (const _ of result) {
    const id = _[0].id
    ids.push(id)
    if (common) {
      const song: Record<string, unknown> = {}
      for (const $ of _) {
        Object.assign(song, $)
      }
      data.songs!.push(song)
    } else {
      data[id] = {}
      for (const $ of _) {
        Object.assign(data[id], $)
      }
    }
  }
  data.ids = ids
  return data
}

const getSummaryByID = (id: number, params: SummaryParams): Promise<Part> => {
  const { nocache, quick, extraInfo, br } = params
  return Cache.remember(
    'nm:song:' + id + ':' + md5(String(extraInfo)) + String(br),
    quick
      ? 60 * 60 * 2 // 2 Hours
      : 60 * 60 * 24 * 7, // 7 Days
    genSummary,
    [id, params],
    true,
    { nocache },
  )
}

const genSummary = async (id: number, params: SummaryParams) => {
  const { nocache, realIP } = params
  const data: Summary = { id, url: url + '/nm/redirect/music/' + id }
  await parseSongDetailInfo(
    await getSongsDetailWithCache(String(id), realIP, nocache),
    data,
    params,
  )
  return data
}

const parseSongDetailInfo = async (
  detail: SongDetail | null | undefined,
  data: Summary,
  params: SummaryParams,
) => {
  const { extraInfo } = params
  if (!detail || !detail.songs || !detail.songs[0]) {
    // 添加错误处理
    const v =
      detail && detail.code === -460 // Cheating
        ? '一言节点被屏蔽，请联系一言管理员'
        : '获取信息失败'
    data.name = v
    data.artists = [v]
    data.album = {
      id: 0,
      name: v,
    }
    data.status = 500 // 特殊标识用于识别错误
    return
  }

  const song = detail.songs[0]
  data.name = song.name
  data.artists = []
  for (const artist of song.ar) {
    data.artists.push(artist.name)
  }

  if (extraInfo) {
    // 添加歌手附加信息， 为以后混合搜索做准备
    appendExtraInfo(detail, data)
  }

  data.album = { id: song.al.id, name: song.al.name }
  judgeDj(detail, data) // 分析是否是 dj
  const pictureId =
    song.al.pic_str || (await tryCorrectPictureID(song.al.id, params))
  if (!pictureId) {
    data.album.picture =
      'https://p3.music.126.net/OXmGmFI7keckpS0IhZ0VeA==/3254554419407433.jpg?param=300y300'
    data.status = 500
    return // 无法正确获得专辑信息
  }
  data.album.picture = getPictureURL(pictureId)
  data.status = data.status ?? 200
}

const appendExtraInfo = (detail: SongDetail, data: Summary) => {
  if (data.extraInformation) {
    data.extraInformation.artists = detail.songs![0].ar
  } else {
    data.extraInformation = {
      artists: detail.songs![0].ar,
    }
  }
}

const judgeDj = (detail: SongDetail, data: Summary) => {
  const { djId } = detail.songs![0]
  if (djId) {
    data.type = 'dj'
    if (data.extraInformation) {
      data.extraInformation.djId = djId
    } else {
      data.extraInformation = {
        djId,
      }
    }
    // 这里预留一个关联性获取 dj 歌曲的锅子
  } else {
    data.type = 'song'
  }
}

const tryCorrectPictureID = async (
  albumID: number,
  params: SummaryParams,
): Promise<string | undefined> => {
  const { realIP, nocache } = params
  const album = await getAlbumWitchCache(albumID, realIP, nocache)
  return album?.songs?.[0]?.al?.pic_str
    ? album.songs[0].al.pic_str
    : album.picId_str
}

/**
 * Get valid ids of songs
 * @param {number[]} ids the song ids
 * @param {number} br select in 999000, 320000, 128000. default is 320000
 * @param {string|undefined} realIP Client RealIP
 */
const getValidSongIds = async (ids: number[], br: number, realIP?: string) => {
  const idsChunks: number[][] = []
  for (let i = 0; i < ids.length; i += 100)
    idsChunks.push(ids.slice(i, i + 100))
  const chunksCount = Math.ceil(ids.length / 100)
  const validIDs: number[] = []
  let dataBuffer: unknown[] = []
  for (let pointer = 0; pointer < chunksCount; pointer++) {
    const body = await getSongsURLs(idsChunks[pointer], realIP, br)
    // gen valid id list
    for (const s of body.data) {
      if (s.code === 200 && s.url && !s.freeTrialInfo) {
        // 修复网易云播放地址问题
        validIDs.push(s.id)
        dataBuffer = dataBuffer.concat(body.data)
      }
    }
  }
  if (validIDs.length === 0) {
    throw new ResponseValidationException('有效 IDs 列表为空，操作失败。', {
      statusCode: 400,
      responseBody: dataBuffer,
    })
  }
  return ids
}

export { getSummery }
