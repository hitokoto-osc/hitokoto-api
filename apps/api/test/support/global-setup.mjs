import { createRequire } from 'node:module'
import * as FixtureServer from '@hitokoto/test-fixtures'

const require = createRequire(import.meta.url)
const Process = require('./process.cjs')

let fixtureServer

export async function setup() {
  // serves the @hitokoto/test-fixtures bundles; the core syncs from it instead of jsDelivr
  fixtureServer = await FixtureServer.start()
  await Process.setup()
}

export async function teardown() {
  await Process.teardown()
  await FixtureServer.stop(fixtureServer)
}
