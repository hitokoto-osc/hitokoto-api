// In-memory sentence index (src/sentences/index.js), doc#79 Phase 3 p3/01.
import { readdirSync, readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { describe, expect, test } from 'vitest'
import { pathToFileURL } from 'node:url'
import { fixtureDir } from '@hitokoto/test-fixtures'
import { chiSquareP, seeded } from '../support/stats.mjs'

const require = createRequire(import.meta.url)
const { IndexBuilder } = require('../../src/sentences/index.js')

const FIXTURE = pathToFileURL(fixtureDir('v1.0.0') + '/')
const read = (path) => readFileSync(new URL(path, FIXTURE), 'utf8')

function fixtureIndex() {
  const version = JSON.parse(read('version.json'))
  const builder = new IndexBuilder()
  const all = []
  for (const record of version.sentences) {
    builder.category(record.key)
    for (const sentence of JSON.parse(read(record.path))) {
      builder.add(record.key, sentence)
      all.push(sentence)
    }
  }
  return { index: builder.finish({ version }), all, version }
}

// Synthetic categories with clustered and sparse lengths, gaps, duplicates
// and lengths above 1000.
function syntheticIndex() {
  const random = seeded(7)
  const builder = new IndexBuilder()
  const all = []
  let id = 0
  const shapes = {
    dense: () => 1 + Math.floor(random() * 40),
    sparse: () => Math.floor(random() * 1200),
    gap: () => (random() < 0.5 ? 5 + Math.floor(random() * 5) : 900),
    one: () => 300,
  }
  const sizes = { dense: 400, sparse: 300, gap: 50, one: 1 }
  builder.category('empty')
  for (const [key, length] of Object.entries(shapes)) {
    for (let i = 0; i < sizes[key]; i++) {
      const sentence = { id: id++, hitokoto: `${key}-${i}`, type: key }
      sentence.length = length()
      builder.add(key, sentence)
      all.push(sentence)
    }
  }
  return { index: builder.finish(), all }
}

const brute = (all, min, max, keys) =>
  all.filter(
    (s) =>
      s.length >= min &&
      s.length <= max &&
      (keys.length === 0 || keys.includes(s.type)),
  ).length

describe('window counts equal brute-force filtering', () => {
  test('fixture: every [min, max] in [0, 1000]²', () => {
    const { index, all } = fixtureIndex()
    // count per length once, then the brute force is a prefix sum
    for (let min = 0; min <= 1000; min++) {
      let expected = brute(all, min, min, [])
      for (let max = min; max <= 1000; max++) {
        if (max > min) expected += brute(all, max, max, [])
        if (index.count(min, max) !== expected) {
          throw new Error(`count(${min}, ${max}) = ${index.count(min, max)}`)
        }
      }
    }
  })

  test('fixture: each category on its own', () => {
    const { index, all } = fixtureIndex()
    for (const key of index.keys) {
      for (let min = 0; min <= 1000; min += 3) {
        for (let max = min; max <= 1000; max += 5) {
          expect(index.count(min, max, [key])).toBe(brute(all, min, max, [key]))
        }
      }
    }
  })

  test('synthetic categories, including lengths above 1000', () => {
    const { index, all } = syntheticIndex()
    for (const keys of [[], ['dense'], ['sparse', 'gap'], ['one', 'empty']]) {
      for (let min = -2; min <= 1210; min += 7) {
        for (let max = min; max <= 1210; max += 11) {
          expect(index.count(min, max, keys)).toBe(brute(all, min, max, keys))
        }
      }
    }
  })
})

describe('pick', () => {
  test('only returns sentences inside the window and the categories', () => {
    const { index } = syntheticIndex()
    const random = seeded(1)
    for (let n = 0; n < 2000; n++) {
      const min = Math.floor(random() * 1100)
      const max = min + Math.floor(random() * 200)
      const keys = random() < 0.5 ? [] : ['sparse', 'gap']
      const hit = index.pick(min, max, keys, random)
      if (index.count(min, max, keys) === 0) {
        expect(hit).toBeNull()
        continue
      }
      const sentence = JSON.parse(hit.payload)
      expect(sentence.length).toBeGreaterThanOrEqual(min)
      expect(sentence.length).toBeLessThanOrEqual(max)
      if (keys.length) expect(keys).toContain(sentence.type)
      expect(hit.text).toBe(sentence.hitokoto)
    }
  })

  test('a category without a sentence in the window is not drawn (Q14)', () => {
    // 'gap' spans [5, 900] but has nothing in [100, 200]; 'sparse' has some.
    // Drawing 'gap' first used to answer 400 ("spurious 400").
    const { index } = syntheticIndex()
    expect(index.count(100, 200, ['gap'])).toBe(0)
    const random = seeded(2)
    for (let n = 0; n < 500; n++) {
      const hit = index.pick(100, 200, ['gap', 'sparse'], random)
      expect(JSON.parse(hit.payload).type).toBe('sparse')
    }
  })

  test('boundaries', () => {
    const { index } = syntheticIndex()
    const one = (min, max) => index.pick(min, max, ['one'])
    expect(JSON.parse(one(300, 300).payload).length).toBe(300)
    expect(one(0, 300)).not.toBeNull()
    expect(one(300, 5000)).not.toBeNull()
    expect(one(-10, 300)).not.toBeNull()
    expect(one(301, 1000)).toBeNull()
    expect(one(0, 299)).toBeNull()
    expect(one(300, 299)).toBeNull()
    expect(index.pick(0, 1000, ['empty'])).toBeNull()
    expect(index.pick(0, 1000, ['nope'])).toBeNull()
    expect(index.pick(0, 1000, ['nope', 'one'])).not.toBeNull()
  })

  test('an empty index answers null', () => {
    const index = new IndexBuilder().category('a').finish()
    expect(index.total).toBe(0)
    expect(index.pick(0, 1000)).toBeNull()
  })

  test('distribution: uniform over categories, then within (χ², 10⁵ draws)', () => {
    const { index } = fixtureIndex()
    const random = seeded(42)
    const [min, max] = [0, 30]
    const expected = new Map() // payload -> probability
    const live = index.keys.filter((k) => index.count(min, max, [k]) > 0)
    for (const key of live) {
      const category = index.categories.get(key)
      const n = index.count(min, max, [key])
      for (let i = 0; i < category.size; i++) {
        const length = JSON.parse(category.payloads[i]).length
        if (length >= min && length <= max) {
          expected.set(category.payloads[i], 1 / live.length / n)
        }
      }
    }
    const draws = 100000
    const observed = new Map()
    for (let n = 0; n < draws; n++) {
      const { payload } = index.pick(min, max, [], random)
      observed.set(payload, (observed.get(payload) ?? 0) + 1)
    }
    expect([...observed.keys()].every((p) => expected.has(p))).toBe(true)
    let chi = 0
    for (const [payload, p] of expected) {
      const e = p * draws
      chi += ((observed.get(payload) ?? 0) - e) ** 2 / e
    }
    expect(chiSquareP(chi, expected.size - 1)).toBeGreaterThan(0.001)
  })
})

describe('payloads', () => {
  test('equal JSON.stringify of each fixture element, byte for byte', () => {
    const { index } = fixtureIndex()
    const dir = new URL('sentences/', FIXTURE)
    for (const file of readdirSync(dir)) {
      const key = file.replace(/\.json$/, '')
      const expected = JSON.parse(read(`sentences/${file}`))
        .map((s) => JSON.stringify(s))
        .sort()
      expect([...index.categories.get(key).payloads].sort()).toEqual(expected)
    }
  })

  test('meta and totals', () => {
    const { index, all, version } = fixtureIndex()
    expect(index.total).toBe(all.length)
    expect(index.keys).toEqual(version.sentences.map((r) => r.key))
    expect(index.meta.version).toBe(version)
  })
})
