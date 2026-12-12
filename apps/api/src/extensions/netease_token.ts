// NeteaseCloudMusicApi's util/request.js reads this file when it is loaded.
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

export const tokenFile = path.resolve(os.tmpdir(), 'anonymous_token')

/** Create the (empty) token file if there is none. */
export function ensureTokenFile() {
  if (!fs.existsSync(tokenFile)) fs.writeFileSync(tokenFile, '', 'utf-8')
}
