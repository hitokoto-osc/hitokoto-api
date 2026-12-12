// Snapshot sync (src/snapshot.ts), doc#79 §5 and Phase 3 p3/03.
// Every failure must leave the pointer unchanged and no staging directory.
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import fsp from 'node:fs/promises'
import { describe, expect, test, vi } from 'vitest'
import {
  FIXTURES_DIR as FIXTURES,
  BASE_URL,
  bundleURL,
} from '@hitokoto/test-fixtures'

import * as snapshot from '../src/snapshot.ts'

const quiet = { warn() {}, error() {}, info() {}, verbose() {} }

function recorder() {
  const lines = []
  const log = (line) => lines.push(line)
  return { lines, logger: { warn: log, error: log, info: log, verbose: log } }
}

const tempRoot = () =>
  join(mkdtempSync(join(tmpdir(), 'hitokoto-sync-')), 'sentences')

// integrity: auto, since several fixtures are protocol 1.0.0
const http = (
  dir: string,
  extra: Partial<snapshot.SnapshotOptions> = {},
): Omit<snapshot.SnapshotOptions, 'root'> => ({
  indexUrl: `${bundleURL(dir)}version.json`,
  integrity: 'auto',
  logger: quiet,
  ...extra,
})

const pointerText = (root) =>
  existsSync(join(root, 'current'))
    ? readFileSync(join(root, 'current'), 'utf8')
    : null
const leftovers = (root) =>
  existsSync(root)
    ? readdirSync(root).filter((n) => n.startsWith('.staging'))
    : []

// Run a sync that must fail; returns the error after checking that nothing
// changed on disk.
async function failing(root, options) {
  const before = pointerText(root)
  const snapshotsBefore = snapshot.listSnapshots(root).map((s) => s.dir)
  const err = await snapshot.sync({ root, ...options }).then(
    () => null,
    (e) => e,
  )
  expect(err).not.toBeNull()
  expect(pointerText(root)).toBe(before)
  expect(snapshot.listSnapshots(root).map((s) => s.dir)).toEqual(
    snapshotsBefore,
  )
  expect(leftovers(root)).toEqual([])
  return err
}

describe('sync: success', () => {
  test('first sync commits a snapshot and the pointer', async () => {
    const root = tempRoot()
    const result = await snapshot.sync({ root, ...http('v1.0.0') })
    expect(result.status).toBe('updated')
    expect(result.status === 'updated' && result.total).toBe(46)
    expect(result.pointer).toMatchObject({
      dir: 'snapshots/1.0.1400-1796654643553',
      bundle_version: '1.0.1400',
      protocol_version: '1.0.0',
      integrity: 'none',
    })
    expect(snapshot.readPointer(root)).toEqual(result.pointer)
    // the snapshot holds the bundle's files, byte for byte for the data
    const dir = join(root, result.pointer.dir)
    for (const file of ['categories.json', 'sentences/a.json']) {
      expect(readFileSync(join(dir, file))).toEqual(
        readFileSync(join(FIXTURES, 'v1.0.0', file)),
      )
    }
    expect(leftovers(root)).toEqual([])
  })

  test('same version: unchanged; newer version: updated, both kept', async () => {
    const root = tempRoot()
    await snapshot.sync({ root, ...http('v1.0.0') })
    const again = await snapshot.sync({ root, ...http('v1.0.0') })
    expect(again.status).toBe('unchanged')
    const next = await snapshot.sync({ root, ...http('v1.0.1') })
    expect(next).toMatchObject({
      status: 'updated',
      total: 43, // category l is empty in v1.0.1: allowed (Q25)
      pointer: { bundle_version: '1.0.1401', integrity: 'sha256' },
      previous: { bundle_version: '1.0.1400' },
    })
    expect(snapshot.listSnapshots(root).map((s) => s.bundle_version)).toEqual([
      '1.0.1401',
      '1.0.1400',
    ])
  })

  test('files_url pinned by version (jsDelivr layout)', async () => {
    const root = tempRoot()
    const result = await snapshot.sync({
      root,
      ...http('v1.0.1', {
        filesUrl: `${BASE_URL}/gh/sentences-bundle@v{bundle_version}/`,
      }),
    })
    expect(result.pointer.bundle_version).toBe('1.0.1401')
  })

  test('local_dir: no network', async () => {
    const root = tempRoot()
    const result = await snapshot.sync({
      root,
      localDir: join(FIXTURES, 'v1.0.1'),
      logger: quiet,
    })
    expect(result.pointer.bundle_version).toBe('1.0.1401')
  })

  test('only the newest `retain` snapshots are kept', async () => {
    const root = tempRoot()
    // fake older snapshots
    for (const name of ['1.0.1398-1', '1.0.1399-1']) {
      mkdirSync(join(root, 'snapshots', name), { recursive: true })
    }
    await snapshot.sync({ root, ...http('v1.0.0'), retain: 2 })
    await snapshot.sync({ root, ...http('v1.0.1'), retain: 2 })
    expect(snapshot.listSnapshots(root).map((s) => s.bundle_version)).toEqual([
      '1.0.1401',
      '1.0.1400',
    ])
  })

  test('stale staging directories are removed, fresh ones kept', async () => {
    const root = tempRoot()
    mkdirSync(join(root, '.staging-1-old'), { recursive: true })
    const twoHoursAgo = new Date(Date.now() - 2 * 60 * 60 * 1000)
    utimesSync(join(root, '.staging-1-old'), twoHoursAgo, twoHoursAgo)
    await snapshot.cleanStaging(root)
    expect(leftovers(root)).toEqual([])
    mkdirSync(join(root, '.staging-1-new'), { recursive: true })
    await snapshot.cleanStaging(root)
    expect(leftovers(root)).toEqual(['.staging-1-new'])
  })
})

describe('sync: failures keep the pointer and leave no staging directory', () => {
  // a root whose current snapshot is older than every fixture (1.0.1300)
  async function withV100() {
    const root = tempRoot()
    const older = mkdtempSync(join(tmpdir(), 'hitokoto-older-'))
    cpSync(join(FIXTURES, 'v1.0.0'), older, { recursive: true })
    const version = JSON.parse(
      readFileSync(join(older, 'version.json'), 'utf8'),
    )
    version.bundle_version = '1.0.1300'
    writeFileSync(join(older, 'version.json'), JSON.stringify(version))
    await snapshot.sync({
      root,
      localDir: older,
      integrity: 'auto',
      logger: quiet,
    })
    return root
  }

  test('connection cut while downloading a file', async () => {
    const root = await withV100()
    const err = await failing(root, {
      ...http('v1.0.1', { filesUrl: bundleURL('v1.0.1', 'cut') }),
    })
    expect(err.code).toBe('Http')
  })

  test('file answered with 404', async () => {
    const root = await withV100()
    const err = await failing(root, {
      ...http('v1.0.1', { filesUrl: bundleURL('v1.0.1', 'status-404') }),
    })
    expect(err).toMatchObject({ code: 'HttpStatus', actual: 404 })
  })

  test('index unreachable', async () => {
    const root = await withV100()
    const err = await failing(root, {
      indexUrl: `${bundleURL('v1.0.1', 'drop')}version.json`,
      logger: quiet,
    })
    expect(err.code).toBe('Http')
  })

  test.each([
    ['integrity-mismatch', 'IntegrityMismatch'],
    ['size-mismatch', 'SizeMismatch'],
    ['type-mismatch', 'TypeMismatch'],
    ['truncated', 'UnexpectedEof'],
  ])('bad/%s: %s', async (name, code) => {
    const root = await withV100()
    const err = await failing(root, http(`bad/${name}`))
    expect(err.code).toBe(code)
  })

  test('protocol 1.1.0: UnsupportedProtocol before downloading', async () => {
    const root = await withV100()
    const err = await failing(root, http('bad/unsupported-protocol'))
    expect(err.code).toBe('UnsupportedProtocol')
  })

  test('a record path with ..: InvalidRecordPath, nothing written outside', async () => {
    const parent = mkdtempSync(join(tmpdir(), 'hitokoto-sync-'))
    const root = join(parent, 'sentences')
    await snapshot.sync({ root, ...http('v1.0.0') })
    const err = await failing(root, http('bad/invalid-record-path'))
    expect(err.code).toBe('InvalidRecordPath')
    expect(readdirSync(parent)).toEqual(['sentences'])
    expect(readdirSync(root).sort()).toEqual(['current', 'snapshots'])
  })

  test('an older remote version is skipped (no rollback)', async () => {
    const root = tempRoot()
    await snapshot.sync({ root, ...http('v1.0.1') })
    const before = pointerText(root)
    const log = recorder()
    const result = await snapshot.sync({
      root,
      ...http('v1.0.0'),
      logger: log.logger,
    })
    expect(result.status).toBe('older')
    expect(pointerText(root)).toBe(before)
    expect(log.lines.join('\n')).toMatch(/older than the local 1\.0\.1401/)
  })

  test('a bundle without any sentence is rejected', async () => {
    const root = await withV100()
    const empty = mkdtempSync(join(tmpdir(), 'hitokoto-empty-'))
    cpSync(join(FIXTURES, 'v1.0.0'), empty, { recursive: true })
    const version = JSON.parse(
      readFileSync(join(empty, 'version.json'), 'utf8'),
    )
    version.bundle_version = '1.0.1500'
    writeFileSync(join(empty, 'version.json'), JSON.stringify(version))
    for (const record of version.sentences) {
      writeFileSync(join(empty, record.path), '[]')
    }
    const err = await failing(root, {
      localDir: empty,
      integrity: 'auto',
      logger: quiet,
    })
    expect(err.code).toBe('EmptyBundle')
  })

  test('the default (integrity: required) rejects protocol 1.0.0 and says why', async () => {
    const root = tempRoot()
    const { integrity, ...defaults } = http('v1.0.0')
    const err = await failing(root, defaults)
    expect(err.code).toBe('MissingIntegrity')
    expect(err.message).toMatch(/protocol 1\.0\.0/)
    expect(err.message).toMatch(/sentences\.integrity is "required"/)
    expect(err.message).toMatch(/set sentences\.integrity to "auto"/)
  })

  test('integrity: required rejects protocol 1.0.0', async () => {
    const root = tempRoot()
    const err = await failing(root, http('v1.0.0', { integrity: 'required' }))
    expect(err.code).toBe('MissingIntegrity')
    expect(existsSync(join(root, 'current'))).toBe(false)
  })

  test('integrity: required accepts protocol 1.0.1', async () => {
    const root = tempRoot()
    const result = await snapshot.sync({
      root,
      ...http('v1.0.1', { integrity: 'required' }),
    })
    expect(result.status).toBe('updated')
  })

  test('a file above max_file_bytes', async () => {
    const root = await withV100()
    const err = await failing(root, http('v1.0.1', { maxFileBytes: 100 }))
    expect(err.code).toBe('FileTooLarge')
  })
})

describe('startup (Q26)', () => {
  test('the current snapshot is used as is', async () => {
    const root = tempRoot()
    const { pointer } = await snapshot.sync({ root, ...http('v1.0.1') })
    const ready = await snapshot.prepareStartup({
      root,
      indexUrl: `${bundleURL('v1.0.1', 'drop')}version.json`,
      integrity: 'auto',
      logger: quiet,
    })
    expect(ready).toEqual({ pointer, synced: false })
  })

  test('a corrupt sole snapshot is rebuilt even at the same version', async () => {
    const options = { root: tempRoot(), ...http('v1.0.1'), startupRetries: 1 }
    const { pointer } = await snapshot.sync(options)
    writeFileSync(join(options.root, pointer.dir, 'sentences/a.json'), '[]')
    expect((await snapshot.prepareStartup(options)).synced).toBe(true)
    expect(await snapshot.resolveStartup(options)).toMatchObject({
      dir: pointer.dir,
    })
  })

  test('tightening auto to required rejects the same unsigned version', async () => {
    const root = tempRoot()
    await snapshot.sync({ root, ...http('v1.0.0') })
    await expect(
      snapshot.prepareStartup({
        root,
        ...http('v1.0.0'),
        integrity: 'required',
        startupRetries: 1,
      }),
    ).rejects.toMatchObject({ code: 'MissingIntegrity' })
  })

  test('a broken sole snapshot still prevents rollback', async () => {
    const root = tempRoot()
    const { pointer } = await snapshot.sync({ root, ...http('v1.0.1') })
    writeFileSync(join(root, pointer.dir, 'categories.json'), '[')
    await expect(
      snapshot.prepareStartup({ root, ...http('v1.0.0'), startupRetries: 1 }),
    ).rejects.toMatchObject({ code: 'SourceOlder' })
    expect(snapshot.readPointer(root)).toEqual(pointer)
  })

  test('failed GC warns but still returns the committed update for IPC', async () => {
    const root = tempRoot()
    const { pointer } = await snapshot.sync({ root, ...http('v1.0.0') })
    const log = recorder()
    const rm = fsp.rm
    const spy = vi.spyOn(fsp, 'rm').mockImplementation(async (p, opts) => {
      if (p === join(root, pointer.dir)) throw new Error('busy')
      return rm(p, opts)
    })
    try {
      const result = await snapshot.sync({
        root,
        ...http('v1.0.1'),
        logger: log.logger,
        retain: 1,
      })
      expect(result.status).toBe('updated')
      expect(snapshot.readPointer(root)).toEqual(result.pointer)
      expect(log.lines.join(' ')).toContain('cleanup failed: busy')
    } finally {
      spy.mockRestore()
    }
  })

  test('a broken current snapshot falls back to the previous one', async () => {
    const root = tempRoot()
    await snapshot.sync({ root, ...http('v1.0.0') })
    const { pointer } = await snapshot.sync({ root, ...http('v1.0.1') })
    writeFileSync(join(root, pointer.dir, 'sentences/a.json'), '[{"id": 1')
    const ready = await snapshot.prepareStartup({
      root,
      indexUrl: `${bundleURL('v1.0.1', 'drop')}version.json`,
      integrity: 'auto',
      logger: quiet,
    })
    expect(ready.synced).toBe(false)
    expect(ready.pointer.bundle_version).toBe('1.0.1400')
    expect(snapshot.readPointer(root).bundle_version).toBe('1.0.1400')
  })

  test('a lost pointer is rebuilt from the newest snapshot', async () => {
    const root = tempRoot()
    await snapshot.sync({ root, ...http('v1.0.1') })
    rmSync(join(root, 'current'))
    const ready = await snapshot.resolveStartup({
      root,
      indexUrl: 'http://127.0.0.1:1/',
      logger: quiet,
    })
    expect(ready.bundle_version).toBe('1.0.1401')
  })

  test('no snapshot: blocking sync', async () => {
    const root = tempRoot()
    const ready = await snapshot.prepareStartup({ root, ...http('v1.0.0') })
    expect(ready.synced).toBe(true)
    expect(ready.pointer.bundle_version).toBe('1.0.1400')
  })

  test('no snapshot and the source unreachable: retries, then throws', async () => {
    const root = tempRoot()
    const log = recorder()
    const err = await snapshot
      .prepareStartup({
        root,
        indexUrl: `${bundleURL('v1.0.0', 'drop')}version.json`,
        startupRetries: 3,
        startupDelayMs: 10,
        logger: log.logger,
      })
      .catch((e) => e)
    expect(err.code).toBe('Http')
    expect(log.lines.filter((l) => /attempt \d\/3/.test(l))).toHaveLength(2)
    expect(snapshot.readPointer(root)).toBeNull()
  })
})

describe('transient Windows file errors', () => {
  const failing = (code: string, times: number) => {
    let calls = 0
    const fn = async () => {
      calls++
      if (calls <= times) {
        throw Object.assign(new Error(code), { code })
      }
      return 'done'
    }
    return { fn, calls: () => calls }
  }

  test('EPERM, EBUSY and EACCES are retried on Windows', async () => {
    for (const code of ['EPERM', 'EBUSY', 'EACCES']) {
      const op = failing(code, 3)
      await expect(snapshot.retryTransient(op.fn, 'win32')).resolves.toBe(
        'done',
      )
      expect(op.calls()).toBe(4)
    }
  })

  test('other errors and other platforms fail at once', async () => {
    const other = failing('ENOENT', 1)
    await expect(snapshot.retryTransient(other.fn, 'win32')).rejects.toThrow(
      'ENOENT',
    )
    expect(other.calls()).toBe(1)
    const linux = failing('EPERM', 1)
    await expect(snapshot.retryTransient(linux.fn, 'linux')).rejects.toThrow(
      'EPERM',
    )
    expect(linux.calls()).toBe(1)
  })

  test('a lasting error is thrown after 8 tries', async () => {
    const op = failing('EPERM', Infinity)
    await expect(snapshot.retryTransient(op.fn, 'win32')).rejects.toThrow(
      'EPERM',
    )
    expect(op.calls()).toBe(8)
  })
})
