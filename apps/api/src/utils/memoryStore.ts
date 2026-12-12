// In-process cache store for src/cache.js when no Redis is configured
// (doc#79 Q18): least recently used entries go first once the entry or
// size limit is reached, and every entry may expire.

interface Entry {
  value: string
  bytes: number
  /** ms timestamp, 0: never */
  expires: number
}

export interface MemoryStoreOptions {
  maxEntries?: number
  /**
   * limit on the stored strings (UTF-16 code units × 2, an estimate of
   * their heap size)
   */
  maxBytes?: number
  /** clock in ms (tests) */
  now?: () => number
}

export class MemoryStore {
  readonly maxEntries: number
  readonly maxBytes: number
  readonly now: () => number
  /** oldest first */
  readonly entries = new Map<string, Entry>()
  bytes = 0

  constructor({
    maxEntries = 1000,
    maxBytes = 32 * 1024 * 1024,
    now = Date.now,
  }: MemoryStoreOptions = {}) {
    this.maxEntries = maxEntries
    this.maxBytes = maxBytes
    this.now = now
  }

  get size() {
    return this.entries.size
  }

  async get(key: string): Promise<string | null> {
    const entry = this.entries.get(key)
    if (!entry) return null
    if (entry.expires !== 0 && entry.expires <= this.now()) {
      this.#delete(key, entry)
      return null
    }
    // most recently used goes to the end
    this.entries.delete(key)
    this.entries.set(key, entry)
    return entry.value
  }

  async set(key: string, value: unknown, ttl?: number): Promise<'OK'> {
    const text = String(value)
    const bytes = (key.length + text.length) * 2
    const old = this.entries.get(key)
    if (old) this.#delete(key, old)
    if (bytes > this.maxBytes) return 'OK' // too big to keep at all
    this.entries.set(key, {
      value: text,
      bytes,
      expires: ttl ? this.now() + ttl * 1000 : 0,
    })
    this.bytes += bytes
    this.#evict()
    return 'OK'
  }

  #delete(key: string, entry: Entry) {
    this.entries.delete(key)
    this.bytes -= entry.bytes
  }

  #evict() {
    const now = this.now()
    // expired entries first, then the least recently used
    for (const [key, entry] of this.entries) {
      if (entry.expires !== 0 && entry.expires <= now) this.#delete(key, entry)
    }
    for (const [key, entry] of this.entries) {
      if (this.entries.size <= this.maxEntries && this.bytes <= this.maxBytes) {
        break
      }
      this.#delete(key, entry)
    }
  }
}
