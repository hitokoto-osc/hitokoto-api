// Hot update (doc#79 Phase 3): the source publishes a newer bundle, the
// cron child commits it and every worker switches, without failing a
// request meanwhile. A bundle the program cannot read is skipped and
// later updates still arrive.
import { cpSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import {
  FIXTURES_DIR as FIXTURES,
  latestURL,
  setLatest,
} from '@hitokoto/test-fixtures'
import request from 'supertest'

const require = createRequire(import.meta.url)
const { spawnCore, waitReady, stopCore } = require('../support/process.cjs')

const PORT = 8004
const CHANNEL = 'hot-update'
const api = () => request(`http://127.0.0.1:${PORT}`)
const updatedAt = (dir) =>
  JSON.parse(readFileSync(join(dir, 'version.json'))).updated_at
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

// Wait until `times` /status answers in a row (spread over the workers)
// report `expected` as last_updated.
async function allWorkersReport(
  expected,
  { times = 20, timeout = 60000 } = {},
) {
  const deadline = Date.now() + timeout
  let streak = 0
  while (Date.now() < deadline) {
    const res = await api().get('/status')
    streak =
      res.body.server_status?.hitokoto.last_updated === expected
        ? streak + 1
        : 0
    if (streak >= times) return
    await sleep(50)
  }
  throw new Error(`workers did not all report ${expected}`)
}

describe('hot update', () => {
  let core
  beforeAll(async () => {
    await setLatest(CHANNEL, 'v1.0.0')
    const dir = mkdtempSync(join(tmpdir(), 'hitokoto-custom-'))
    const custom = join(dir, 'other.yml')
    writeFileSync(
      join(dir, 'config.yml'),
      JSON.stringify({
        sentences: {
          local_dir: join(FIXTURES, 'v1.0.0'),
          integrity: 'required',
        },
      }),
    )
    writeFileSync(
      custom,
      JSON.stringify({
        sentences: {
          index_url: `${latestURL(CHANNEL)}version.json`,
          files_url: latestURL(CHANNEL),
          sync_cron: '* * * * * *',
          integrity: 'auto',
        },
      }),
    )
    core = spawnCore(
      {
        HITOKOTO_DATA_DIR: dir,
        'server.port': PORT,
        workers: 2,
        'sentences.index_url': undefined,
        'sentences.files_url': undefined,
        'sentences.integrity': undefined,
        'sentences.reload_jitter_ms': 300,
      },
      ['-c', custom],
    )
    await waitReady(core, `http://127.0.0.1:${PORT}/`, 120000)
  }, 150000)
  afterAll(() => stopCore(core))

  it('every worker switches to the new bundle; no request fails meanwhile', async () => {
    await allWorkersReport(updatedAt(join(FIXTURES, 'v1.0.0')))
    const statuses = []
    const state = { running: true }
    const load = Promise.all(
      Array.from({ length: 4 }, async () => {
        while (state.running) statuses.push((await api().get('/')).status)
      }),
    )
    await setLatest(CHANNEL, 'v1.0.1')
    try {
      await allWorkersReport(updatedAt(join(FIXTURES, 'v1.0.1')))
    } finally {
      state.running = false
      await load
    }
    expect(statuses.length).toBeGreaterThan(0)
    expect(statuses.filter((s) => s !== 200)).toEqual([])
    // category l is empty in v1.0.1
    await api().get('/?c=l').expect(400)
  }, 90000)

  it('an unsupported bundle is skipped; the next good one still arrives', async () => {
    await setLatest(CHANNEL, 'bad/unsupported-protocol')
    await sleep(3000) // a few sync runs
    await allWorkersReport(updatedAt(join(FIXTURES, 'v1.0.1')), { times: 5 })
    // a newer bundle (1.0.1402) after the bad one
    const next = mkdtempSync(join(tmpdir(), 'hitokoto-next-'))
    cpSync(join(FIXTURES, 'v1.0.1'), next, { recursive: true })
    const version = JSON.parse(readFileSync(join(next, 'version.json')))
    version.bundle_version = '1.0.1402'
    version.updated_at += 1000
    writeFileSync(join(next, 'version.json'), JSON.stringify(version))
    await setLatest(CHANNEL, next)
    await allWorkersReport(version.updated_at)
  }, 90000)
})
