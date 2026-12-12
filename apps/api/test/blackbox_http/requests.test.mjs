// Request counters (doc#79 Phase 4, Q17): counted in the primary, pushed
// to /status, saved to DATA_DIR/requests.json and restored on restart.
import { createRequire } from 'node:module'
import { afterEach, describe, expect, it } from 'vitest'
import request from 'supertest'

const require = createRequire(import.meta.url)
const { spawnCore, waitReady, stopCore } = require('../support/process.cjs')

const PORT = 8005
const URL = `http://127.0.0.1:${PORT}`
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))
const total = async () =>
  (await request(URL).get('/status').expect(200)).body.requests.all.total

async function until(check, timeout = 20000) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    if (await check()) return
    await sleep(200)
  }
  throw new Error('condition not met in time')
}

describe('request counters', () => {
  let core
  afterEach(async () => {
    await stopCore(core)
    core = null
  })

  it('count every request and survive a restart', async () => {
    const env = {
      'server.port': PORT,
      workers: 2,
      'requests.save_interval_ms': 200,
    }
    core = spawnCore(env)
    await waitReady(core, `${URL}/`, 120000)
    const hostTotal = async () =>
      (await request(URL).get('/status')).body.requests.hosts['v1.hitokoto.cn']
        ?.total ?? 0
    const previous = await hostTotal()
    for (let i = 0; i < 30; i++)
      await request(URL).get('/').set('Host', 'v1.hitokoto.cn').expect(200)
    await until(async () => (await hostTotal()) >= previous + 30)
    await until(async () => (await total()) >= 30)
    const before = await total()
    await sleep(1000) // a few save intervals
    await stopCore(core) // a hard kill on Windows: only the periodic save counts
    core = spawnCore({ ...env, HITOKOTO_DATA_DIR: core.dataDir })
    await waitReady(core, `${URL}/`, 120000)
    // a worker may answer before the primary's first push reaches it (its
    // total is 0 until then); without the restore the first pushed total
    // would only count the few requests since the restart
    await until(async () => (await total()) > 0)
    expect(await total()).toBeGreaterThanOrEqual(before)
  }, 300000)
})
