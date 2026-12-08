// server.accept (src/http/accept.ts), doc#79 Q27.
import { describe, expect, test } from 'vitest'
import {
  acceptMode,
  applySchedulingPolicy,
  listenHosts,
  listenOptions,
  AcceptConfigError,
} from '../../src/http/accept.ts'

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

  test('listen options with a host', () => {
    expect(listenOptions('primary', 8000, '::1')).toEqual({
      port: 8000,
      host: '::1',
    })
    expect(listenOptions('reuseport', 8000, '127.0.0.1')).toEqual({
      port: 8000,
      host: '127.0.0.1',
      exclusive: true,
      reusePort: true,
    })
  })
})

describe('server.hosts', () => {
  test('unset or empty: all interfaces', () => {
    for (const value of [undefined, null, '', [], ' , ']) {
      expect(listenHosts(value)).toEqual([])
    }
  })

  test('a list, or a string separated by commas or spaces', () => {
    expect(listenHosts(['127.0.0.1', '::1'])).toEqual(['127.0.0.1', '::1'])
    expect(listenHosts('127.0.0.1,::1')).toEqual(['127.0.0.1', '::1'])
    expect(listenHosts(' 127.0.0.1  ::1 ')).toEqual(['127.0.0.1', '::1'])
    expect(listenHosts('localhost')).toEqual(['localhost'])
  })

  test('duplicates are dropped', () => {
    expect(listenHosts(['::1', ' ::1', '127.0.0.1'])).toEqual([
      '::1',
      '127.0.0.1',
    ])
  })

  test('anything else is a config error', () => {
    for (const value of [8000, true, { host: '::1' }, ['::1', 1], ['']]) {
      expect(() => listenHosts(value)).toThrow(AcceptConfigError)
    }
  })
})
