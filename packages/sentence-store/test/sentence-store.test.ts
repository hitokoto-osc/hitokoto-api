// Worker-side sentence store (src/store.ts): hot update.
import { readFileSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, expect, test } from 'vitest'
import { FIXTURES_DIR as FIXTURES } from '@hitokoto/test-fixtures'

import * as snapshot from '../src/snapshot.ts'
import { SentenceStore } from '../src/store.ts'
import type { Loaded } from '../src/store.ts'

const quiet = { warn() {}, error() {}, info() {}, verbose() {} }

// A root with snapshots of v1.0.0 (current) and v1.0.1 (pointer returned).
async function twoSnapshots() {
  const root = join(mkdtempSync(join(tmpdir(), 'hitokoto-store-')), 's')
  const sync = (dir) =>
    snapshot.sync({
      root,
      localDir: join(FIXTURES, dir),
      integrity: 'auto',
      logger: quiet,
    })
  const { pointer: older } = await sync('v1.0.0')
  const { pointer: newer } = await sync('v1.0.1')
  await snapshot.writePointer(root, older)
  return { root, older, newer }
}

function events(store) {
  const seen = []
  store.on('loaded', (e) => seen.push(['loaded', e.dir]))
  store.on('loadFailed', (e) => seen.push(['loadFailed', e.dir, e.code]))
  return seen
}

describe('SentenceStore', () => {
  test('init loads the snapshot named by the pointer', async () => {
    const { root, older } = await twoSnapshots()
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      pollMs: 0,
    }).init()
    expect(store.dir).toBe(older.dir)
    expect(store.index.total).toBe(46)
    expect(store.index.meta.bundle_version).toBe('1.0.1400')
  })

  test.each(['required', 'auto'] as const)(
    'rejects an invalid swap under %s',
    async (integrity) => {
      const { root, older, newer } = await twoSnapshots()
      if (integrity === 'required') {
        await expect(new SentenceStore({ root }).init()).rejects.toMatchObject({
          code: 'MissingIntegrity',
        })
      } else {
        const dir = join(root, older.dir)
        for (const record of JSON.parse(
          readFileSync(join(dir, 'version.json'), 'utf8'),
        ).sentences)
          writeFileSync(join(dir, record.path), '[]')
      }
      await snapshot.writePointer(root, newer)
      const store = await new SentenceStore({
        root,
        integrity,
        pollMs: 0,
        jitterMs: 0,
      }).init()
      const seen = events(store)
      const before = store.index
      await store.update(older)
      expect(store.index).toBe(before)
      expect(seen).toEqual([
        [
          'loadFailed',
          older.dir,
          integrity === 'required' ? 'MissingIntegrity' : 'EmptyBundle',
        ],
      ])
    },
  )

  test('init without a pointer throws', async () => {
    const root = mkdtempSync(join(tmpdir(), 'hitokoto-store-'))
    await expect(
      new SentenceStore({ integrity: 'auto', root }).init(),
    ).rejects.toThrow(/no sentence snapshot/)
  })

  test('update swaps the index; a reference taken before still works', async () => {
    const { root, newer } = await twoSnapshots()
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      jitterMs: 0,
      pollMs: 0,
    }).init()
    const seen = events(store)
    const before = store.index
    await store.update(newer)
    expect(store.index).not.toBe(before)
    expect(store.index.meta.bundle_version).toBe('1.0.1401')
    expect(store.index.total).toBe(43)
    // the old index is untouched: a request holding it finishes normally
    expect(before.total).toBe(46)
    expect(JSON.parse(before.pick(0, 1000, ['k']).payload).type).toBe('k')
    expect(seen).toEqual([['loaded', newer.dir]])
  })

  test('the same snapshot again is ignored', async () => {
    const { root, older } = await twoSnapshots()
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      jitterMs: 0,
      pollMs: 0,
    }).init()
    const seen = events(store)
    const index = store.index
    await store.update(older)
    expect(store.index).toBe(index)
    expect(seen).toEqual([])
  })

  test('notifications during a load: only the newest is loaded next', async () => {
    const { root, older, newer } = await twoSnapshots()
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      jitterMs: 0,
      pollMs: 0,
    }).init()
    const seen = events(store)
    const first = store.update(newer) // starts loading
    store.update(older) // superseded by the next one
    store.update({ ...newer }) // newest target
    await first
    expect(seen).toEqual([['loaded', newer.dir]])
    expect(store.dir).toBe(newer.dir)
  })

  test('a failed load keeps the old index', async () => {
    const { root, newer } = await twoSnapshots()
    writeFileSync(join(root, newer.dir, 'sentences/a.json'), '[{"id":')
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      jitterMs: 0,
      pollMs: 0,
    }).init()
    const seen = events(store)
    const index = store.index
    await store.update(newer)
    expect(store.index).toBe(index)
    expect(seen).toEqual([['loadFailed', newer.dir, 'UnexpectedEof']])
  })

  test('a missing snapshot directory is a load failure too', async () => {
    const { root, newer } = await twoSnapshots()
    rmSync(join(root, newer.dir), { recursive: true })
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      jitterMs: 0,
      pollMs: 0,
    }).init()
    const seen = events(store)
    await store.update(newer)
    expect(seen).toEqual([['loadFailed', newer.dir, 'Io']])
    expect(store.index.meta.bundle_version).toBe('1.0.1400')
  })

  test('polling the pointer catches a lost notification', async () => {
    const { root, newer } = await twoSnapshots()
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      jitterMs: 0,
      pollMs: 20,
    }).init()
    try {
      const loaded = new Promise<Loaded>((resolve) =>
        store.once('loaded', resolve),
      )
      await snapshot.writePointer(root, newer)
      expect((await loaded).dir).toBe(newer.dir)
      expect(store.index.meta.bundle_version).toBe('1.0.1401')
    } finally {
      store.stop()
    }
  })

  test('jitter delays the load by at most jitterMs', async () => {
    const { root, newer } = await twoSnapshots()
    const store = await new SentenceStore({
      integrity: 'auto',
      root,
      jitterMs: 50,
      pollMs: 0,
    }).init()
    const started = Date.now()
    await store.update(newer)
    expect(store.dir).toBe(newer.dir)
    expect(Date.now() - started).toBeLessThan(2000)
  })
})
