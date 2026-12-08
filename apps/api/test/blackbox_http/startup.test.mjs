// Startup with and without local snapshots (doc#79 Q26, #628). Each test
// runs its own core next to the global one, with its own data directory.
import { mkdtempSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, describe, expect, it } from 'vitest'
import request from 'supertest'

const require = createRequire(import.meta.url)
const { spawnCore, waitReady, stopCore } = require('../support/process.cjs')
const { bundleURL } = require('../support/fixture-server.cjs')
const snapshot = require('../../src/sentences/snapshot.js')

const FIXTURES = fileURLToPath(new URL('../fixtures/bundle/', import.meta.url))
const quiet = { warn() {}, error() {}, info() {}, verbose() {} }
// the fixture server closes every connection without answering
const UNREACHABLE = {
  'sentences.index_url': `${bundleURL('v1.0.0', 'drop')}version.json`,
  'sentences.files_url': bundleURL('v1.0.0', 'drop'),
  'sentences.startup_retries': 2,
}

/** A data directory holding snapshots of the given fixture bundles. */
async function dataDirWith(...bundles) {
  const dataDir = mkdtempSync(join(tmpdir(), 'hitokoto-data-'))
  const root = join(dataDir, 'sentences')
  const pointers = []
  for (const bundle of bundles) {
    const localDir = join(FIXTURES, bundle)
    pointers.push(
      (
        await snapshot.sync({
          root,
          localDir,
          integrity: 'auto',
          logger: quiet,
        })
      ).pointer,
    )
  }
  return { dataDir, root, pointers }
}

const lastUpdated = async (port) =>
  (await request(`http://127.0.0.1:${port}`).get('/status').expect(200)).body
    .server_status.hitokoto.last_updated

describe('startup (Q26, #628)', () => {
  let core
  afterEach(async () => {
    await stopCore(core)
    core = null
  })

  it('serves the local snapshot when the source is unreachable', async () => {
    const { dataDir, pointers } = await dataDirWith('v1.0.1')
    core = spawnCore({
      'server.port': 8001,
      HITOKOTO_DATA_DIR: dataDir,
      ...UNREACHABLE,
    })
    await waitReady(core, 'http://127.0.0.1:8001/', 120000)
    expect(await lastUpdated(8001)).toBe(pointers[0].updated_at)
  }, 150000)

  it('falls back to the previous snapshot when the current one is broken', async () => {
    const { dataDir, root, pointers } = await dataDirWith('v1.0.0', 'v1.0.1')
    const [previous, current] = pointers
    writeFileSync(join(root, current.dir, 'sentences/a.json'), '[{"id":')
    core = spawnCore({
      'server.port': 8002,
      HITOKOTO_DATA_DIR: dataDir,
      ...UNREACHABLE,
    })
    await waitReady(core, 'http://127.0.0.1:8002/', 120000)
    expect(await lastUpdated(8002)).toBe(previous.updated_at)
    expect(snapshot.readPointer(root).dir).toBe(previous.dir)
  }, 150000)

  it('exits with code 1 without a snapshot when the source is unreachable', async () => {
    core = spawnCore({ 'server.port': 8003, ...UNREACHABLE })
    const { code } = await core.exited
    expect(code).toBe(1)
  }, 150000)
})
