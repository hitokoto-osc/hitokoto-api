import { fork } from 'node:child_process'
import { once } from 'node:events'
import { mkdtempSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { sync, messages } from '@hitokoto/sentence-store'
import { FIXTURES_DIR } from '@hitokoto/test-fixtures'
import { test, expect } from 'vitest'

test.each([true, false])(
  'worker never announces started on a failed startup (snapshot present: %s)',
  async (present) => {
    const dir = mkdtempSync(join(tmpdir(), 'hitokoto-worker-'))
    writeFileSync(join(dir, 'config.yml'), '{}')
    if (present)
      await sync({
        root: join(dir, 'sentences'),
        localDir: join(FIXTURES_DIR, 'v1.0.1'),
      })
    const server = createServer().listen(0, '127.0.0.1')
    await once(server, 'listening')
    const { port } = server.address()
    await new Promise((resolve) => server.close(resolve))
    // Run the worker directly with IPC, outside cluster. Binding the same
    // address a second time must fail, even though the first listen succeeds.
    const child = fork(
      new URL('../../src/http/worker.ts', import.meta.url),
      [],
      {
        env: {
          ...process.env,
          HITOKOTO_DATA_DIR: dir,
          config_file: join(dir, 'config.yml'),
        },
        execArgv: [],
        silent: true,
      },
    )
    const keys = []
    let log = ''
    child.stdout.on('data', (chunk) => {
      log += chunk
    })
    child.stderr.on('data', (chunk) => {
      log += chunk
    })
    child.on('message', ({ key }) => {
      keys.push(key)
      if (key === 'worker_ready')
        child.send({
          key: 'start_server',
          data: { port, accept: 'primary', hosts: ['127.0.0.1', '127.0.0.1'] },
        })
    })
    const timer = setTimeout(() => child.kill(), 20000)
    try {
      const [code] = await once(child, 'close')
      expect(code).toBe(1)
      expect(keys).toContain('worker_ready')
      expect(keys).not.toContain('started')
      if (present) expect(keys).toContain(messages.LOADED)
      expect(log).toContain(present ? 'EADDRINUSE' : 'no sentence snapshot')
    } finally {
      clearTimeout(timer)
    }
  },
)
