import { describe, expect, test } from 'vitest'
import request from 'supertest'

const api = () => request('http://127.0.0.1:8000')

function baseCheckHitokoto(response, minLength, maxLength) {
  expect(response.body.id).toBeNumber()
  expect(response.body.uuid).toBeString()
  expect(response.body.hitokoto).toBeString()
  expect(response.body.type).toBeString()
  expect(response.body.from).toBeString()
  if (typeof response.body.from_who === 'object') {
    expect(response.body.from_who).toBeNull()
  } else {
    expect(typeof response.body.from_who).toBeString()
  }
  expect(response.body.creator).toBeString()
  expect(response.body.creator_uid).toBeNumber()
  expect(response.body.reviewer).toBeNumber()
  expect(response.body.commit_from).toBeString()
  expect(response.body.created_at).toBeString()
  expect(response.body.length).toBeNumber()

  // logic assert
  expect(response.body.id).toBeGreaterThan(0)
  expect(response.body.uuid).toHaveLength(36)
  expect(response.body.hitokoto.length).toBeGreaterThanOrEqual(minLength)
  expect(response.body.hitokoto.length).toBeLessThanOrEqual(maxLength)
}

// The body is GBK: decode it before JSON.parse (supertest assumes UTF-8, and
// a GBK trail byte 0x5C can turn into an escaping backslash).
function parseGBKJSON(res, callback) {
  const chunks = []
  res.on('data', (chunk) => chunks.push(chunk))
  res.on('end', () => {
    try {
      callback(
        null,
        JSON.parse(new TextDecoder('gbk').decode(Buffer.concat(chunks))),
      )
    } catch (err) {
      callback(err)
    }
  })
}

describe('GET /', () => {
  test('check response', async () => {
    const response = await api()
      .get('/')
      .set('Accept', 'application/json')
      .expect('Content-Type', /json/)
      .expect(200)
    baseCheckHitokoto(response, 0, 30)
  })
})

describe('GET /?charset=gbk', () => {
  test('check response', async () => {
    const response = await api()
      .get('/?charset=gbk')
      .set('Accept', 'application/json')
      .buffer(true)
      .parse(parseGBKJSON)
      .expect('Content-Type', /json/)
      .expect('Content-Type', /gbk/)
      .expect(200)
    baseCheckHitokoto(response, 0, 1000) // TODO: fix gbk length test
  })
})

describe('GET /?c=a', () => {
  test('check response', async () => {
    const response = await api()
      .get('/?c=a')
      .set('Accept', 'application/json')
      .expect('Content-Type', /json/)
      .expect(200)
    baseCheckHitokoto(response, 0, 30)
  })
})

describe('GET /?encode=js', () => {
  test('serializes the entire selector as one string', async () => {
    const select = '[title="it\'s \\\\fine"]\n'
    const res = await api().get('/').query({ encode: 'js', select }).expect(200)
    expect(res.text).toContain(
      `document.querySelector(${JSON.stringify(select)});`,
    )
  })

  test('check response', async () => {
    const response = await api()
      .get('/?encode=js')
      .set('Accept', 'application/javascript')
      .expect('Content-Type', /javascript/)
      .expect(200)
    expect(response.text).toBeString()
    expect(response.text).toMatch(
      // `s`: the fixture text may contain U+2028, which `.` does not match
      // eslint-disable-next-line no-useless-escape
      /\(function hitokoto\(\){var hitokoto="(.*)"\;var dom=document\.querySelector\("\.hitokoto"\);Array\.isArray\(dom\)\?dom\[0\]\.innerText=hitokoto:dom.innerText=hitokoto;}\)\(\)/s,
    )
  })
})

describe('GET /?encode=js&select=%23hitokoto', () => {
  test('check response', async () => {
    const response = await api()
      .get('/?encode=js&select=%23hitokoto')
      .set('Accept', 'application/javascript')
      .expect('Content-Type', /javascript/)
      .expect(200)
    expect(response.text).toBeString()
    expect(response.text).toMatch(
      // `s`: the fixture text may contain U+2028, which `.` does not match
      // eslint-disable-next-line no-useless-escape
      /\(function hitokoto\(\){var hitokoto="(.*)"\;var dom=document\.querySelector\("#hitokoto"\);Array\.isArray\(dom\)\?dom\[0\]\.innerText=hitokoto:dom.innerText=hitokoto;}\)\(\)/s,
    )
  })
})

describe('GET /?encode=text', () => {
  test('check response', async () => {
    const response = await api()
      .get('/?encode=text')
      .set('Accept', 'text/plain')
      .expect('Content-Type', /text\/plain/)
      .expect(200)
    expect(response.text).toBeString()
    expect(response.text.length).toBeGreaterThanOrEqual(0)
    expect(response.text.length).toBeLessThanOrEqual(30)
  })
})

describe('GET /?callback=hitokoto', () => {
  test('check response', async () => {
    const response = await api()
      .get('/?callback=hitokoto')
      .set('Accept', 'text/javascript')
      .expect('Content-Type', /text\/javascript/)
      .expect(200)
    expect(response.text).toBeString()
    expect(response.text).toMatch(/;hitokoto\((.*)\);/)
  })
})

describe('GET /?min_length=50&max_length=100', () => {
  test('check response', async () => {
    const response = await api()
      .get('/?min_length=50&max_length=100')
      .set('Accept', 'application/json')
      .expect('Content-Type', /json/)
      .expect(200)
    baseCheckHitokoto(response, 50, 100)
  })
})
