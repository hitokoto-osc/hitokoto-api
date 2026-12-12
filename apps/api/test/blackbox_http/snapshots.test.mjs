// Response snapshots for the main routes. The same snapshot file is checked
// on every runtime and binary in CI (Node 24, Node 26, Bun, 5 binaries), so
// any difference between them fails. Values that change per request (ts,
// memory, ...) are replaced by their type; ?c=k always returns the same
// sentence (fixture category k has one).
import { describe, expect, test } from 'vitest'
import request from 'supertest'

const api = () => request('http://127.0.0.1:8000')

// Keep keys and value types, drop the values.
function shape(value) {
  if (Array.isArray(value)) return value.map(shape)
  if (value && typeof value === 'object') {
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map((k) => [k, shape(value[k])]),
    )
  }
  return value === null ? null : `<${typeof value}>`
}

const withoutTs = (body) => ({ ...body, ts: '<number>' })

function snapshotOf(res, body) {
  return {
    status: res.status,
    type: res.headers['content-type'],
    body,
  }
}

describe('response snapshots', () => {
  test.each([
    '/?c=k',
    '/?c=k&encode=text',
    '/?c=k&encode=js',
    '/?c=k&encode=js&select=%23hitokoto',
    '/?c=k&callback=cb',
    '/?c=k&callback=cb&encode=text',
  ])('GET %s', async (path) => {
    const res = await api().get(path)
    // raw text, so key order and escaping are part of the snapshot
    expect(snapshotOf(res, res.text)).toMatchSnapshot()
  })

  test('GET /?c=k&charset=gbk', async () => {
    const res = await api()
      .get('/?c=k&charset=gbk')
      .buffer(true)
      .parse((r, cb) => {
        const chunks = []
        r.on('data', (c) => chunks.push(c))
        r.on('end', () => cb(null, Buffer.concat(chunks)))
      })
    expect(
      snapshotOf(res, new TextDecoder('gbk').decode(res.body)),
    ).toMatchSnapshot()
  })

  test.each(['/?min_length=50&max_length=10', '/?c=zzz', '/ping'])(
    'GET %s',
    async (path) => {
      const res = await api().get(path)
      expect(snapshotOf(res, withoutTs(res.body))).toMatchSnapshot()
    },
  )

  test('GET /nope', async () => {
    const res = await api().get('/nope')
    expect(snapshotOf(res, res.body)).toMatchSnapshot()
  })

  test('GET /status (shape)', async () => {
    const res = await api().get('/status')
    const body = shape(res.body)
    // these depend on the request counter's history, not on the runtime
    delete body.requests
    body.server_status.hitokoto = res.body.server_status.hitokoto
    expect(snapshotOf(res, body)).toMatchSnapshot()
  })
})
