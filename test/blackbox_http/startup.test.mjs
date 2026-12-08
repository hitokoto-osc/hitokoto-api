import { createRequire } from 'node:module'
import { afterEach, describe, expect, it } from 'vitest'

const require = createRequire(import.meta.url)
const { spawnCore, waitReady, stopCore } = require('../support/process.cjs')
const { bundleURL } = require('../support/fixture-server.cjs')

// #628: the startup sync must not take the service down when the bundle
// source is unreachable but Redis already holds sentences.
// These run a second core next to the global one (port 8000), which has
// already filled its AB databases (11/12, see test/support/process.cjs).
// the fixture server closes every connection without answering
const UNREACHABLE = bundleURL('v1.0.0', 'drop')
const PORT = 8001

describe('startup sync fallback (#628)', () => {
  let core
  afterEach(async () => {
    await stopCore(core)
    core = null
  })

  it('starts with the sentences already in Redis when the source is unreachable', async () => {
    core = spawnCore({
      'server.port': PORT,
      remote_sentences_url: UNREACHABLE,
    })
    await waitReady(core, `http://127.0.0.1:${PORT}/`, 120000)
  }, 150000)

  it('exits with code 1 when the source is unreachable and Redis is empty', async () => {
    core = spawnCore({
      'server.port': PORT + 1,
      remote_sentences_url: UNREACHABLE,
      // databases the global core never writes to
      'redis.database': 13,
      'sentences_ab_switcher.a': 14,
      'sentences_ab_switcher.b': 15,
    })
    const { code } = await core.exited
    expect(code).toBe(1)
  }, 150000)
})
