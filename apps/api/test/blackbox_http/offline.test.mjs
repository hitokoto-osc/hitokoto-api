import {
  cpSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fixtureDir } from '@hitokoto/test-fixtures'
import request from 'supertest'
import { expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const { spawnCore, waitReady, stopCore } = require('../support/process.cjs')
const api = () => request('http://127.0.0.1:8000')

test('repeated and empty parameters follow Koa coercion', async () => {
  for (const query of [
    'c=k&encode=js&encode=text',
    'c=&c=k&min_length=20px&min_length=50&max_length=0x15',
    'c=k&min_length=&max_length=',
  ]) {
    const res = await api()
      .get('/?' + query)
      .expect(200)
    expect(res.body.id).toBe(4850)
  }
  const js = await api().get('/?c=k&encode=js&select=%22&select=x').expect(200)
  expect(js.text).toContain('querySelector("\\",x")')
  const jsonp = await api().get('/?c=k&encode=js&select=%E2%80%A8&callback=cb')
  expect(jsonp.text).toContain('\\u2028')
})

test('request IDs, CORS preflight and invalid bodies', async () => {
  for (const path of ['/', '/?c=zzz', '/nope']) {
    const res = await api().get(path).set('X-Request-Id', 'offline-1')
    expect(res.headers).toMatchObject({
      'x-request-id': 'offline-1',
      'access-control-allow-origin': '*',
      'access-control-expose-headers': 'X-Request-Id',
    })
  }
  const preflight = await api()
    .options('/')
    .set('Origin', 'https://example.org')
    .set('Access-Control-Request-Method', 'POST')
    .set('Access-Control-Request-Headers', 'X-Test')
    .expect(204)
  expect(preflight.text).toBe('')
  expect(preflight.headers).toMatchObject({
    'access-control-allow-methods': 'GET,HEAD,PUT,POST,DELETE,PATCH',
    'access-control-allow-headers': 'X-Test',
    'x-request-id': expect.stringMatching(
      /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i,
    ),
  })
  const invalid = await api().post('/').type('json').send('123').expect(400)
  expect(invalid.body).toEqual({
    status: 400,
    body: '123',
    name: 'SyntaxError',
    message: 'invalid JSON, only supports object and array',
  })
  expect(invalid.headers).not.toHaveProperty('access-control-allow-origin')
  expect(invalid.headers).toHaveProperty('x-request-id')
  await api().post('/').type('json').send('{').expect(400)
})

test('GBK substitutes one question mark per unrepresentable code point', async () => {
  const res = await api()
    .get('/?c=k&encode=js&select=%F0%9F%90%B1&charset=GBK')
    .buffer(true)
    .parse((r, done) => {
      const chunks = []
      r.on('data', (c) => chunks.push(c))
      r.on('end', () => done(null, Buffer.concat(chunks)))
    })
    .expect(200)
  expect(res.body.includes(Buffer.from('querySelector("?")'))).toBe(true)
})

// Keep the stored length short. The compression threshold uses response
// bytes, while the query index must always use the bundle's length field.
test.each([true, false])(
  'local bundle, -c and compress_body=%s',
  async (compress) => {
    const dir = mkdtempSync(join(tmpdir(), 'hitokoto-local-'))
    const source = join(dir, 'source')
    cpSync(fixtureDir('v1.0.0'), source, { recursive: true })
    const file = join(source, 'sentences/k.json')
    const [row] = JSON.parse(readFileSync(file, 'utf8'))
    const rows = [2047, 2048].map((size, i) => ({
      ...row,
      id: row.id + i,
      length: 20 + i,
      hitokoto: 'a'.repeat(size),
    }))
    writeFileSync(file, JSON.stringify(rows))
    const port = 8022
    const config = join(dir, 'custom.yml')
    writeFileSync(
      config,
      JSON.stringify({
        server: { port: 8023, compress_body: compress, hosts: ['127.0.0.1'] },
      }),
    )
    const core = spawnCore(
      { 'server.port': port, 'sentences.local_dir': source },
      ['-c', config],
    )
    try {
      const url = 'http://127.0.0.1:' + port
      await waitReady(core, url + '/')
      for (const [i, row] of rows.entries()) {
        const query = i ? 'min_length=21' : 'max_length=20'
        const res = await request(url)
          .get('/?c=k&encode=text&' + query)
          .set('Accept-Encoding', 'gzip')
          .expect(200)
        expect(res.text).toBe(row.hitokoto)
        expect(res.headers['content-encoding']).toBe(
          compress && i ? 'gzip' : undefined,
        )
      }
      const json = await request(url)
        .get('/?c=k')
        .set('Accept-Encoding', 'gzip')
        .expect(200)
      expect(json.headers).not.toHaveProperty('content-encoding')
    } finally {
      await stopCore(core)
      rmSync(dir, { recursive: true, force: true, maxRetries: 3 })
    }
  },
  120000,
)
