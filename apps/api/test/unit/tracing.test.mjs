import { createRequire } from 'node:module'
import { beforeAll, describe, expect, it } from 'vitest'

// load through Node's require so src/ runs exactly as in production
const require = createRequire(import.meta.url)
const nconf = require('nconf')

describe('tracing', () => {
  beforeAll(() => {
    // Telemetry off: Sentry.init gets no DSN and never sends anything.
    nconf.overrides({
      telemetry: { error: false, performance: false, debug: false },
      version: 'test',
    })
  })

  it('CaptureUncaughtException reports at fatal level without throwing', () => {
    const { Sentry, CaptureUncaughtException } = require('../../src/tracing.ts')
    const levels = []
    const original = Sentry.Scope.prototype.setLevel
    Sentry.Scope.prototype.setLevel = function (level) {
      levels.push(level)
      return original.call(this, level)
    }
    try {
      expect(() => CaptureUncaughtException(new Error('boom'))).not.toThrow()
    } finally {
      Sentry.Scope.prototype.setLevel = original
    }
    expect(levels).toEqual(['fatal'])
  })
})
