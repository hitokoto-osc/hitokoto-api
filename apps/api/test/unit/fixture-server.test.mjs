import { createRequire } from 'node:module'
import { describe, expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const { BASE_URL, bundleURL } = require('../support/fixture-server.cjs')

// The server itself is started by test/support/global-setup.mjs.
describe('fixture server', () => {
  test('serves a bundle directory', async () => {
    const res = await fetch(new URL('version.json', bundleURL('v1.0.0')))
    expect(res.status).toBe(200)
    expect((await res.json()).bundle_version).toBe('1.0.1400')
  })

  test('serves the jsDelivr layout pinned to a version', async () => {
    const res = await fetch(
      `${BASE_URL}/gh/sentences-bundle@v1.0.1401/version.json`,
    )
    expect((await res.json()).protocol_version).toBe('1.0.1')
  })

  test('404 for unknown files and ../ escapes', async () => {
    expect(
      (await fetch(new URL('nope.json', bundleURL('v1.0.0')))).status,
    ).toBe(404)
    expect(
      (await fetch(`${BASE_URL}/bundle/..%2F..%2Fpackage.json`)).status,
    ).toBe(404)
  })

  test('fault: status', async () => {
    const res = await fetch(
      new URL('version.json', bundleURL('v1.0.0', 'status-500')),
    )
    expect(res.status).toBe(500)
  })

  test('fault: drop', async () => {
    await expect(
      fetch(new URL('version.json', bundleURL('v1.0.0', 'drop'))),
    ).rejects.toThrow()
  })

  test('fault: cut', async () => {
    const res = await fetch(
      new URL('sentences/a.json', bundleURL('v1.0.0', 'cut')),
    )
    await expect(res.text()).rejects.toThrow()
  })

  test('fault: delay', async () => {
    const start = Date.now()
    await fetch(new URL('version.json', bundleURL('v1.0.0', 'delay-300')))
    expect(Date.now() - start).toBeGreaterThanOrEqual(250)
  })
})
