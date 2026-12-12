// The sentence index a worker serves from (doc#79 §5.6).
//
// - loads the snapshot named by the pointer file at startup, without IPC;
// - on a `sentencesUpdated` notification, waits a random delay (so the
//   workers do not all rebuild at once), builds the new index category by
//   category while still serving the old one, then swaps the reference;
// - loads one snapshot at a time: notifications arriving meanwhile only
//   keep the newest target;
// - a failed load keeps the old index;
// - checks the pointer file now and then, in case a notification was lost.
//
// A request takes `store.index` once and uses that reference to the end,
// so a swap never mixes two versions; the old index is collected when the
// last request using it finishes.
import { EventEmitter } from 'node:events'
import path from 'node:path'
import { readBundle } from './read.ts'
import { readPointer, checkSnapshot } from './snapshot.ts'
import type { Pointer, IntegrityMode } from './snapshot.ts'
import type { SentenceIndex } from './sentence-index.ts'

const nextTick = () => new Promise<void>((resolve) => setImmediate(resolve))
const sleep = (ms: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, ms))

export interface StoreOptions {
  /** DATA_DIR/sentences */
  root: string
  /** upper bound of the random delay before loading a notified snapshot */
  jitterMs?: number
  integrity?: IntegrityMode
  /** how often to check the pointer file (0: never) */
  pollMs?: number
}

/** 'loaded' event data */
export interface Loaded {
  dir: string
  bundle_version: string | undefined
  total: number
  ms: number
}

/** 'loadFailed' event data */
export interface LoadFailed {
  dir: string
  code: string
  message: string
}

interface StoreEvents {
  loaded: [Loaded]
  loadFailed: [LoadFailed]
}

export class SentenceStore extends EventEmitter<StoreEvents> {
  readonly root: string
  readonly integrity: IntegrityMode
  readonly jitterMs: number
  readonly pollMs: number
  /** the index being served; take it once per request */
  index: SentenceIndex | null = null
  /** the snapshot the index was built from */
  dir: string | null = null
  #pending: Pointer | null = null // newest pointer waiting to be loaded
  #loading: Promise<void> | null = null // the running load loop
  #timer: NodeJS.Timeout | null = null

  constructor({
    root,
    integrity = 'required',
    jitterMs = 1000,
    pollMs = 5 * 60 * 1000,
  }: StoreOptions) {
    super()
    this.root = root
    this.integrity = integrity
    this.jitterMs = jitterMs
    this.pollMs = pollMs
  }

  /** Load the snapshot named by the pointer file; throws on failure. */
  async init(): Promise<this> {
    const pointer = readPointer(this.root)
    if (!pointer) throw new Error(`no sentence snapshot in ${this.root}`)
    await this.#load(pointer, false)
    if (this.pollMs > 0) {
      this.#timer = setInterval(() => this.#poll(), this.pollMs)
      this.#timer.unref()
    }
    return this
  }

  stop(): void {
    if (this.#timer) clearInterval(this.#timer)
    this.#timer = null
  }

  /**
   * A new snapshot was committed. Resolves when the store has caught up
   * (loaded it, or failed and kept the old index).
   */
  update(pointer: Pointer | null | undefined): Promise<void> {
    if (!pointer?.dir) return this.#loading ?? Promise.resolve()
    if (pointer.dir === this.dir && !this.#loading) return Promise.resolve()
    this.#pending = pointer
    this.#loading ??= this.#drain().finally(() => {
      this.#loading = null
    })
    return this.#loading
  }

  async #drain(): Promise<void> {
    while (this.#pending) {
      const pointer: Pointer = this.#pending
      this.#pending = null
      if (pointer.dir === this.dir) continue
      if (this.jitterMs > 0) await sleep(Math.random() * this.jitterMs)
      // a newer notification arrived while waiting: load that one instead
      if (this.#pending) continue
      try {
        await this.#load(pointer, true)
      } catch {
        // reported through the 'loadFailed' event; keep the old index
      }
    }
  }

  async #load(pointer: Pointer, yieldBetweenCategories: boolean) {
    const started = Date.now()
    try {
      const result = await readBundle(
        { dir: path.join(this.root, pointer.dir) },
        yieldBetweenCategories ? { pause: nextTick } : {},
      )
      checkSnapshot(result, { integrity: this.integrity, logger: console })
      const { index } = result
      this.index = index
      this.dir = pointer.dir
      this.emit('loaded', {
        dir: pointer.dir,
        bundle_version: index.meta.bundle_version,
        total: index.total,
        ms: Date.now() - started,
      })
    } catch (err) {
      const e = err as Error & { code?: string }
      this.emit('loadFailed', {
        dir: pointer.dir,
        code: e.code ?? e.name,
        message: e.message,
      })
      throw err
    }
  }

  #poll() {
    const pointer = readPointer(this.root)
    if (pointer && pointer.dir !== this.dir)
      this.update(pointer).catch(() => {})
  }
}
