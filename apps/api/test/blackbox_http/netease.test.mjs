// These v2 extension routes require no network access. Keep them in the
// default suite, separate from the offline sentence server contracts.
import { describe, expect, test } from 'vitest'
import request from 'supertest'

const api = () => request('http://127.0.0.1:8000')

describe('NetEase: routes that do not call the upstream', () => {
  test('/nm/url/mv/:mvid moves permanently to /nm/mv/:mvid', async () => {
    const res = await api().get('/nm/url/mv/5436712').redirects(0)
    expect(res.status).toBe(301)
    expect(res.headers.location).toBe('/nm/mv/5436712')
  })

  test('invalid parameters: 400 with the validation details', async () => {
    const res = await api().get('/nm/lyric/abc')
    expect(res.status).toBe(400)
    expect(res.headers['content-type']).toMatch(/application\/json/)
    expect(res.body).toEqual({
      status: 400,
      message: '请求参数错误',
      data: {
        raw_data: { id: 'abc' },
        details: [
          expect.objectContaining({ path: ['id'], type: 'number.base' }),
        ],
      },
      ts: expect.any(Number),
    })
  })
})
