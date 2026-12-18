import { once } from 'node:events'
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import request from 'supertest'
import { afterEach, describe, expect, it } from 'vitest'

const require = createRequire(import.meta.url)
const { spawnCore, waitReady, stopCore } = require('../support/process.cjs')

const host = 'v1.hitokoto.cn'
const url = 'http://127.0.0.1:8025'
const env = {
  'server.port': 8025,
  'server.hosts': '127.0.0.1',
  'requests.save_interval_ms': 100,
  // The shared launcher maps this explicit override to HITOKOTO_DEV.
  DEV: '0',
}
const status = async () =>
  (await request(url).get('/status?coverage=1').expect(200)).body.requests

async function until(check) {
  const deadline = Date.now() + 10000
  do {
    if (await check()) return
    await sleep(100)
  } while (Date.now() < deadline)
  throw new Error('statistics did not converge')
}

describe.runIf(process.env.HITOKOTO_TEST_RUST === '1')('Rust runtime', () => {
  let core
  let server
  afterEach(async () => {
    await stopCore(core)
    core = undefined
    server?.close()
    server = undefined
  })

  async function start(extra = {}) {
    core = spawnCore({ ...env, ...extra })
    await waitReady(core, url + '/', 30000)
    return core.dataDir
  }

  it('imports totals only, restores seconds and exports for v2', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hitokoto-stats-'))
    const path = join(dir, 'requests.json')
    writeFileSync(path, JSON.stringify({ all: 400, hosts: { [host]: 70 } }))
    const settings = { HITOKOTO_DATA_DIR: dir }
    await start(settings)
    const concurrent = spawnCore({ ...env, ...settings }, ['--export-requests'])
    expect((await concurrent.exited).code).toBe(1)
    const body = (await request(url).get('/status').expect(200)).body
    expect(Object.keys(body.requests).sort()).toEqual(['all', 'hosts'])
    expect(body.requests.hosts[host]).toMatchObject({
      total: 70,
      past_minute: 0,
    })
    expect(body.server_status.memory.usage).toBeGreaterThan(0)
    expect(body.server_status.load).toHaveLength(3)
    await request(url).get('/missing').set('Host', host).expect(404)
    await request(url).get('/status').set('Host', host).expect(200)
    await request(url)
      .get('/')
      .set('Host', host + ':8025')
      .expect(200)
    await until(async () => (await status()).hosts[host].total === 72)
    await sleep(600)
    await stopCore(core)
    await start(settings)
    const saved = await status()
    expect(saved.hosts[host]).toMatchObject({
      total: 72,
      past_minute: 2,
      past_hour: 2,
      past_day: 2,
    })
    expect(saved.all.total).toBeGreaterThanOrEqual(402)
    expect(saved.coverage.hosts[host].past_minute).toBeGreaterThan(0)
    expect(saved.hosts[host].five_minutes_map).toBeUndefined()
    for (const group of [saved, saved.coverage]) {
      expect(group.all.five_minutes_map).toHaveLength(5)
      for (const series of [group.all, group.hosts[host]]) {
        expect(series.day_map).toHaveLength(24)
        expect(series.day_map.reduce((a, b) => a + b, 0)).toBe(series.past_day)
        for (const n of Object.values(series).flat()) {
          expect(Number.isInteger(n) && n >= 0).toBe(true)
        }
      }
    }
    await stopCore(core)
    core = spawnCore({ ...env, ...settings }, ['--export-requests'])
    expect((await core.exited).code).toBe(0)
    const exported = JSON.parse(readFileSync(path, 'utf8'))
    expect(exported.hosts[host]).toBe(72)
    expect(Number.isFinite(Date.parse(exported.saved_at))).toBe(true)
  }, 60000)

  it('loses only the uncommitted tail on hard termination', async () => {
    const settings = { 'requests.save_interval_ms': 600000 }
    const dir = await start(settings)
    await request(url).get('/').set('Host', host).expect(200)
    await until(async () => (await status()).hosts[host]?.total === 1)
    core.kill('SIGKILL')
    await core.exited
    await start({ ...settings, HITOKOTO_DATA_DIR: dir })
    expect((await status()).hosts[host]).toBeUndefined()
  }, 60000)

  it('loads prefixed sibling dotenv settings below CLI and process overrides', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'hitokoto-env-'))
    const file = join(dir, 'custom.yml')
    writeFileSync(file, 'api_name: from-yaml\nserver:\n  port: 8026\n')
    writeFileSync(
      join(dir, '.env'),
      [
        'HITOKOTO_API_NAME=00123',
        'HITOKOTO_SERVER__PORT=8027',
        'HITOKOTO_DEV=false',
      ].join('\n'),
    )
    const overrides = {
      ...env,
      HITOKOTO_DATA_DIR: dir,
      api_name: undefined,
      DEV: undefined,
    }
    core = spawnCore(overrides, ['-c', file, '-D'])
    await waitReady(core, url + '/', 30000)
    expect((await request(url).get('/test').expect(200)).body.server_id).toBe(
      '00123',
    )
    await stopCore(core)
    core = spawnCore({ ...overrides, HITOKOTO_DEV: 'false' }, [
      '-c',
      file,
      '-D',
    ])
    await waitReady(core, url + '/', 30000)
    await request(url).get('/test').expect(404)
    await stopCore(core)
    core = spawnCore(overrides, ['--server.port=8025'])
    expect((await core.exited).code).toBe(2)
  }, 60000)

  it('isolates dev routes and handles a controlled failure', async () => {
    await start()
    await request(url).get('/test').expect(404)
    await request(url).get('/crash').expect(404)
    await stopCore(core)
    await start({ DEV: '1' })
    const { body } = await request(url)
      .get('/test?c=a&c=b')
      .set('Cookie', 'private-marker')
      .expect(200)
    expect(body.hostname).toBe('127.0.0.1')
    expect(body.queryParams.c).toEqual(['a', 'b'])
    expect(body.queryLength).toBe(2)
    expect(body.header.cookie).toBeUndefined()
    await request(url).get('/crash').set('Host', host).expect(500)
    await until(async () => (await status()).hosts[host]?.total === 1)
    await request(url).get('/ping').expect(200)
  }, 60000)

  it('releases a partially bound address and shares both listeners', async () => {
    server = createServer()
    server.listen(8025, '::1')
    await once(server, 'listening')
    const both = { 'server.hosts': '["127.0.0.1","::1"]' }
    core = spawnCore({ ...env, ...both })
    expect((await core.exited).code).toBe(1)
    server.close()
    await once(server, 'close')
    server = undefined
    await start(both)
    await request('http://[::1]:8025').get('/').set('Host', host).expect(200)
    await until(async () => (await status()).hosts[host]?.total === 1)
  }, 60000)

  it('serves while Redis is down, then imports once on restart', async () => {
    let reads = 0
    // Local RESP2 stub accepts only the two legacy keys in a single MGET.
    server = createServer((socket) => {
      let input = ''
      socket.on('data', (chunk) => {
        input += chunk.toString()
        if (!input.endsWith('cache:requests:hosts\r\n')) return
        if (
          input !==
          '*3\r\n$4\r\nMGET\r\n$14\r\ncache:requests\r\n$20\r\ncache:requests:hosts\r\n'
        ) {
          socket.destroy()
          return
        }
        reads++
        const hosts = JSON.stringify({ [host]: 85 })
        socket.end(
          '*2\r\n$3\r\n500\r\n$' + hosts.length + '\r\n' + hosts + '\r\n',
        )
      })
    })
    server.listen(0, '127.0.0.1')
    await once(server, 'listening')
    const redis = {
      'redis.host': '127.0.0.1',
      'redis.port': server.address().port,
    }
    server.close()
    await once(server, 'close')
    const dir = await start(redis)
    await request(url).get('/status').expect('x-hitokoto-history', 'pending')
    await request(url).get('/').set('Host', host).expect(200)
    await until(async () => (await status()).hosts[host]?.total === 1)
    await sleep(600)
    await stopCore(core)
    server.listen(redis['redis.port'], '127.0.0.1')
    await once(server, 'listening')
    for (let i = 0; i < 2; i++) {
      await start({ ...redis, HITOKOTO_DATA_DIR: dir })
      await until(async () => (await status()).hosts[host]?.total === 86)
      expect((await status()).hosts[host].past_minute).toBe(1)
      await sleep(500)
      await stopCore(core)
    }
    expect(reads).toBe(1)
  }, 90000)
})
