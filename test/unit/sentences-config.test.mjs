// `sentences.*` configuration (src/sentences/config.js).
import { createRequire } from 'node:module'
import { join, resolve } from 'node:path'
import { describe, expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const { DEFAULTS, sentencesConfig } = require('../../src/sentences/config.js')

const config = (values = {}) =>
  sentencesConfig((key) => values[key.replace(/^sentences:/, '')], '/data')

describe('sentences config', () => {
  test('defaults', () => {
    expect(config()).toEqual({
      root: join('/data', 'sentences'),
      indexUrl: DEFAULTS.index_url,
      filesUrl: DEFAULTS.files_url,
      localDir: '',
      integrity: 'required',
      retain: 2,
      timeoutMs: 30000,
      maxFileBytes: 67108864,
      startupRetries: 3,
      reloadJitterMs: 1000,
    })
  })

  test('local_dir needs no URL', () => {
    const c = config({ local_dir: 'bundle', index_url: 'not a url' })
    expect(c).toMatchObject({
      localDir: resolve('bundle'),
      indexUrl: '',
      filesUrl: '',
    })
  })

  test('an empty files_url means next to the index', () => {
    expect(config({ files_url: '' }).filesUrl).toBe('')
  })

  test('values from environment variables arrive as strings', () => {
    expect(config({ retain: '3', timeout_ms: '5000' })).toMatchObject({
      retain: 3,
      timeoutMs: 5000,
    })
  })

  test.each([
    [{ integrity: 'strict' }, /sentences\.integrity/],
    [{ index_url: 'ftp://example.com/version.json' }, /sentences\.index_url/],
    [{ index_url: 'https://u:p@example.com/' }, /credentials/],
    [{ files_url: 'nope' }, /sentences\.files_url/],
    [{ retain: 0 }, /sentences\.retain/],
    [{ timeout_ms: 2 ** 31 }, /sentences\.timeout_ms/],
    [{ startup_retries: 1.5 }, /sentences\.startup_retries/],
    [{ reload_jitter_ms: -1 }, /sentences\.reload_jitter_ms/],
  ])('rejects %o', (values, message) => {
    expect(() => config(values)).toThrow(message)
  })
})
