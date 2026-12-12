import type { Server } from 'node:http'
import { start, stop } from '@hitokoto/test-fixtures'

let server: Server | undefined

export async function setup() {
  server = await start()
}

export async function teardown() {
  await stop(server)
}
