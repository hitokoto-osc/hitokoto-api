// Smoke tests for the NetEase Cloud Music extension. They call the real
// upstream API, so they only check that each route reaches it and returns
// the expected shape (this is what breaks when the SDK is bundled wrongly).
// /nm/summary is left out: it returns 500 on GitHub runners (it works from
// mainland China), most likely because it also fetches the region-limited song URL.
import { describe, expect, test } from 'vitest'
import request from 'supertest'

const SONG_ID = '28012031'
const api = () => request('http://127.0.0.1:8000')
const RETRY = { retry: 2 } // upstream hiccups should not fail the build

describe('GET /nm/detail/:id', RETRY, () => {
  test('returns the song', async () => {
    const res = await api().get(`/nm/detail/${SONG_ID}`).expect(200)
    expect(res.body.songs).toBeArray()
    expect(res.body.songs[0].id).toBe(Number(SONG_ID))
  })
})

describe('GET /nm/lyric/:id', RETRY, () => {
  test('returns the lyric', async () => {
    const res = await api().get(`/nm/lyric/${SONG_ID}`).expect(200)
    expect(res.body.lrc).toBeObject()
  })
})

describe('GET /nm/search/:keyword', RETRY, () => {
  test('returns search results', async () => {
    const res = await api().get('/nm/search/stand%20still?limit=1').expect(200)
    expect(res.body.result).toBeObject()
  })
})

describe('GET /nm/album/:id', RETRY, () => {
  test('returns the album, not its artist', async () => {
    const detail = await api().get(`/nm/detail/${SONG_ID}`).expect(200)
    const albumId = detail.body.songs[0].al.id
    const res = await api().get(`/nm/album/${albumId}`).expect(200)
    expect(res.body.album.id).toBe(albumId)
  })
})

describe('GET /nm/mv/:mvid', RETRY, () => {
  // it used to call itself instead of the SDK and never answered
  test('returns the MV', async () => {
    const found = await api()
      .get('/nm/search/stand%20still?type=MV&limit=1')
      .expect(200)
    const mvid = found.body.result.mvs[0].id
    const res = await api().get(`/nm/mv/${mvid}`).timeout(15000).expect(200)
    expect(res.body.data.id).toBe(mvid)
  })
})
