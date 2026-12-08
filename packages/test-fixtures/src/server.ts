// A static server for the fixture bundles in bundle/, so tests
// never fetch sentences from the internet.
//
// Routes (all GET):
//   /bundle/<dir>/<file>            bundle/<dir>/<file>
//                                   e.g. /bundle/v1.0.0/version.json
//   /gh/sentences-bundle@v<ver>/<file>
//                                   the fixture whose bundle_version is <ver>
//                                   (the jsDelivr layout, pinned to a tag)
//   /latest/<channel>/<file>        the bundle directory currently assigned
//                                   to <channel> (default v1.0.0); a test
//                                   switches it with setLatest(channel, dir)
//   PUT /control/latest/<channel>   body: that directory, relative to
//                                   bundle/ or absolute
// Faults, as a path prefix in front of any route above:
//   /fault/status-<code>/...        answer <code> with an empty body
//   /fault/drop/...                 destroy the socket without answering
//   /fault/delay-<ms>/...           wait <ms> before answering normally
//   /fault/cut/...                  send the headers and half the body, then
//                                   destroy the socket
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import { FIXTURES_DIR as ROOT } from './paths.ts'

export const PORT = Number(process.env.HITOKOTO_TEST_FIXTURE_PORT) || 8100
export const BASE_URL = `http://127.0.0.1:${PORT}`

function versionDirs() {
  const dirs = new Map()
  for (const dir of fs.readdirSync(ROOT)) {
    const file = path.join(ROOT, dir, 'version.json')
    if (!fs.existsSync(file)) continue
    const { bundle_version: version } = JSON.parse(
      fs.readFileSync(file, 'utf8'),
    )
    dirs.set(version, dir)
  }
  return dirs
}

const latest = new Map<string, string>() // channel -> absolute bundle directory

// Returns the file to serve for a fault-free path, or null.
function resolveFile(urlPath: string): string | null {
  let rel: string
  const bundle = /^\/bundle\/([^/]+)\/(.+)$/.exec(urlPath)
  const pinned = /^\/gh\/sentences-bundle@v([^/]+)\/(.+)$/.exec(urlPath)
  const channel = /^\/latest\/([^/]+)\/(.+)$/.exec(urlPath)
  if (channel) {
    const dir = latest.get(channel[1]) ?? path.join(ROOT, 'v1.0.0')
    const file = path.resolve(dir, channel[2])
    if (!file.startsWith(dir + path.sep)) return null
    return fs.existsSync(file) && fs.statSync(file).isFile() ? file : null
  }
  if (bundle) {
    rel = path.join(bundle[1], bundle[2])
  } else if (pinned) {
    const dir = versionDirs().get(pinned[1])
    if (!dir) return null
    rel = path.join(dir, pinned[2])
  } else {
    return null
  }
  const file = path.resolve(ROOT, rel)
  if (!file.startsWith(ROOT + path.sep)) return null // no ../ escapes
  return fs.existsSync(file) && fs.statSync(file).isFile() ? file : null
}

function control(
  req: http.IncomingMessage,
  res: http.ServerResponse,
  channel: string,
) {
  let body = ''
  req.on('data', (chunk) => (body += chunk))
  req.on('end', () => {
    latest.set(channel, path.resolve(ROOT, body.trim()))
    res.writeHead(204)
    res.end()
  })
}

function handle(req: http.IncomingMessage, res: http.ServerResponse) {
  let urlPath = decodeURIComponent(new URL(req.url ?? '/', BASE_URL).pathname)
  const setLatest = /^\/control\/latest\/([^/]+)$/.exec(urlPath)
  if (req.method === 'PUT' && setLatest) return control(req, res, setLatest[1])
  const fault = /^\/fault\/([^/]+)(\/.*)$/.exec(urlPath)
  let mode: string | null = null
  if (fault) {
    mode = fault[1]
    urlPath = fault[2]
  }

  if (mode === 'drop') return req.socket.destroy()
  const status = mode && /^status-(\d{3})$/.exec(mode)
  if (status) {
    res.writeHead(Number(status[1]))
    return res.end()
  }
  const delay = mode && /^delay-(\d+)$/.exec(mode)

  const serve = () => {
    const file = resolveFile(urlPath)
    if (!file) {
      res.writeHead(404, { 'Content-Type': 'text/plain' })
      return res.end('not found')
    }
    const body = fs.readFileSync(file)
    res.writeHead(200, {
      'Content-Type': 'application/json; charset=utf-8',
      'Content-Length': body.length,
    })
    if (mode === 'cut') {
      res.write(body.subarray(0, Math.floor(body.length / 2)))
      return setTimeout(() => req.socket.destroy(), 50)
    }
    res.end(body)
  }
  if (delay) setTimeout(serve, Number(delay[1]))
  else serve()
}

/** Start the server on 127.0.0.1:PORT. */
export function start(): Promise<http.Server> {
  const server = http.createServer(handle)
  return new Promise((resolve, reject) => {
    server.once('error', reject)
    server.listen(PORT, '127.0.0.1', () => resolve(server))
  })
}

export function stop(server?: http.Server): Promise<void> {
  if (!server) return Promise.resolve()
  server.closeAllConnections()
  return new Promise((resolve) => server.close(() => resolve()))
}

/** Base URL of a bundle directory, e.g. bundleURL('v1.0.0') */
export const bundleURL = (dir: string, fault?: string) =>
  `${BASE_URL}${fault ? `/fault/${fault}` : ''}/bundle/${dir}/`

/** Point /latest/<channel>/ at `dir` (relative to bundle/ or absolute). */
export async function setLatest(channel: string, dir: string): Promise<void> {
  const res = await fetch(`${BASE_URL}/control/latest/${channel}`, {
    method: 'PUT',
    body: dir,
  })
  if (res.status !== 204) throw new Error(`setLatest: ${res.status}`)
}

/** Base URL of a /latest/ channel, e.g. latestURL('hot') */
export const latestURL = (channel: string) => `${BASE_URL}/latest/${channel}/`
