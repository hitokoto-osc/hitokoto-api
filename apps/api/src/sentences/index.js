'use strict'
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

class IndexBuilder {
  constructor() {
    this.categories = new Map() // key -> sentence objects
  }

  /** Register a category; it may stay empty (the bundle allows that). */
  category(key) {
    if (!this.categories.has(key)) this.categories.set(key, [])
    return this
  }

  /** Add one sentence (a parsed bundle element) to category `key`. */
  add(key, sentence) {
    this.category(key)
    this.categories.get(key).push(sentence)
    return this
  }

  /**
   * Build the index. `meta` is kept as is (bundle version, update time,
   * category list for /status, ...).
   */
  finish(meta = {}) {
    const categories = new Map()
    for (const [key, sentences] of this.categories) {
      categories.set(key, buildCategory(key, sentences))
    }
    this.categories = null
    return new SentenceIndex(categories, meta)
  }
}

function buildCategory(key, sentences) {
  // stable order: by length, then id, so the layout is deterministic
  sentences.sort((a, b) => a.length - b.length || a.id - b.id)
  const size = sentences.length
  const minLength = size ? sentences[0].length : 0
  const maxLength = size ? sentences[size - 1].length : 0
  // offsets[L] = first position whose length >= L, for L in [0, maxLength + 1]
  const offsets = new Uint32Array(maxLength + 2)
  let i = 0
  for (let length = 0; length <= maxLength + 1; length++) {
    while (i < size && sentences[i].length < length) i++
    offsets[length] = i
  }
  const payloads = new Array(size)
  const texts = new Array(size)
  for (let j = 0; j < size; j++) {
    payloads[j] = JSON.stringify(sentences[j])
    texts[j] = sentences[j].hitokoto
  }
  return { key, size, minLength, maxLength, offsets, payloads, texts }
}

class SentenceIndex {
  constructor(categories, meta) {
    this.categories = categories // Map<key, category>
    this.keys = Array.from(categories.keys())
    this.meta = meta
    this.total = 0
    for (const category of categories.values()) this.total += category.size
  }

  /** Positions [start, end) of the sentences in `category` within [min, max]. */
  static window(category, min, max) {
    if (category.size === 0 || max < min) return [0, 0]
    if (max < category.minLength || min > category.maxLength) return [0, 0]
    const lo = min < 0 ? 0 : min
    const hi = max > category.maxLength ? category.maxLength : max
    return [category.offsets[lo], category.offsets[hi + 1]]
  }

  /** Number of sentences of the given categories (all if empty) in [min, max]. */
  count(min, max, keys = []) {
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
  pick(min, max, keys = [], random = Math.random) {
    const candidates = []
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

module.exports = { IndexBuilder, SentenceIndex }
