const path = require('path')
const http = require('http')
const { spawn, spawnSync } = require('child_process')

const ROOT = path.join(__dirname, '../../')
const BASE_URL = 'http://127.0.0.1:8000/'
const STARTUP_TIMEOUT =
  Number(process.env.HITOKOTO_TEST_STARTUP_TIMEOUT) || 180000

/**
 * Resolve which program serves the black-box tests:
 * - HITOKOTO_TEST_BINARY=<path>  a compiled single executable (bun build --compile)
 * - HITOKOTO_TEST_RUNTIME=bun    run core.js with Bun
 * - default                     run core.js with the Node.js running jest
 */
function resolveCommand() {
  if (process.env.HITOKOTO_TEST_BINARY) {
    return { command: path.resolve(process.env.HITOKOTO_TEST_BINARY), args: [] }
  }
  const runtime = process.env.HITOKOTO_TEST_RUNTIME || 'node'
  const command = runtime === 'node' ? process.execPath : runtime
  return { command, args: [path.join(ROOT, 'core.js')] }
}

function ping() {
  return new Promise((resolve) => {
    const req = http.get(BASE_URL, { timeout: 2000 }, (res) => {
      res.resume()
      resolve(res.statusCode === 200)
    })
    req.on('timeout', () => req.destroy())
    req.on('error', () => resolve(false))
  })
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

module.exports = class Process {
  static async setup() {
    const { command, args } = resolveCommand()
    console.log(`\n[process] starting: ${command} ${args.join(' ')}`)
    const core = spawn(command, args, {
      cwd: ROOT,
      env: {
        ...process.env,
        NODE_ENV: 'test',
        url: 'https://v1.hitokoto.cn',
        api_name: 'sh-01-X23Hwoc',
        workers: 1, // only setup 1 worker
        'requests.hosts': "['127.0.0.1:8000']",
        'redis.host': '127.0.0.1',
        'redis.port': 6379,
      },
      stdio: [
        'ignore',
        process.env.HITOKOTO_TEST_VERBOSE ? 'inherit' : 'ignore',
        'inherit',
      ],
    })
    globalThis.__HITOKOTO_CORE__ = core
    let exited = null
    core.on('exit', (code, signal) => {
      exited = { code, signal }
      console.log(`[process] core exited (code: ${code}, signal: ${signal})`)
    })
    const spawnError = new Promise((resolve, reject) =>
      core.on('error', reject),
    )

    const deadline = Date.now() + STARTUP_TIMEOUT
    const waitReady = (async () => {
      while (Date.now() < deadline) {
        if (exited) {
          throw new Error(
            `[process] core exited before ready (code: ${exited.code}, signal: ${exited.signal})`,
          )
        }
        if (await ping()) {
          console.log('[process] core process started.')
          return
        }
        await sleep(500)
      }
      throw new Error(`[process] core not ready after ${STARTUP_TIMEOUT}ms`)
    })()
    try {
      await Promise.race([waitReady, spawnError])
    } catch (e) {
      await Process.teardown()
      throw e
    }
  }

  static async teardown() {
    const core = globalThis.__HITOKOTO_CORE__
    if (!core || core.exitCode !== null || core.signalCode !== null) return
    const exited = new Promise((resolve) => core.once('exit', resolve))
    if (process.platform === 'win32') {
      // Windows has no POSIX signals: kill the whole tree (cron child + cluster workers)
      spawnSync('taskkill', ['/pid', String(core.pid), '/T', '/F'])
    } else {
      core.kill('SIGTERM') // core.js notifies its children and exits
    }
    const timer = setTimeout(() => core.kill('SIGKILL'), 15000)
    await exited
    clearTimeout(timer)
  }
}
