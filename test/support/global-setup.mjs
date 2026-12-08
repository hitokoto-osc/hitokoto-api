import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const Process = require('./process.cjs')
const FixtureServer = require('./fixture-server.cjs')

let fixtureServer

export async function setup() {
  // serves test/fixtures/bundle; the core syncs from it instead of jsDelivr
  fixtureServer = await FixtureServer.start()
  await Process.setup()
}

export async function teardown() {
  await Process.teardown()
  await FixtureServer.stop(fixtureServer)
}
