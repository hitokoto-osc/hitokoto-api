// Static subset of NeteaseCloudMusicApi. Its main.js lists module/ with
// readdirSync at runtime, which a bundler cannot follow; this file imports
// only the endpoints the API uses, wrapped the same way main.js does.
//
// util/request.js reads the anonymous token file when it is loaded, so the
// file must exist first: token.ts creates it and is imported before any
// NeteaseCloudMusicApi module (imports are evaluated in order).
import { tokenFile } from './netease_token.ts'
import fs from 'node:fs'
// CommonJS without statically detectable names: take the exports object
import neteaseUtil from 'NeteaseCloudMusicApi/util/index.js'
import request from 'NeteaseCloudMusicApi/util/request.js'
import registerAnonymous from 'NeteaseCloudMusicApi/module/register_anonimous.js'
import album from 'NeteaseCloudMusicApi/module/album.js'
import artists from 'NeteaseCloudMusicApi/module/artists.js'
import commentMusic from 'NeteaseCloudMusicApi/module/comment_music.js'
import djDetail from 'NeteaseCloudMusicApi/module/dj_detail.js'
import djProgram from 'NeteaseCloudMusicApi/module/dj_program.js'
import djProgramDetail from 'NeteaseCloudMusicApi/module/dj_program_detail.js'
import lyric from 'NeteaseCloudMusicApi/module/lyric.js'
import mvDetail from 'NeteaseCloudMusicApi/module/mv_detail.js'
import mvUrl from 'NeteaseCloudMusicApi/module/mv_url.js'
import playlistDetail from 'NeteaseCloudMusicApi/module/playlist_detail.js'
import search from 'NeteaseCloudMusicApi/module/search.js'
import songDetail from 'NeteaseCloudMusicApi/module/song_detail.js'
import songUrl from 'NeteaseCloudMusicApi/module/song_url.js'
import type {
  NeteaseModule,
  NeteaseQuery,
  NeteaseResponse,
} from './netease_types.ts'

// Same as NeteaseCloudMusicApi/generateConfig.js, which requires main.js
async function generateConfig() {
  try {
    const res = await registerAnonymous({ cookie: {} }, request)
    const cookie = res.body.cookie
    if (cookie) {
      fs.writeFileSync(
        tokenFile,
        neteaseUtil.cookieToJson(cookie).MUSIC_A,
        'utf-8',
      )
    }
  } catch (error) {
    console.log(error)
  }
}

let firstRun = true

const wrap =
  (fileModule: NeteaseModule) =>
  (data: NeteaseQuery = {}): Promise<NeteaseResponse> => {
    if (typeof data.cookie === 'string')
      data.cookie = neteaseUtil.cookieToJson(data.cookie)
    return fileModule(
      { ...data, cookie: data.cookie ? data.cookie : {} },
      async (...args: unknown[]) => {
        if (firstRun) {
          firstRun = false
          await generateConfig()
        }
        return request(...args)
      },
    )
  }

export const sdk = {
  album: wrap(album),
  artists: wrap(artists),
  comment_music: wrap(commentMusic),
  dj_detail: wrap(djDetail),
  dj_program: wrap(djProgram),
  dj_program_detail: wrap(djProgramDetail),
  lyric: wrap(lyric),
  mv_detail: wrap(mvDetail),
  mv_url: wrap(mvUrl),
  playlist_detail: wrap(playlistDetail),
  search: wrap(search),
  song_detail: wrap(songDetail),
  song_url: wrap(songUrl),
}

export default sdk
