// server.accept (doc#79 Q27, p4/08): every mode serves requests and the
// /status counters agree. reuseport is only available on Linux Node;
// elsewhere the core must refuse to start.
import http from 'node:http'
import { createRequire } from 'node:module'
import { afterEach, describe, expect, it } from 'vitest'

const require = createRequire(import.meta.url)
const { spawnCore, waitReady, stopCore } = require('../support/process.cjs')

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const REQUESTS = 40
// the harness's runtime: a binary is Bun inside
const BUN =
  !!process.env.HITOKOTO_TEST_BINARY ||
  process.env.HITOKOTO_TEST_RUNTIME === 'bun'
const REUSEPORT = process.platform === 'linux' && !BUN

// one request on a fresh connection (no keep-alive)
function get(port, path) {
  return new Promise((resolve, reject) => {
    http
      .get({ host: '127.0.0.1', port, path, agent: false }, (res) => {
        let body = ''
        res.setEncoding('utf8')
        res.on('data', (chunk) => (body += chunk))
        res.on('end', () => resolve({ status: res.statusCode, body }))
      })
      .on('error', reject)
  })
}

async function total(port) {
  const { body } = await get(port, '/status')
  return JSON.parse(body).requests.all.total
}

describe('server.accept', () => {
  let core
  afterEach(async () => {
    await stopCore(core)
    core = null
  })

  const cases = [
    ['primary', 8006],
    ['shared', 8007],
    ['reuseport', 8008],
  ]
  for (const [mode, port] of cases) {
    const runs = mode !== 'reuseport' || REUSEPORT
    it.runIf(runs)(
      `${mode}: serves short connections and counts every request`,
      async () => {
        core = spawnCore({
          'server.port': port,
          'server.accept': mode,
          workers: 2,
        })
        await waitReady(core, `http://127.0.0.1:${port}/`, 120000)
        // let the readiness probes reach the counters first
        await sleep(1500)
        const before = await total(port)
        const statuses = await Promise.all(
          Array.from({ length: REQUESTS }, () => get(port, '/')),
        )
        expect(statuses.every((r) => r.status === 200)).toBe(true)
        // the REQUESTS requests and the /status request above
        const deadline = Date.now() + 10000
        let after
        do {
          await sleep(500)
          after = await total(port)
        } while (after < before + REQUESTS + 1 && Date.now() < deadline)
        // every earlier /status poll is counted as well
        expect(after).toBeGreaterThanOrEqual(before + REQUESTS + 1)
        expect(after).toBeLessThanOrEqual(before + REQUESTS + 30)
      },
      180000,
    )
  }

  it.runIf(!REUSEPORT)(
    'reuseport: refuses to start where it is not supported',
    async () => {
      core = spawnCore({ 'server.port': 8008, 'server.accept': 'reuseport' })
      const { code } = await core.exited
      expect(code).toBe(1)
    },
    150000,
  )

  it('an unknown mode is a startup error', async () => {
    core = spawnCore({ 'server.port': 8009, 'server.accept': 'nope' })
    const { code } = await core.exited
    expect(code).toBe(1)
  }, 150000)
})
