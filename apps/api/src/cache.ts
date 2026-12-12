// Key-value cache for the NetEase extension. The static API (get / set /
// remember) works on a store with two methods:
//
//   get(key)             -> string | null
//   set(key, value, ttl) -> stores a string; ttl in seconds, optional
//
// RedisStore shares the cache between workers and instances; MemoryStore
// (src/utils/memoryStore.ts) is per process.
import nconf from 'nconf'
import { Redis } from 'ioredis'
import type { RedisOptions } from 'ioredis'
import logging from './logger.ts'
import { connectionConfig, watchConnection } from './utils/cache.ts'
import { MemoryStore } from './utils/memoryStore.ts'

const PREFIX = 'cache:'

export interface Store {
  get(key: string): Promise<string | null> | string | null
  set(key: string, value: string, ttl?: number): unknown
}

/** What RedisStore uses of an ioredis client. */
interface RedisLike {
  get(key: string): Promise<string | null>
  set(key: string, value: string, ...args: unknown[]): Promise<unknown>
}

/** Store backed by an ioredis client (or anything with its get/set). */
export class RedisStore implements Store {
  client: RedisLike

  constructor(client: RedisLike) {
    this.client = client
  }

  get(key: string) {
    return this.client.get(key)
  }

  set(key: string, value: string, ttl?: number) {
    return ttl
      ? this.client.set(key, value, 'EX', ttl)
      : this.client.set(key, value)
  }
}

type Caller<P extends unknown[]> = (...params: P) => unknown

export default class Cache {
  static store: Store | undefined
  static RedisStore = RedisStore

  /**
   * Factory: a new ioredis client from the `redis:*` config, merged with
   * `overrides` (e.g. { db: 13 } in tests).
   */
  static createClient(overrides: RedisOptions = {}) {
    return new Redis({ ...connectionConfig(), ...overrides })
  }

  /** Factory: an in-process LRU store sized by `cache:memory_*`. */
  static createMemoryStore() {
    return new MemoryStore({
      maxEntries: Number(nconf.get('cache:memory_max_entries')) || 1000,
      maxBytes: Number(nconf.get('cache:memory_max_bytes')) || 32 * 1024 * 1024,
    })
  }

  /** Injection point: use `store` ({ get, set }) from now on. */
  static useStore(store: Store) {
    this.store = store
    return this
  }

  /** Injection point: use a Redis client (ioredis get/set) from now on. */
  static use(client: RedisLike) {
    return this.useStore(new RedisStore(client))
  }

  /** Whether a Redis server is configured (redis.host). */
  static redisConfigured() {
    return !!nconf.get('redis:host')
  }

  /**
   * The store, created on first use: Redis when it is configured, else an
   * in-process LRU (doc#79 Q16, Q18).
   */
  static getStore(): Store {
    if (!this.store) {
      if (this.redisConfigured()) {
        const client = this.createClient()
        watchConnection(client)
        this.store = new RedisStore(client)
      } else {
        this.store = this.createMemoryStore()
      }
    }
    return this.store
  }

  static async set(key: string, v: unknown, time?: number) {
    const value = typeof v === 'object' ? JSON.stringify(v) : String(v)
    return this.getStore().set(PREFIX + key, value, time)
  }

  // cached values are JSON from upstream APIs: callers know their shape
  static async get(key: string, toJson = true): Promise<any> {
    const data = (await this.getStore().get(PREFIX + key)) ?? null
    if (!toJson) return data
    try {
      return JSON.parse(data as string)
    } catch (e) {
      return data
    }
  }

  /**
   * Call Caller and store, or return cached Caller Data
   * @param key
   * @param time ttl in seconds
   * @param caller the callerFunc
   * @param callerParams the callerFunc params
   * @param toJSON
   * @param options
   */
  static async remember<P extends unknown[]>(
    key: string,
    time: number,
    caller: Caller<P>,
    callerParams: P = [] as unknown as P,
    toJSON = true,
    options?: { nocache?: boolean },
  ): Promise<any> {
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

const callAndStore = async <P extends unknown[]>(
  caller: Caller<P>,
  params: P,
  key: string,
  time: number,
) => {
  const data = await caller(...params)
  if (data) {
    Cache.set(key, data, time).catch((err) => {
      logging.logger.error(`[cache] store data err: ${err.stack}`)
    })
  }
  return data
}
