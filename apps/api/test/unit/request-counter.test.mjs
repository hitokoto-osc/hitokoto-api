// Request counters in the primary (src/requests/counter.js), doc#79 Q17.
import { mkdtempSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import fsp from 'node:fs/promises'
import { describe, expect, test, vi } from 'vitest'

const require = createRequire(import.meta.url)
const counting = require('../../src/requests/counter.ts')
const { RequestCounter, SLOTS } = counting

const T0 = 1_800_000_000 // a second

// Run `seconds` seconds, adding `perSecond` requests before each tick.
function run(counter, from, seconds, perSecond = {}) {
  for (let s = from; s < from + seconds; s++) {
    counter.add(perSecond)
    counter.tick(s)
  }
  return from + seconds
}

describe('RequestCounter', () => {
  test('adds worker reports', () => {
    const c = new RequestCounter()
    c.add({ all: 3, hosts: { 'v1.hitokoto.cn': 2 } })
    c.add({ all: 2, hosts: { 'v1.hitokoto.cn': 1, 'api.hitokoto.cn': 1 } })
    c.add({ all: NaN, hosts: { x: 'nope' } })
    expect(c.toJSON()).toEqual({
      all: 5,
      hosts: { 'v1.hitokoto.cn': 3, 'api.hitokoto.cn': 1 },
    })
  })

  test('nothing recorded yet: totals only, differences null', () => {
    const c = new RequestCounter()
    c.add({ all: 7 })
    const { all } = c.summary(T0)
    expect(all).toMatchObject({
      total: 7,
      past_minute: null,
      past_hour: null,
      past_day: null,
    })
    expect(all.day_map).toHaveLength(24)
    expect(all.five_minutes_map).toHaveLength(5)
    expect(all.day_map.every((v) => v === null)).toBe(true)
  })

  test('past minute / hour / day and the maps', () => {
    const c = new RequestCounter()
    // 1 request per second for 25 hours + 10 minutes
    const end = run(c, T0, 25 * 3600 + 600, { all: 1 })
    const at = end - 1
    const { all } = c.summary(at)
    expect(all.total).toBe(25 * 3600 + 600)
    expect(all.past_minute).toBe(60)
    expect(all.past_hour).toBe(3600)
    expect(all.past_day).toBe(86400)
    expect(all.day_map).toEqual(Array(24).fill(3600))
    expect(all.five_minutes_map).toEqual(Array(5).fill(60))
  })

  test('hosts: only the listed hosts with requests; first day_map point 0 without history', () => {
    const c = new RequestCounter()
    c.add({ all: 4, hosts: { 'v1.hitokoto.cn': 3, 'other.example': 1 } })
    c.tick(T0)
    const { hosts } = c.summary(T0)
    expect(Object.keys(hosts)).toEqual(['v1.hitokoto.cn'])
    expect(hosts['v1.hitokoto.cn']).toMatchObject({
      total: 3,
      past_minute: null,
      past_hour: null,
      past_day: null,
    })
    expect(hosts['v1.hitokoto.cn'].day_map[0]).toBe(0)
    expect(hosts['v1.hitokoto.cn'].day_map).toHaveLength(24)
  })

  test('hosts: differences once there is history', () => {
    const c = new RequestCounter()
    const host = { 'api.hitokoto.cn': 1 }
    let s = run(c, T0, 3600, { all: 1, hosts: host })
    s = run(c, s, 3600, { all: 2, hosts: { 'api.hitokoto.cn': 2 } })
    const stats = c.summary(s - 1).hosts['api.hitokoto.cn']
    expect(stats.total).toBe(10800)
    expect(stats.past_minute).toBe(120)
    expect(stats.past_hour).toBe(7200)
    expect(stats.past_day).toBeNull() // no record a day ago
    // one hour ago: recorded; two hours ago: before the first record
    expect(stats.day_map.slice(0, 2)).toEqual([7200, null])
  })

  test('hosts: a host missing from an old record gives null', () => {
    const c = new RequestCounter()
    let s = run(c, T0, 120, { all: 1 })
    s = run(c, s, 1, { all: 1, hosts: { 'v1.hitokoto.cn': 5 } })
    expect(c.summary(s - 1).hosts['v1.hitokoto.cn'].past_minute).toBeNull()
  })

  test('a gap between ticks is filled with the totals at the next tick', () => {
    const c = new RequestCounter()
    c.tick(T0)
    c.add({ all: 10 })
    c.tick(T0 + 120)
    expect(c.totalAt(T0 + 60)).toBe(10)
    expect(c.totalAt(T0)).toBe(0)
  })

  test('the ring wraps: records older than its size are gone', () => {
    const c = new RequestCounter()
    c.tick(T0)
    c.tick(T0 + SLOTS)
    expect(c.totalAt(T0)).toBeNull()
    expect(c.totalAt(T0 + SLOTS)).toBe(0)
  })

  test('save and load the totals', async () => {
    const file = join(mkdtempSync(join(tmpdir(), 'hitokoto-req-')), 'r.json')
    const c = new RequestCounter()
    c.add({ all: 9, hosts: { 'v1.hitokoto.cn': 4 } })
    await counting.save(file, c)
    const restored = new RequestCounter()
    restored.restore(counting.load(file))
    expect(restored.toJSON()).toEqual(c.toJSON())
    counting.saveSync(file, restored)
    expect(counting.load(file)).toMatchObject({ all: 9 })
    expect(counting.load(join(file, 'missing'))).toBeNull()
  })

  test('slow periodic writes serialize and cannot overwrite the exit total', async () => {
    const file = join(mkdtempSync(join(tmpdir(), 'hitokoto-req-')), 'r.json')
    const c = new RequestCounter()
    const started = Promise.withResolvers()
    const resume = Promise.withResolvers()
    const write = fsp.writeFile
    const spy = vi
      .spyOn(fsp, 'writeFile')
      .mockImplementationOnce(async (...args) => {
        await write(...args)
        started.resolve()
        await resume.promise
      })
    try {
      c.add({ all: 1 })
      const first = counting.save(file, c)
      await started.promise
      const second = counting.save(file, c)
      c.add({ all: 2 })
      counting.saveSync(file, c)
      expect(counting.load(file).all).toBe(3)
      resume.resolve()
      await Promise.all([first, second])
      expect(spy).toHaveBeenCalledTimes(1)
      expect(counting.load(file).all).toBe(3)
    } finally {
      resume.resolve()
      spy.mockRestore()
    }
    await Promise.all(Array.from({ length: 10 }, () => counting.save(file, c)))
    expect(counting.load(file).all).toBe(3)
  })

  test('restore accepts the old Redis values (strings)', () => {
    const c = new RequestCounter()
    c.restore({ all: '12', hosts: { 'v1.hitokoto.cn': '5', bad: 'x' } })
    expect(c.toJSON()).toEqual({ all: 12, hosts: { 'v1.hitokoto.cn': 5 } })
  })
})
