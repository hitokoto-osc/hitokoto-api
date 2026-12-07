// Static subset of NeteaseCloudMusicApi. Its main.js lists module/ with
// readdirSync at runtime, which a bundler cannot follow; this file requires
// only the endpoints the API uses, wrapped the same way main.js does.

// util/request.js reads the anonymous token file when it is loaded,
// so the file must exist before any NeteaseCloudMusicApi module is required.
const fs = require('fs')
const path = require('path')
const tokenFile = path.resolve(require('os').tmpdir(), 'anonymous_token')
if (!fs.existsSync(tokenFile)) fs.writeFileSync(tokenFile, '', 'utf-8')

const { cookieToJson } = require('NeteaseCloudMusicApi/util')
const modules = {
  album: require('NeteaseCloudMusicApi/module/album'),
  artists: require('NeteaseCloudMusicApi/module/artists'),
  comment_music: require('NeteaseCloudMusicApi/module/comment_music'),
  dj_detail: require('NeteaseCloudMusicApi/module/dj_detail'),
  dj_program: require('NeteaseCloudMusicApi/module/dj_program'),
  dj_program_detail: require('NeteaseCloudMusicApi/module/dj_program_detail'),
  lyric: require('NeteaseCloudMusicApi/module/lyric'),
  mv_detail: require('NeteaseCloudMusicApi/module/mv_detail'),
  mv_url: require('NeteaseCloudMusicApi/module/mv_url'),
  playlist_detail: require('NeteaseCloudMusicApi/module/playlist_detail'),
  search: require('NeteaseCloudMusicApi/module/search'),
  song_detail: require('NeteaseCloudMusicApi/module/song_detail'),
  song_url: require('NeteaseCloudMusicApi/module/song_url'),
}
const request = require('NeteaseCloudMusicApi/util/request')
const registerAnonymous = require('NeteaseCloudMusicApi/module/register_anonimous')

// Same as NeteaseCloudMusicApi/generateConfig.js, which requires main.js
async function generateConfig() {
  try {
    const res = await registerAnonymous({ cookie: {} }, request)
    const cookie = res.body.cookie
    if (cookie)
      fs.writeFileSync(tokenFile, cookieToJson(cookie).MUSIC_A, 'utf-8')
  } catch (error) {
    console.log(error)
  }
}

let firstRun = true
for (const [name, fileModule] of Object.entries(modules)) {
  module.exports[name] = (data = {}) => {
    if (typeof data.cookie === 'string') data.cookie = cookieToJson(data.cookie)
    return fileModule(
      { ...data, cookie: data.cookie ? data.cookie : {} },
      async (...args) => {
        if (firstRun) {
          firstRun = false
          await generateConfig()
        }
        return request(...args)
      },
    )
  }
}
