// NeteaseCloudMusicApi ships typings only for its main entry; these cover
// the files src/extensions/netease_sdk.ts imports directly.
declare module 'NeteaseCloudMusicApi/util/index.js' {
  const util: {
    cookieToJson(cookie: string): Record<string, string>
  }
  export default util
}

declare module 'NeteaseCloudMusicApi/util/request.js' {
  import type { NeteaseRequest } from '../src/extensions/netease_types.ts'
  const request: NeteaseRequest
  export default request
}

declare module 'NeteaseCloudMusicApi/module/*.js' {
  import type { NeteaseModule } from '../src/extensions/netease_types.ts'
  const module: NeteaseModule
  export default module
}
