// The core under test syncs from the fixture server (test/support), not
// from jsDelivr: check that it serves exactly the fixture bundle.
import { readFileSync } from 'node:fs'
import { describe, expect, test } from 'vitest'
import { join } from 'node:path'
import { fixtureDir } from '@hitokoto/test-fixtures'
import request from 'supertest'

const fixture = (file) =>
  JSON.parse(readFileSync(join(fixtureDir('v1.0.0'), file), 'utf8'))
const api = () => request('http://127.0.0.1:8000')

describe('sentences come from the fixture bundle', () => {
  test('?c=k returns the only sentence of category k', async () => {
    const [only] = fixture('sentences/k.json')
    const res = await api().get('/?c=k').expect(200)
    expect(res.body).toEqual(only)
  })

  test('/status reports the fixture version and sentence count', async () => {
    const version = fixture('version.json')
    const total = version.sentences.reduce(
      (n, r) => n + fixture(r.path).length,
      0,
    )
    const res = await api().get('/status').expect(200)
    expect(res.body.server_status.hitokoto.total).toBe(total)
  })
})
