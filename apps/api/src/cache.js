'use strict'
// Key-value cache for the NetEase extension. The static API (get / set / remember) works on a
// store with two methods:
//
//   get(key)             -> string | null
//   set(key, value, ttl) -> stores a string; ttl in seconds, optional
//
// RedisStore shares the cache between workers and instances; MemoryStore
// (src/utils/memoryStore.js) is per process.

const PREFIX = 'cache:'

/** Store backed by an ioredis client (or anything with its get/set). */
class RedisStore {
  constructor(client) {
    this.client = client
  }

  get(key) {
    return this.client.get(key)
  }

  set(key, value, ttl) {
    return ttl
      ? this.client.set(key, value, 'EX', ttl)
      : this.client.set(key, value)
  }
}

class Cache {
  /**
   * Factory: a new ioredis client from the `redis:*` config, merged with
   * `overrides` (e.g. { db: 13 } in tests).
   */
  static createClient(overrides = {}) {
    const Redis = require('ioredis')
    const { connectionConfig } = require('./utils/cache.ts')
    return new Redis({ ...connectionConfig(), ...overrides })
  }

  /** Factory: an in-process LRU store sized by `cache:memory_*`. */
  static createMemoryStore() {
    const nconf = require('nconf')
    const { MemoryStore } = require('./utils/memoryStore.ts')
    return new MemoryStore({
      maxEntries: Number(nconf.get('cache:memory_max_entries')) || 1000,
      maxBytes: Number(nconf.get('cache:memory_max_bytes')) || 32 * 1024 * 1024,
    })
  }

  /** Injection point: use `store` ({ get, set }) from now on. */
  static useStore(store) {
    this.store = store
    return this
  }

  /** Injection point: use a Redis client (ioredis get/set) from now on. */
  static use(client) {
    return this.useStore(new RedisStore(client))
  }

  /** Whether a Redis server is configured (redis.host). */
  static redisConfigured() {
    return !!require('nconf').get('redis:host')
  }

  /**
   * The store, created on first use: Redis when it is configured, else an
   * in-process LRU (doc#79 Q16, Q18).
   */
  static getStore() {
    if (!this.store) {
      if (this.redisConfigured()) {
        const { watchConnection } = require('./utils/cache.ts')
        const client = this.createClient()
        watchConnection(client)
        this.store = new RedisStore(client)
      } else {
        this.store = this.createMemoryStore()
      }
    }
    return this.store
  }

  static async set(key, v, time) {
    const value = typeof v === 'object' ? JSON.stringify(v) : v
    return this.getStore().set(PREFIX + key, value, time)
  }

  static async get(key, toJson = true) {
    const data = (await this.getStore().get(PREFIX + key)) ?? null
    if (!toJson) return data
    try {
      return JSON.parse(data)
    } catch (e) {
      return data
    }
  }

  /**
   * Call Caller and store, or return cached Caller Data
   * @param {string} key
   * @param {number} time
   * @param {function} caller the callerFunc
   * @param {any[]} callerParams the callerFunc params
   * @param {boolean} toJSON
   * @param {object} options
   */
  static async remember(
    key,
    time,
    caller,
    callerParams = [],
    toJSON = true,
    options,
  ) {
    if (typeof caller !== 'function') {
      throw new Error('the remember caller must be a function')
    }
    if (options?.nocache) {
      return callAndStore(caller, callerParams, key, time)
    }
    return (
      (await this.get(key, toJSON)) ||
      callAndStore(caller, callerParams, key, time)
    )
  }
}

const callAndStore = async (caller, params, key, time) => {
  const data = await caller(...params)
  if (data) {
    Cache.set(key, data, time).catch((err) => {
      const { logger } = require('./logger')
      logger.error(`[cache] store data err: ${err.stack}`)
    })
  }
  return data
}

module.exports = Cache
module.exports.RedisStore = RedisStore
