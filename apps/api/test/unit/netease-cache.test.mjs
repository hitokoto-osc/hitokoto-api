import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import Cache from '../../src/cache.ts'
import { sdk } from '../../src/extensions/netease_sdk.ts'
import lyric from '../../src/controllers/netease/lyric.ts'
import comments from '../../src/controllers/netease/music_comment.ts'
import playlist from '../../src/controllers/netease/playlist.ts'
import { getLyricWithCache } from '../../src/controllers/netease/_summary_wrapper.ts'

vi.mock('../../src/extensions/netease_sdk.ts', () => {
  const reply = (data) => ({ status: 200, body: { code: 200, ...data } })
  return {
    sdk: {
      lyric: vi.fn(async ({ id }) => reply({ lrc: { lyric: `song ${id}` } })),
      comment_music: vi.fn(async ({ id, limit, offset, before }) =>
        reply({ comments: [id, limit, offset, before ?? null] }),
      ),
      playlist_detail: vi.fn(async ({ id, s }) =>
        reply({ playlist: { id, s } }),
      ),
    },
  }
})

beforeEach(() => {
  Cache.useStore(Cache.createMemoryStore())
})
afterEach(() => {
  Cache.store = undefined
  vi.clearAllMocks()
})

async function request(controller, query = {}) {
  const ctx = {
    params: { id: '42' },
    request: {},
    query,
    get: () => 'localhost',
  }
  await controller(ctx)
  expect(ctx.status).toBe(200)
  return ctx.body
}

test('lyrics and comments never share data, even with legacy entries and nocache=false', async () => {
  await Cache.set('nm:lyric:42', { code: 200, comments: ['legacy'] })
  await Cache.set('nm:lyricSeries:42', { id: 42, lyric: { base: 'legacy' } })
  expect((await request(lyric)).lrc.lyric).toBe('song 42')
  const page = async (query) =>
    (await request(comments, { nocache: 'false', ...query })).comments
  expect(await page({})).toEqual([42, 20, 0, null])
  expect(await page({ offset: '20' })).toEqual([42, 20, 20, null])
  expect(await page({ limit: '10' })).toEqual([42, 10, 0, null])
  expect(await page({ before: '100' })).toEqual([42, 20, 0, 100])
  expect(await page({ before: '0' })).toEqual([42, 20, 0, 0])
  expect(await page({ limit: '20', offset: '0' })).toEqual([42, 20, 0, null])
  expect(sdk.comment_music).toHaveBeenCalledTimes(5)
  expect((await getLyricWithCache(42, {})).lyric.base).toBe('song 42')
  expect((await request(lyric, { nocache: 'false' })).lrc.lyric).toBe('song 42')
  expect(sdk.lyric).toHaveBeenCalledTimes(1)
})

test('playlist cache varies by s, reuses normalized defaults and honors bypass', async () => {
  const get = async (query) => (await request(playlist, query)).playlist.s
  expect(await get({ s: '1' })).toBe(1)
  expect(await get({ s: '10', nocache: 'false' })).toBe(10)
  expect(await get({})).toBe(8)
  expect(await get({ s: '8', nocache: 'false' })).toBe(8)
  expect(sdk.playlist_detail).toHaveBeenCalledTimes(3)
  expect(await get({ s: '8', nocache: 'true' })).toBe(8)
  expect(sdk.playlist_detail).toHaveBeenCalledTimes(4)
})
