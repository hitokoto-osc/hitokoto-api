// In-memory sentence index (doc#79 Phase 3, §5).
//
// Per category the sentences are sorted by their `length` field (the value
// the length parameters filter on) and an offset table gives, for every
// length L, the first position whose length is >= L. A [min, max] window is
// then two array reads instead of a range query.
//
// Every sentence is kept as the JSON text served by `encode=json` (the
// object re-serialized, as Redis stored it before) plus its `hitokoto` text
// for `encode=text` / `encode=js`, so a request never parses or serializes.
import type { Sentence } from '@hitokoto/bundle-parser'

export interface IndexMeta {
  bundle_version?: string
  protocol_version?: string
  updated_at?: number
  integrity?: Integrity
  /** category keys of categories.json, for /status */
  categories?: string[]
  [key: string]: unknown
}

export type Integrity = 'sha256' | 'none' | 'partial'

export interface Category {
  key: string
  size: number
  minLength: number
  maxLength: number
  /** offsets[L] = first position whose length >= L, for L in [0, maxLength + 1] */
  offsets: Uint32Array
  payloads: string[]
  texts: string[]
}

export interface Picked {
  /** the sentence as JSON text */
  payload: string
  /** its `hitokoto` field */
  text: string
}

export class IndexBuilder {
  #categories: Map<string, Sentence[]> | null = new Map()

  #open(): Map<string, Sentence[]> {
    if (!this.#categories) throw new Error('IndexBuilder: already finished')
    return this.#categories
  }

  /** Register a category; it may stay empty (the bundle allows that). */
  category(key: string): this {
    const categories = this.#open()
    if (!categories.has(key)) categories.set(key, [])
    return this
  }

  /** Add one sentence (a parsed bundle element) to category `key`. */
  add(key: string, sentence: Sentence): this {
    this.category(key)
    this.#open().get(key)!.push(sentence)
    return this
  }

  /**
   * Build the index. `meta` is kept as is (bundle version, update time,
   * category list for /status, ...).
   */
  finish(meta: IndexMeta = {}): SentenceIndex {
    const categories = new Map<string, Category>()
    for (const [key, sentences] of this.#open()) {
      categories.set(key, buildCategory(key, sentences))
    }
    this.#categories = null
    return new SentenceIndex(categories, meta)
  }
}

function buildCategory(key: string, sentences: Sentence[]): Category {
  // stable order: by length, then id, so the layout is deterministic
  sentences.sort((a, b) => a.length - b.length || a.id - b.id)
  const size = sentences.length
  const minLength = size ? sentences[0].length : 0
  const maxLength = size ? sentences[size - 1].length : 0
  const offsets = new Uint32Array(maxLength + 2)
  let i = 0
  for (let length = 0; length <= maxLength + 1; length++) {
    while (i < size && sentences[i].length < length) i++
    offsets[length] = i
  }
  const payloads = new Array<string>(size)
  const texts = new Array<string>(size)
  for (let j = 0; j < size; j++) {
    payloads[j] = JSON.stringify(sentences[j])
    texts[j] = sentences[j].hitokoto
  }
  return { key, size, minLength, maxLength, offsets, payloads, texts }
}

export class SentenceIndex {
  readonly categories: Map<string, Category>
  readonly keys: string[]
  readonly meta: IndexMeta
  readonly total: number

  constructor(categories: Map<string, Category>, meta: IndexMeta) {
    this.categories = categories
    this.keys = Array.from(categories.keys())
    this.meta = meta
    let total = 0
    for (const category of categories.values()) total += category.size
    this.total = total
  }

  /** Positions [start, end) of the sentences in `category` within [min, max]. */
  static window(
    category: Category,
    min: number,
    max: number,
  ): [number, number] {
    if (category.size === 0 || max < min) return [0, 0]
    if (max < category.minLength || min > category.maxLength) return [0, 0]
    const lo = min < 0 ? 0 : min
    const hi = max > category.maxLength ? category.maxLength : max
    return [category.offsets[lo], category.offsets[hi + 1]]
  }

  /** Number of sentences of the given categories (all if empty) in [min, max]. */
  count(min: number, max: number, keys: string[] = []): number {
    let n = 0
    for (const key of keys.length ? keys : this.keys) {
      const category = this.categories.get(key)
      if (category === undefined) continue
      const [start, end] = SentenceIndex.window(category, min, max)
      n += end - start
    }
    return n
  }

  /**
   * Pick a random sentence whose length is in [min, max] from the given
   * categories (all if empty; unknown keys are skipped, a key given twice
   * counts twice). The distribution is the one the API has always had
   * (doc#79 Q14): uniform over the categories, then uniform inside the
   * chosen one; but only categories that have a sentence in the window
   * take part, so a request never fails when some category could serve it.
   * Returns null when no sentence matches.
   */
  pick(
    min: number,
    max: number,
    keys: string[] = [],
    random: () => number = Math.random,
  ): Picked | null {
    const candidates: Array<[Category, number, number]> = []
    for (const key of keys.length ? keys : this.keys) {
      const category = this.categories.get(key)
      if (category === undefined) continue
      const [start, end] = SentenceIndex.window(category, min, max)
      if (end > start) candidates.push([category, start, end])
    }
    if (candidates.length === 0) return null
    const [category, start, end] =
      candidates[Math.floor(random() * candidates.length)]
    const i = start + Math.floor(random() * (end - start))
    return { payload: category.payloads[i], text: category.texts[i] }
  }
}
