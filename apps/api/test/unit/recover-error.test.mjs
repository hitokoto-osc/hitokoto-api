// src/middlewares/recoverError.ts: the error body and status, and which
// errors reach the error log (doc#79 Phase 6 p6/04).
import { createRequire } from 'node:module'
import Koa from 'koa'
import request from 'supertest'
import { afterAll, beforeAll, describe, expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const nconf = require('nconf')
nconf.overrides({ dev: false, telemetry: { error: false } })
const { default: logging, setLogger } = require('../../src/logger.ts')
const {
  default: recoverError,
} = require('../../src/middlewares/recoverError.ts')
const {
  ResponseValidationException,
} = require('../../src/controllers/netease/_sdk_exception.ts')

const logged = []
let original
beforeAll(() => {
  original = logging.logger
  setLogger({ ...original, error: (line) => logged.push(String(line)) })
})
afterAll(() => setLogger(original))

function serve(fail) {
  const app = new Koa()
  app.silent = true
  app.use(recoverError())
  app.use((ctx) => fail(ctx))
  return app.callback()
}

async function errorLogFor(fail) {
  logged.length = 0
  const res = await request(serve(fail)).get('/')
  return { status: res.status, body: res.body, logged: [...logged] }
}

describe('recoverError', () => {
  test('an unexpected error: 500, no stack in the body, logged', async () => {
    const r = await errorLogFor(() => {
      throw new Error('boom')
    })
    expect(r.status).toBe(500)
    expect(r.body).not.toHaveProperty('stack')
    expect(r.logged).toHaveLength(1)
    expect(r.logged[0]).toContain('Error: boom')
  })

  test('every 5xx is logged, an upstream NetEase failure too', async () => {
    const r = await errorLogFor(() => {
      throw Object.assign(
        new ResponseValidationException(
          '无法恢复上游请求信息',
          {},
          'RecoverRequestFailed',
        ),
        { status: 502 },
      )
    })
    expect(r.status).toBe(502)
    expect(r.logged).toHaveLength(1)
  })

  test.each([500, 503])('a direct %i is logged once', async (status) => {
    const r = await errorLogFor((ctx) => {
      ctx.status = status
      ctx.body = { status }
    })
    expect(r.logged).toEqual([`GET / returned ${status}`])
  })

  test('client errors are not logged', async () => {
    const r = await errorLogFor((ctx) => ctx.throw(400, 'bad'))
    expect(r.status).toBe(400)
    expect(r.logged).toEqual([])
  })

  test('no body: 404, not logged', async () => {
    const r = await errorLogFor(() => {})
    expect(r.status).toBe(404)
    expect(r.logged).toEqual([])
  })
})
