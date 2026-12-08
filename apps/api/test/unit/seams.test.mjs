// Test seams for the logger and the Redis cache (doc#79 Phase 2, #613).
import { existsSync, mkdtempSync, readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, describe, expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const nconf = require('nconf')
nconf.overrides({ redis: { host: '127.0.0.1', port: 6379 } })
const { default: Cache } = require('../../src/cache.ts')
const {
  default: logging,
  createLogger,
  setLogger,
} = require('../../src/logger.ts')

describe('logger', () => {
  test('createLogger writes errors to the given file', async () => {
    const logFile = join(mkdtempSync(join(tmpdir(), 'hitokoto-')), 'e.log')
    const logger = createLogger({ logFile, console: false })
    logger.info('not written')
    logger.error('written')
    // the file transport writes asynchronously
    let text = ''
    for (let i = 0; i < 50 && !text.includes('written'); i++) {
      await new Promise((resolve) => setTimeout(resolve, 50))
      text = existsSync(logFile) ? readFileSync(logFile, 'utf8') : ''
    }
    logger.end()
    expect(text).toContain('written')
    expect(text).not.toContain('not written')
  })

  test('setLogger replaces the shared logger', () => {
    const original = logging.logger
    const fake = { error() {} }
    try {
      expect(setLogger(fake)).toBe(fake)
      expect(logging.logger).toBe(fake)
    } finally {
      setLogger(original)
    }
  })
})

describe('Cache', () => {
  afterEach(() => {
    Cache.store = undefined
  })

  test('use() injects a client into the static API', async () => {
    const store = new Map()
    Cache.use({
      set: async (key, value) => store.set(key, value),
      get: async (key) => store.get(key) ?? null,
    })
    await Cache.set('answer', { value: 42 })
    expect(store.get('cache:answer')).toBe('{"value":42}')
    expect(await Cache.get('answer')).toEqual({ value: 42 })
  })

  test('useStore() takes any { get, set } store; ttl is passed on', async () => {
    const calls = []
    Cache.useStore({
      get: async () => null,
      set: async (...args) => calls.push(args),
    })
    await Cache.set('k', 'v', 60)
    expect(calls).toEqual([['cache:k', 'v', 60]])
    expect(await Cache.get('missing')).toBeNull()
  })

  test('RedisStore passes the TTL as EX', async () => {
    const calls = []
    const store = new Cache.RedisStore({ set: async (...a) => calls.push(a) })
    await store.set('a', '1', 5)
    await store.set('b', '2')
    expect(calls).toEqual([
      ['a', '1', 'EX', 5],
      ['b', '2'],
    ])
  })

  test.skipIf(process.env.HITOKOTO_TEST_REDIS !== '1')(
    'createClient() connects with config overrides (needs Redis)',
    async () => {
      // database 10 is the tests' own (test/support/process.cjs)
      const client = Cache.createClient({ db: 10, lazyConnect: true })
      try {
        await client.connect()
        expect(client.options.db).toBe(10)
        expect(await client.ping()).toBe('PONG')
      } finally {
        client.disconnect()
      }
    },
  )
})
