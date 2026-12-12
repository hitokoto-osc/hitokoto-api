// Route behaviour that must not change (doc#79 §3). Uses the fixture bundle
// v1.0.0 the core syncs from: category k has exactly one sentence, d has
// exactly one sentence of length 30.
import { readFileSync } from 'node:fs'
import { describe, expect, test } from 'vitest'
import { join } from 'node:path'
import { fixtureDir } from '@hitokoto/test-fixtures'
import request from 'supertest'

const fixture = (file) =>
  JSON.parse(readFileSync(join(fixtureDir('v1.0.0'), file), 'utf8'))
const [K] = fixture('sentences/k.json')
const D30 = fixture('sentences/d.json').find((s) => s.length === 30)
const api = () => request('http://127.0.0.1:8000')

function expectError(res, status, message) {
  expect(res.status).toBe(status)
  expect(res.headers['content-type']).toMatch(/application\/json/)
  expect(res.body).toEqual({
    status,
    message,
    data: [],
    ts: expect.any(Number),
  })
}

describe('hitokoto: encodings of one known sentence (?c=k)', () => {
  test('json is the sentence as stored in the bundle', async () => {
    const res = await api().get('/?c=k').expect(200)
    expect(res.headers['content-type']).toMatch(/application\/json/)
    expect(res.body).toEqual(K)
  })

  test('text is the sentence text', async () => {
    const res = await api().get('/?c=k&encode=text').expect(200)
    expect(res.headers['content-type']).toMatch(/text\/plain/)
    expect(res.text).toBe(K.hitokoto)
  })

  test('js writes the text into the selected element', async () => {
    const res = await api()
      .get('/?c=k&encode=js&select=%23hitokoto')
      .expect(200)
    expect(res.headers['content-type']).toMatch(/application\/javascript/)
    expect(res.text).toBe(
      `(function hitokoto(){var hitokoto=${JSON.stringify(
        K.hitokoto,
      )};var dom=document.querySelector('#hitokoto');Array.isArray(dom)?dom[0].innerText=hitokoto:dom.innerText=hitokoto;})()`,
    )
  })

  test('JSONP callback wraps the json body as a string', async () => {
    const res = await api().get('/?c=k&callback=cb').expect(200)
    expect(res.headers['content-type']).toMatch(/text\/javascript/)
    // the stored JSON text is passed as a string, not as an object
    expect(res.text).toBe(`;cb(${JSON.stringify(JSON.stringify(K))});`)
  })

  test('JSONP callback wraps the text body', async () => {
    const res = await api().get('/?c=k&callback=cb&encode=text').expect(200)
    expect(res.text).toBe(`;cb(${JSON.stringify(K.hitokoto)});`)
  })

  test('an unknown encode falls back to json', async () => {
    const res = await api().get('/?c=k&encode=xml').expect(200)
    expect(res.body).toEqual(K)
  })

  test('charset=gbk sends the same sentence in GBK', async () => {
    const res = await api()
      .get('/?c=k&charset=gbk')
      .buffer(true)
      .parse((r, cb) => {
        const chunks = []
        r.on('data', (c) => chunks.push(c))
        r.on('end', () => cb(null, Buffer.concat(chunks)))
      })
      .expect(200)
    expect(res.headers['content-type']).toMatch(/gbk/)
    expect(JSON.parse(new TextDecoder('gbk').decode(res.body))).toEqual(K)
  })

  test('POST and HEAD are answered like GET', async () => {
    expect((await api().post('/?c=k').expect(200)).body).toEqual(K)
    await api().head('/?c=k').expect(200)
  })
})

describe('hitokoto: parameters', () => {
  test('several c: unknown categories are skipped', async () => {
    const res = await api().get('/?c=zzz&c=k').expect(200)
    expect(res.body).toEqual(K)
  })

  // Koa 3 parses the query with URLSearchParams instead of querystring
  test('malformed percent-encoding is a value like any other', async () => {
    const res = await api().get('/?c=%zz&c=%E4%B8&c=%&c=k').expect(200)
    expect(res.body).toEqual(K)
  })

  test('encoded parameters are decoded', async () => {
    const res = await api().get('/?%63=%6B&encode=text').expect(200)
    expect(res.text).toBe(K.hitokoto)
  })

  test('min_length = max_length = 30 picks the only 30 of d', async () => {
    const res = await api().get('/?c=d&min_length=30&max_length=30')
    // max_length must be greater than min_length, else it falls back to 30
    expect(res.status).toBe(200)
    expect(res.body).toEqual(D30)
  })

  test('max_length above 1000 falls back to 30', async () => {
    for (let i = 0; i < 10; i++) {
      const res = await api().get('/?max_length=2000').expect(200)
      expect(res.body.length).toBeLessThanOrEqual(30)
    }
  })

  test('a negative min_length counts as 0', async () => {
    const res = await api().get('/?c=k&min_length=-5').expect(200)
    expect(res.body).toEqual(K)
  })
})

describe('hitokoto: errors', () => {
  test('max_length below min_length', async () => {
    expectError(
      await api().get('/?min_length=50&max_length=10'),
      400,
      '`max_length` 不能小于 `min_length`！',
    )
  })

  test('no category matches', async () => {
    expectError(
      await api().get('/?c=zzz'),
      400,
      '很抱歉，没有分类有句子符合长度区间。',
    )
  })
})

describe('security headers (helmet)', () => {
  test('every response carries them', async () => {
    for (const path of ['/?c=k', '/status', '/nope']) {
      const { headers } = await api().get(path)
      expect(headers).toMatchObject({
        'content-security-policy':
          "default-src 'self';base-uri 'self';font-src 'self' https: data:;form-action 'self';frame-ancestors 'self';img-src 'self' data:;object-src 'none';script-src 'self';script-src-attr 'none';style-src 'self' https: 'unsafe-inline';upgrade-insecure-requests",
        'cross-origin-opener-policy': 'same-origin',
        'cross-origin-resource-policy': 'cross-origin',
        'origin-agent-cluster': '?1',
        'referrer-policy': 'no-referrer',
        'strict-transport-security': 'max-age=31536000; includeSubDomains',
        'x-content-type-options': 'nosniff',
        'x-dns-prefetch-control': 'off',
        'x-download-options': 'noopen',
        'x-frame-options': 'SAMEORIGIN',
        'x-permitted-cross-domain-policies': 'none',
        'x-xss-protection': '0',
      })
      expect(headers).not.toHaveProperty('cross-origin-embedder-policy')
      expect(headers).not.toHaveProperty('x-powered-by')
    }
  })
})

describe('other routes', () => {
  test('unknown path: 404', async () => {
    const res = await api().get('/nope').expect(404)
    expect(res.body).toEqual({
      message: 'Not Found',
      name: 'NotFoundError',
      status: 404,
    })
  })

  test('/status', async () => {
    const version = fixture('version.json')
    const res = await api().get('/status').expect(200)
    const body = res.body
    expect(body).toMatchObject({
      name: 'hitokoto',
      version: expect.any(String),
      message: expect.any(String),
      website: 'https://hitokoto.cn',
      server_id: 'sh-01-X23Hwoc',
      feedback: expect.any(Object),
      copyright: expect.any(String),
      now: expect.any(String),
      ts: expect.any(Number),
    })
    expect(body.server_status.memory).toEqual({
      total: expect.any(Number),
      free: expect.any(Number),
      usage: expect.any(Number),
    })
    expect(body.server_status.load).toHaveLength(3)
    expect(body.server_status.hitokoto).toEqual({
      category: version.sentences.map((r) => r.key),
      total: 46,
      last_updated: version.updated_at,
    })
    expect(body.requests.all.total).toBeNumber()
    for (const key of ['past_minute', 'past_hour', 'past_day']) {
      // null until the request counter has a value for that past point
      expect(body.requests.all).toHaveProperty(key)
    }
    expect(body.requests.hosts).toBeObject()
  })
})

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
