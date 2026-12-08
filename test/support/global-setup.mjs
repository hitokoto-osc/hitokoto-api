import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const Process = require('./process.cjs')

export async function setup() {
  await Process.setup()
}

export async function teardown() {
  await Process.teardown()
}
