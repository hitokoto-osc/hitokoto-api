import { expect, test, vi, afterEach } from 'vitest'
import nconf from 'nconf'
import * as sdk from '@sentry/node'

const types = []
vi.mock('@sentry/node', async (importOriginal) => {
  const real = await importOriginal()
  return {
    ...real,
    init: vi.fn((options) =>
      real.init({
        ...options,
        transport: () => ({
          async send([, items]) {
            for (const [header] of items) types.push(header.type)
            return { statusCode: 200 }
          },
          async flush() {
            return true
          },
        }),
      }),
    ),
  }
})

afterEach(async () => {
  await sdk.close()
  sdk.getCurrentHub().bindClient(undefined)
  vi.unstubAllEnvs()
  vi.clearAllMocks()
  vi.resetModules()
  types.length = 0
})

test.each([
  [false, false],
  [false, true],
  [true, false],
  [true, true],
])('error=%s performance=%s with ambient DSN', async (error, performance) => {
  vi.stubEnv('SENTRY_DSN', 'https://public@example.invalid/1')
  nconf.overrides({ telemetry: { error, performance }, version: 'test' })
  await import('../../src/tracing.ts')
  expect(sdk.init).toHaveBeenCalledTimes(error || performance ? 1 : 0)
  const client = sdk.getCurrentHub().getClient()
  if (!error && !performance) {
    expect(client).toBeUndefined()
    return
  }
  expect(
    client
      .getOptions()
      .integrations.map((i) => i.name)
      .includes('OnUnhandledRejection'),
  ).toBe(error)
  expect(client.getOptions().tracesSampler() > 0).toBe(performance)
  sdk.captureException(new Error('test error'))
  sdk.captureEvent({
    type: 'transaction',
    transaction: 'test transaction',
    start_timestamp: 1,
    timestamp: 2,
    contexts: { trace: { trace_id: 'a'.repeat(32), span_id: 'b'.repeat(16) } },
  })
  await sdk.flush(2000)
  expect(types.includes('event')).toBe(error)
  expect(types.includes('transaction')).toBe(performance)
})
