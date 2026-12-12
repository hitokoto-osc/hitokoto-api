// Which route answers which request (doc#79 Phase 6 p6/02): the routes of
// adapter/routes.ts with stub controllers that echo their name and params,
// behind routes() and allowedMethods() as in src/http/worker.ts. Recorded
// on koa-router 12; @koa/router gives every answer unchanged.
import { createRequire } from 'node:module'
import Koa from 'koa'
import request from 'supertest'
import { describe, expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const nconf = require('nconf')
nconf.overrides({ dev: false, extensions: { netease: true } })
const { default: routes } = require('../../adapter/routes.ts')
const { default: Router } = require('@koa/router')

// controller.<group>.<name> → a handler answering { route, params }
const stub = (group) =>
  new Proxy(
    {},
    {
      get: (_, name) => (ctx) => {
        ctx.body = { route: `${group}.${String(name)}`, params: ctx.params }
      },
    },
  )
const controllers = new Proxy({}, { get: (_, group) => stub(String(group)) })

const app = new Koa()
const router = routes(new Router(), {}, controllers)
app.use(router.routes()).use(router.allowedMethods())
const server = app.callback()

async function answer(method, path) {
  const res = await request(server)[method](path)
  const route =
    res.headers['content-type']?.includes('json') && res.body?.route
      ? `${res.body.route} ${JSON.stringify(res.body.params)}`
      : ''
  const location = res.headers.location ? ` → ${res.headers.location}` : ''
  const allow = res.headers.allow ? ` allow: ${res.headers.allow}` : ''
  return `${res.status} ${route}${location}${allow}`.trim()
}

const GET = [
  '/',
  '/?c=a',
  '//',
  '/status',
  '/status/',
  '/STATUS',
  '/status/x',
  '/ping',
  '/ping/',
  '/crash',
  '/nm/search/hello',
  '/nm/search/hello%20world',
  '/nm/search/%E4%B8%80',
  '/nm/search/a%2Fb',
  '/nm/search/%zz',
  '/nm/search/a.b',
  '/nm/search/',
  '/nm/search',
  '/nm/playlist/1',
  '/nm/picture/1',
  '/nm/picture/1/',
  '/nm/picture/1/300',
  '/nm/picture/1/300/',
  '/nm/picture/1/300/x',
  '/nm/picture//300',
  '/nm/artist/1',
  '/nm/album/1',
  '/nm/lyric/1',
  '/nm/url/1',
  '/nm/url/1/',
  '/nm/url/mv/1',
  '/nm/detail/1',
  '/nm/detail/1,2,3',
  '/nm/summary/1',
  '/nm/redirect/music/1',
  '/nm/record/1',
  '/nm/comment/music/1',
  '/nm/mv/1',
  '/nm/mv/url/1',
  '/nm/dj/1',
  '/nm/dj/program/detail/1',
  '/nm/user/dj/1',
  '/nm/dj/detail/1',
  '/NM/MV/1',
  '/nm/unknown/1',
]

describe('route table', () => {
  test('GET', async () => {
    const table = {}
    for (const path of GET) table[path] = await answer('get', path)
    expect(table).toMatchSnapshot()
  })

  test('other methods', async () => {
    const table = {}
    for (const method of ['head', 'post', 'put', 'delete', 'options']) {
      for (const path of ['/', '/status', '/nm/picture/1/300', '/nope']) {
        table[`${method.toUpperCase()} ${path}`] = await answer(method, path)
      }
    }
    expect(table).toMatchSnapshot()
  })
})
