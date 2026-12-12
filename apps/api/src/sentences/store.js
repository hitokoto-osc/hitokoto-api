'use strict'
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
const path = require('path')
const { EventEmitter } = require('events')
const { readBundle } = require('./read')
const { readPointer } = require('./snapshot')

const nextTick = () => new Promise((resolve) => setImmediate(resolve))
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

class SentenceStore extends EventEmitter {
  /**
   * @param {object} options
   * @param {string} options.root DATA_DIR/sentences
   * @param {number} [options.jitterMs] upper bound of the random delay
   *   before loading a notified snapshot
   * @param {number} [options.pollMs] how often to check the pointer file
   *   (0: never)
   */
  constructor({ root, jitterMs = 1000, pollMs = 5 * 60 * 1000 } = {}) {
    super()
    this.root = root
    this.jitterMs = jitterMs
    this.pollMs = pollMs
    /** @type {import('./index').SentenceIndex | null} */
    this.index = null
    this.dir = null // snapshot the index was built from
    this.pending = null // newest pointer waiting to be loaded
    this.loading = null // promise of the running load loop
    this.timer = null
  }

  /** Load the snapshot named by the pointer file; throws on failure. */
  async init() {
    const pointer = readPointer(this.root)
    if (!pointer) throw new Error(`no sentence snapshot in ${this.root}`)
    await this.#load(pointer, false)
    if (this.pollMs > 0) {
      this.timer = setInterval(() => this.#poll(), this.pollMs)
      this.timer.unref()
    }
    return this
  }

  stop() {
    clearInterval(this.timer)
    this.timer = null
  }

  /**
   * A new snapshot was committed. Resolves when the store has caught up
   * (loaded it, or failed and kept the old index).
   */
  update(pointer) {
    if (!pointer?.dir) return this.loading ?? Promise.resolve()
    if (pointer.dir === this.dir && !this.loading) return Promise.resolve()
    this.pending = pointer
    this.loading ??= this.#drain().finally(() => {
      this.loading = null
    })
    return this.loading
  }

  async #drain() {
    while (this.pending) {
      const pointer = this.pending
      this.pending = null
      if (pointer.dir === this.dir) continue
      if (this.jitterMs > 0) await sleep(Math.random() * this.jitterMs)
      // a newer notification arrived while waiting: load that one instead
      if (this.pending) continue
      try {
        await this.#load(pointer, true)
      } catch {
        // reported through the 'loadFailed' event; keep the old index
      }
    }
  }

  async #load(pointer, yieldBetweenCategories) {
    const started = Date.now()
    try {
      const { index } = await readBundle(
        { dir: path.join(this.root, pointer.dir) },
        yieldBetweenCategories ? { pause: nextTick } : {},
      )
      this.index = index
      this.dir = pointer.dir
      this.emit('loaded', {
        dir: pointer.dir,
        bundle_version: index.meta.bundle_version,
        total: index.total,
        ms: Date.now() - started,
      })
    } catch (err) {
      this.emit('loadFailed', {
        dir: pointer.dir,
        code: err.code ?? err.name,
        message: err.message,
      })
      throw err
    }
  }

  #poll() {
    const pointer = readPointer(this.root)
    if (pointer && pointer.dir !== this.dir) this.update(pointer)
  }
}

module.exports = { SentenceStore }
