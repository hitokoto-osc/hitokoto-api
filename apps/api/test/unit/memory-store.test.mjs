// In-process LRU cache store (src/utils/memoryStore.ts), doc#79 Q18.
import { createRequire } from 'node:module'
import { describe, expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const { MemoryStore } = require('../../src/utils/memoryStore.ts')
const { default: Cache } = require('../../src/cache.ts')

function clock(start = 1_000_000) {
  const c = { t: start, now: () => c.t }
  return c
}

describe('MemoryStore', () => {
  test('get returns what set stored, null otherwise', async () => {
    const store = new MemoryStore()
    await store.set('a', '1')
    expect(await store.get('a')).toBe('1')
    expect(await store.get('b')).toBeNull()
  })

  test('entries expire after their TTL (seconds)', async () => {
    const c = clock()
    const store = new MemoryStore({ now: c.now })
    await store.set('short', 'x', 5)
    await store.set('forever', 'y')
    c.t += 4999
    expect(await store.get('short')).toBe('x')
    c.t += 1
    expect(await store.get('short')).toBeNull()
    c.t += 10 ** 9
    expect(await store.get('forever')).toBe('y')
    expect(store.size).toBe(1)
  })

  test('the entry limit drops the least recently used', async () => {
    const store = new MemoryStore({ maxEntries: 3 })
    for (const k of ['a', 'b', 'c']) await store.set(k, k)
    await store.get('a') // a is now the most recently used
    await store.set('d', 'd')
    expect(store.size).toBe(3)
    expect(await store.get('b')).toBeNull()
    for (const k of ['a', 'c', 'd']) expect(await store.get(k)).toBe(k)
  })

  test('the size limit drops the least recently used', async () => {
    // each entry: (1 + 9) * 2 = 20 bytes
    const store = new MemoryStore({ maxBytes: 50 })
    await store.set('a', '123456789')
    await store.set('b', '123456789')
    await store.set('c', '123456789')
    expect(store.bytes).toBeLessThanOrEqual(50)
    expect(await store.get('a')).toBeNull()
    expect(await store.get('c')).toBe('123456789')
  })

  test('expired entries are dropped before live ones', async () => {
    const c = clock()
    const store = new MemoryStore({ maxEntries: 2, now: c.now })
    await store.set('live', '1')
    await store.set('old', '2', 1)
    c.t += 2000
    await store.set('new', '3')
    expect(await store.get('live')).toBe('1')
    expect(await store.get('new')).toBe('3')
  })

  test('overwriting keeps the byte count right; oversized values are not kept', async () => {
    const store = new MemoryStore({ maxBytes: 100 })
    await store.set('k', 'x'.repeat(10))
    await store.set('k', 'y')
    expect(store.bytes).toBe(4)
    await store.set('huge', 'z'.repeat(100))
    expect(await store.get('huge')).toBeNull()
    expect(await store.get('k')).toBe('y')
  })

  test('works behind Cache.remember', async () => {
    Cache.useStore(new MemoryStore())
    try {
      let calls = 0
      const caller = async () => ({ n: ++calls })
      expect(await Cache.remember('r', 60, caller)).toEqual({ n: 1 })
      await new Promise((resolve) => setImmediate(resolve))
      expect(await Cache.remember('r', 60, caller)).toEqual({ n: 1 })
      expect(calls).toBe(1)
    } finally {
      Cache.store = undefined
    }
  })
})

describe('Cache.createMemoryStore', () => {
  test('sizes the store from cache.memory_*', () => {
    const nconf = require('nconf')
    nconf.overrides({
      cache: { memory_max_entries: 7, memory_max_bytes: 4096 },
    })
    try {
      const store = Cache.createMemoryStore()
      expect(store).toMatchObject({ maxEntries: 7, maxBytes: 4096 })
    } finally {
      nconf.overrides({})
    }
  })
})

describe('Cache store selection (Redis is optional)', () => {
  test('without redis.host the cache stays in the process', async () => {
    const nconf = require('nconf')
    const { MemoryStore } = require('../../src/utils/memoryStore.ts')
    nconf.overrides({ redis: { host: '' } })
    Cache.store = undefined
    try {
      expect(Cache.redisConfigured()).toBe(false)
      expect(Cache.getStore()).toBeInstanceOf(MemoryStore)
      await Cache.set('k', { a: 1 }, 60)
      expect(await Cache.get('k')).toEqual({ a: 1 })
    } finally {
      Cache.store = undefined
      nconf.overrides({})
    }
  })

  test.skipIf(process.env.HITOKOTO_TEST_REDIS !== '1')(
    'with redis.host the cache is in Redis (needs Redis)',
    async () => {
      const nconf = require('nconf')
      nconf.overrides({
        redis: { host: '127.0.0.1', port: 6379, database: 10 },
      })
      Cache.store = undefined
      try {
        expect(Cache.getStore()).toBeInstanceOf(Cache.RedisStore)
        await Cache.set('k', 'v', 60)
        expect(await Cache.get('k')).toBe('v')
      } finally {
        Cache.store?.client.disconnect()
        Cache.store = undefined
        nconf.overrides({})
      }
    },
  )
})
