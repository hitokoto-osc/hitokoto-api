import { test, expect, vi } from 'vitest'
import search from '../../src/controllers/netease/search.ts'
import summary from '../../src/controllers/netease/summary.ts'
import { searchWithCache } from '../../src/controllers/netease/_sdk_uncategorized_wrapper.ts'
import { getSummery } from '../../src/controllers/netease/_summary_utils.ts'

vi.mock('../../src/controllers/netease/_sdk_uncategorized_wrapper.ts', () => ({
  searchWithCache: vi.fn(async () => ({ code: 200 })),
}))
vi.mock('../../src/controllers/netease/_summary_utils.ts', () => ({
  getSummery: vi.fn(async () => ({})),
}))

const context = (query) => ({
  params: {},
  query,
  request: {},
  get: () => 'localhost',
})

test('search normalizes case, numbers and false and keeps schema defaults', async () => {
  const ctx = context({
    keyword: 'test',
    type: 'album',
    limit: '5',
    nocache: 'false',
  })
  await search(ctx)
  expect(searchWithCache).toHaveBeenLastCalledWith(
    'test',
    5,
    0,
    10,
    'localhost',
    false,
  )
  expect(ctx.body).toEqual({ code: 200 })
  await search(context({ keyword: 'test' }))
  expect(searchWithCache).toHaveBeenLastCalledWith(
    'test',
    30,
    0,
    1,
    'localhost',
    false,
  )
})
test('invalid parameters retain the 400 response', async () => {
  const ctx = context({ keyword: 'song', limit: '0' })
  await search(ctx)
  expect(ctx.status).toBe(400)
  expect(ctx.body.data.raw_data).toEqual(ctx.query)
})
test('summary uses numeric ids, default bitrate and boolean flags', async () => {
  const ctx = context({ quick: 'false', lyric: 'false', common: 'true' })
  ctx.params.id = '1,2'
  await summary(ctx)
  expect(getSummery).toHaveBeenCalledWith(
    expect.objectContaining({
      ids: [1, 2],
      br: 320000,
      quick: false,
      lyric: false,
      common: true,
      nocache: false,
    }),
    true,
    'localhost',
  )
  expect(ctx.body).toEqual({ code: 200, message: 'ok' })
})
