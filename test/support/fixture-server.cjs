'use strict'
// A static server for the fixture bundles in test/fixtures/bundle, so tests
// never fetch sentences from the internet.
//
// Routes (all GET):
//   /bundle/<dir>/<file>            test/fixtures/bundle/<dir>/<file>
//                                   e.g. /bundle/v1.0.0/version.json
//   /gh/sentences-bundle@v<ver>/<file>
//                                   the fixture whose bundle_version is <ver>
//                                   (the jsDelivr layout, pinned to a tag)
// Faults, as a path prefix in front of any route above:
//   /fault/status-<code>/...        answer <code> with an empty body
//   /fault/drop/...                 destroy the socket without answering
//   /fault/delay-<ms>/...           wait <ms> before answering normally
//   /fault/cut/...                  send the headers and half the body, then
//                                   destroy the socket
const fs = require('fs')
const http = require('http')
const path = require('path')

const ROOT = path.join(__dirname, '../fixtures/bundle')
const PORT = Number(process.env.HITOKOTO_TEST_FIXTURE_PORT) || 8100
const BASE_URL = `http://127.0.0.1:${PORT}`

function versionDirs() {
  const dirs = new Map()
  for (const dir of fs.readdirSync(ROOT)) {
    const file = path.join(ROOT, dir, 'version.json')
    if (!fs.existsSync(file)) continue
    const { bundle_version: version } = JSON.parse(fs.readFileSync(file))
    dirs.set(version, dir)
  }
  return dirs
}

// Returns the file to serve for a fault-free path, or null.
function resolveFile(urlPath) {
  let rel
  const bundle = /^\/bundle\/([^/]+)\/(.+)$/.exec(urlPath)
  const pinned = /^\/gh\/sentences-bundle@v([^/]+)\/(.+)$/.exec(urlPath)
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

function handle(req, res) {
  let urlPath = decodeURIComponent(new URL(req.url, BASE_URL).pathname)
  const fault = /^\/fault\/([^/]+)(\/.*)$/.exec(urlPath)
  let mode = null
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

function start() {
  const server = http.createServer(handle)
  return new Promise((resolve, reject) => {
    server.once('error', reject)
    server.listen(PORT, '127.0.0.1', () => resolve(server))
  })
}

function stop(server) {
  if (!server) return Promise.resolve()
  server.closeAllConnections()
  return new Promise((resolve) => server.close(() => resolve()))
}

/** Base URL of a bundle directory, e.g. bundleURL('v1.0.0') */
const bundleURL = (dir, fault) =>
  `${BASE_URL}${fault ? `/fault/${fault}` : ''}/bundle/${dir}/`

module.exports = { BASE_URL, PORT, bundleURL, start, stop }
