// server.accept (src/http/accept.js), doc#79 Q27.
import { createRequire } from 'node:module'
import { describe, expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const {
  acceptMode,
  applySchedulingPolicy,
  listenOptions,
  AcceptConfigError,
} = require('../../src/http/accept.js')

const linuxNode = { platform: 'linux', bun: false }

describe('server.accept', () => {
  test('defaults to primary', () => {
    expect(acceptMode(undefined, linuxNode)).toBe('primary')
    expect(acceptMode('', linuxNode)).toBe('primary')
  })

  test('accepts the three modes on Linux Node', () => {
    for (const mode of ['primary', 'shared', 'reuseport']) {
      expect(acceptMode(mode, linuxNode)).toBe(mode)
    }
  })

  test('rejects unknown values', () => {
    expect(() => acceptMode('rr', linuxNode)).toThrow(AcceptConfigError)
    expect(() => acceptMode('rr', linuxNode)).toThrow(
      /one of primary, shared, reuseport/,
    )
  })

  test('reuseport needs Node on Linux', () => {
    for (const env of [
      { platform: 'win32', bun: false },
      { platform: 'darwin', bun: false },
      { platform: 'linux', bun: true },
    ]) {
      expect(() => acceptMode('reuseport', env)).toThrow(/needs Node on Linux/)
    }
    expect(acceptMode('shared', { platform: 'win32', bun: true })).toBe(
      'shared',
    )
  })

  test('scheduling policy', () => {
    const cluster = () => ({ SCHED_NONE: 1, SCHED_RR: 2, schedulingPolicy: 2 })
    const primary = cluster()
    applySchedulingPolicy('primary', primary)
    expect(primary.schedulingPolicy).toBe(2) // untouched
    for (const mode of ['shared', 'reuseport']) {
      const c = cluster()
      applySchedulingPolicy(mode, c)
      expect(c.schedulingPolicy).toBe(1)
    }
  })

  test('listen options', () => {
    expect(listenOptions('primary', 8000)).toEqual({ port: 8000 })
    expect(listenOptions('shared', 8000)).toEqual({ port: 8000 })
    expect(listenOptions('reuseport', 8000)).toEqual({
      port: 8000,
      exclusive: true,
      reusePort: true,
    })
  })
})
