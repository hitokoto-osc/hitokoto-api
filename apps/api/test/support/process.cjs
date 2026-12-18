const fs = require('fs')
const os = require('os')
const path = require('path')
const http = require('http')
const { spawn, spawnSync } = require('child_process')
const { bundleURL, fixtureDir } = require('@hitokoto/test-fixtures')

const ROOT = path.join(__dirname, '../../')
const BASE_URL = 'http://127.0.0.1:8000/'
// HITOKOTO_TEST_REDIS=1: the cores use the Redis server on 127.0.0.1:6379
// (database 10); otherwise they run without Redis, the default setup.
const USE_REDIS = process.env.HITOKOTO_TEST_REDIS === '1'
const STARTUP_TIMEOUT =
  Number(process.env.HITOKOTO_TEST_STARTUP_TIMEOUT) || 180000

/**
 * Resolve which program serves the black-box tests:
 * - HITOKOTO_TEST_BINARY=<path>  a standalone executable (Rust or Bun)
 * - HITOKOTO_TEST_RUNTIME=bun    run entry.ts with Bun
 * - HITOKOTO_TEST_ENTRY=<file>   run that file instead of entry.ts
 * - default                     run entry.ts with the Node.js running vitest
 */
function resolveCommand() {
  if (process.env.HITOKOTO_TEST_BINARY) {
    // relative to where `pnpm test` was typed (pnpm -F runs in apps/api)
    const base = process.env.INIT_CWD || process.cwd()
    return {
      command: path.resolve(base, process.env.HITOKOTO_TEST_BINARY),
      args: [],
    }
  }
  const runtime = process.env.HITOKOTO_TEST_RUNTIME || 'node'
  const command = runtime === 'node' ? process.execPath : runtime
  // HITOKOTO_TEST_ENTRY=<file>: another entry, e.g. the tsdown build
  const entry = process.env.HITOKOTO_TEST_ENTRY
    ? path.resolve(
        process.env.INIT_CWD || process.cwd(),
        process.env.HITOKOTO_TEST_ENTRY,
      )
    : path.join(ROOT, 'entry.ts')
  return { command, args: [entry] }
}

function ping(baseURL = BASE_URL) {
  return new Promise((resolve) => {
    const req = http.get(baseURL, { timeout: 2000 }, (res) => {
      res.resume()
      resolve(res.statusCode === 200)
    })
    req.on('timeout', () => req.destroy())
    req.on('error', () => resolve(false))
  })
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

/** A new, empty data directory (config, logs, sentence snapshots). */
const tempDataDir = () =>
  fs.mkdtempSync(path.join(os.tmpdir(), 'hitokoto-data-'))

// Keep the shared v2 test inputs and adapt only explicit fixture overrides.
// A developer's inherited HITOKOTO_* settings must never point a test at a
// real data directory, Redis server or upstream mirror.
function coreEnvironment(overrides) {
  if (process.env.HITOKOTO_TEST_RUST !== '1') {
    return { ...process.env, ...overrides }
  }
  const result = Object.fromEntries(
    Object.entries(process.env).filter(([key]) => !/^HITOKOTO_/i.test(key)),
  )
  for (const [key, value] of Object.entries(overrides)) {
    if (value === undefined) continue
    const name =
      key.startsWith('HITOKOTO_') || key === 'NODE_ENV'
        ? key
        : 'HITOKOTO_' + key.toUpperCase().replaceAll('.', '__')
    result[name] = value
  }
  return result
}

/**
 * Spawn a core process. `env` is merged over the default test environment;
 * unless it sets HITOKOTO_DATA_DIR, the core gets an empty data directory.
 * Returns the child plus `exited`, a promise of { code, signal }, and
 * `dataDir`.
 */
function spawnCore(env = {}, options = []) {
  const dataDir = env.HITOKOTO_DATA_DIR ?? tempDataDir()
  const { command, args } = resolveCommand()
  console.log(`
[process] starting: ${command} ${args.join(' ')}`)
  const core = spawn(command, [...args, ...options], {
    cwd: ROOT,
    env: coreEnvironment({
      NODE_ENV: 'test',
      url: 'https://v1.hitokoto.cn',
      api_name: 'sh-01-X23Hwoc',
      workers: 1, // only setup 1 worker
      'requests.hosts': '["v1.hitokoto.cn"]',
      // no internet: sentences from the fixture server, no update check,
      // nothing sent to Sentry
      'sentences.index_url': `${bundleURL('v1.0.0')}version.json`,
      'sentences.files_url': bundleURL('v1.0.0'),
      'sentences.local_dir':
        process.env.HITOKOTO_TEST_LOCAL === '1' ? fixtureDir('v1.0.0') : '',
      'sentences.reload_jitter_ms': 0,
      // fixture v1.0.0 has no digests (protocol 1.0.0)
      'sentences.integrity': 'auto',
      ...(USE_REDIS
        ? {
            // a Redis database of its own, emptied before every run
            'redis.host': '127.0.0.1',
            'redis.port': 6379,
            'redis.database': 10,
          }
        : {}),
      HITOKOTO_NO_UPDATE_CHECK: '1',
      'telemetry.error': false,
      'telemetry.performance': false,
      ...env,
      HITOKOTO_DATA_DIR: dataDir,
    }),
    stdio: [
      'ignore',
      process.env.HITOKOTO_TEST_VERBOSE ? 'inherit' : 'ignore',
      'inherit',
    ],
  })
  core.dataDir = dataDir
  core.exited = new Promise((resolve) => {
    core.once('error', (error) => {
      core.spawnError = error
      if (!core.pid) resolve({ code: null, signal: null, error })
    })
    core.once('exit', (code, signal) => {
      console.log(`[process] core exited (code: ${code}, signal: ${signal})`)
      resolve({ code, signal })
    })
  })
  return core
}

/** Wait until `baseURL` answers 200; reject if the core exits first. */
async function waitReady(core, baseURL = BASE_URL, timeout = STARTUP_TIMEOUT) {
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    if (core.spawnError) throw core.spawnError
    if (core.exitCode !== null || core.signalCode !== null) {
      throw new Error(
        `[process] core exited before ready (code: ${core.exitCode}, signal: ${core.signalCode})`,
      )
    }
    if (await ping(baseURL)) {
      console.log('[process] core process started.')
      return
    }
    await sleep(500)
  }
  throw new Error(`[process] core not ready after ${timeout}ms`)
}

async function stopCore(core) {
  if (!core?.pid || core.exitCode !== null || core.signalCode !== null) return
  if (process.platform === 'win32') {
    // Windows has no POSIX signals: kill the whole tree (cron child + cluster workers)
    spawnSync('taskkill', ['/pid', String(core.pid), '/T', '/F'])
  } else {
    core.kill('SIGTERM') // the primary notifies its children and exits
  }
  const timer = setTimeout(() => core.kill('SIGKILL'), 15000)
  await core.exited
  clearTimeout(timer)
}

// Redis databases the tests may use; global-setup flushes all of them.
// 10: the cores' counters and caches (sentences are no longer in Redis).
const TEST_DATABASES = [10]

async function flushTestDatabases() {
  const Redis = require('ioredis')
  const redis = new Redis({ host: '127.0.0.1', port: 6379, lazyConnect: true })
  await redis.connect()
  try {
    for (const db of TEST_DATABASES) {
      await redis.select(db)
      await redis.flushdb()
    }
  } finally {
    redis.disconnect()
  }
}

module.exports = class Process {
  static async setup() {
    if (USE_REDIS) await flushTestDatabases()
    const core = spawnCore()
    globalThis.__HITOKOTO_CORE__ = core
    try {
      await waitReady(core)
    } catch (e) {
      await Process.teardown()
      throw e
    }
  }

  static async teardown() {
    await stopCore(globalThis.__HITOKOTO_CORE__)
  }
}

module.exports.USE_REDIS = USE_REDIS
module.exports.spawnCore = spawnCore
module.exports.waitReady = waitReady
module.exports.stopCore = stopCore
