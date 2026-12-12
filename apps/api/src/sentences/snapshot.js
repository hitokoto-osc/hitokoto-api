'use strict'
// Local sentence snapshots and the transactional sync (doc#79 §5.2–§5.5,
// §5.7).
//
// <root>/                        DATA_DIR/sentences
// ├── current                    pointer file (JSON), replaced atomically
// ├── snapshots/<ver>-<updated>/ upstream bundle layout: version.json,
// │                              categories.json, sentences/*.json
// └── .staging-<pid>-<rand>/     a sync in progress
//
// A sync downloads every file once into a staging directory, reads the
// staged copy to EOF with the bundle parser (which checks the structure,
// every field and, for protocol 1.0.1, every digest), then renames it into
// snapshots/ and replaces the pointer. Any failure removes the staging
// directory and leaves the pointer as it was.
const fs = require('fs')
const fsp = require('fs/promises')
const path = require('path')
const semver = require('semver')
const { openBundle, ParseError } = require('@hitokoto/bundle-parser')
const { readBundle, integrityOf } = require('./read')

const POINTER = 'current'
const SNAPSHOTS = 'snapshots'
const STAGING = '.staging-'
const STAGING_MAX_AGE = 60 * 60 * 1000

/** A sync failure that is not a parser error; `code` is stable. */
class SyncError extends Error {
  /**
   * @param {'MissingIntegrity'|'EmptyBundle'|'FileTooLarge'|'PathEscape'} code
   */
  constructor(code, message, detail = {}) {
    super(`${code}: ${message}`)
    this.name = 'SyncError'
    this.code = code
    Object.assign(this, detail)
  }
}

const DEFAULTS = {
  root: undefined, // required
  indexUrl: undefined,
  filesUrl: '',
  localDir: '',
  integrity: 'required', // Q22: 2.0 accepts only bundles with digests
  retain: 2,
  timeoutMs: 30000,
  maxFileBytes: 64 * 1024 * 1024,
  startupRetries: 3,
  startupDelayMs: 1000,
  logger: undefined,
}

function normalize(options) {
  const o = { ...DEFAULTS, ...options }
  if (!o.root) throw new TypeError('sentences: `root` is required')
  if (!o.localDir && !o.indexUrl) {
    throw new TypeError('sentences: set `index_url` or `local_dir`')
  }
  if (!['auto', 'required'].includes(o.integrity)) {
    throw new TypeError(
      `sentences.integrity must be "auto" or "required", got "${o.integrity}"`,
    )
  }
  o.logger ??= require('../logger').logger
  return o
}

// ---------------------------------------------------------------------------
// Pointer and snapshot directories

const snapshotName = (version) =>
  `${version.bundle_version}-${version.updated_at}`

/** Order two {bundle_version, updated_at}: < 0 when a is older than b. */
function compareVersions(a, b) {
  return (
    semver.compare(a.bundle_version, b.bundle_version) ||
    Math.sign(a.updated_at - b.updated_at)
  )
}

/** The pointer, or null when it is missing or not a valid pointer. */
function readPointer(root) {
  let pointer
  try {
    pointer = JSON.parse(fs.readFileSync(path.join(root, POINTER), 'utf8'))
  } catch {
    return null
  }
  const valid =
    pointer &&
    typeof pointer.dir === 'string' &&
    /^snapshots\/[^/\\]+$/.test(pointer.dir) &&
    !pointer.dir.endsWith('/..') &&
    semver.valid(pointer.bundle_version) &&
    Number.isSafeInteger(pointer.updated_at)
  return valid ? pointer : null
}

async function writePointer(root, pointer) {
  const tmp = path.join(root, POINTER + '.tmp')
  const file = await fsp.open(tmp, 'w')
  try {
    await file.writeFile(JSON.stringify(pointer, null, 2))
    await file.sync()
  } finally {
    await file.close()
  }
  await fsp.rename(tmp, path.join(root, POINTER))
}

function pointerFor(name, version) {
  return {
    dir: `${SNAPSHOTS}/${name}`,
    bundle_version: version.bundle_version,
    updated_at: version.updated_at,
    protocol_version: version.protocol_version,
    integrity: integrityOf(version),
    committed_at: new Date().toISOString(),
  }
}

/** Snapshots on disk, newest first. */
function listSnapshots(root) {
  let names
  try {
    names = fs.readdirSync(path.join(root, SNAPSHOTS))
  } catch {
    return []
  }
  const snapshots = []
  for (const name of names) {
    const at = name.lastIndexOf('-')
    const version = {
      name,
      dir: `${SNAPSHOTS}/${name}`,
      bundle_version: name.slice(0, at),
      updated_at: Number(name.slice(at + 1)),
    }
    if (at > 0 && semver.valid(version.bundle_version)) {
      if (Number.isSafeInteger(version.updated_at)) snapshots.push(version)
    }
  }
  return snapshots.sort((a, b) => compareVersions(b, a))
}

/** Remove snapshots beyond the newest `retain`, never the current one. */
async function gc(root, retain, current = readPointer(root)) {
  const removed = []
  const snapshots = listSnapshots(root)
  for (const [i, snapshot] of snapshots.entries()) {
    if (i < retain || snapshot.dir === current?.dir) continue
    await fsp.rm(path.join(root, snapshot.dir), {
      recursive: true,
      force: true,
    })
    removed.push(snapshot.dir)
  }
  return removed
}

/** Remove staging directories left by a sync that died over an hour ago. */
async function cleanStaging(root, maxAge = STAGING_MAX_AGE) {
  let names
  try {
    names = await fsp.readdir(root)
  } catch {
    return
  }
  for (const name of names) {
    if (!name.startsWith(STAGING)) continue
    const dir = path.join(root, name)
    const { mtimeMs } = await fsp.stat(dir)
    if (Date.now() - mtimeMs > maxAge) {
      await fsp.rm(dir, { recursive: true, force: true })
    }
  }
}

// ---------------------------------------------------------------------------
// Mirroring the files of one bundle version (Q23)

// The record path as path segments; the parser has already rejected empty,
// `.`, `..` and `:`/`\` segments when it read the index.
const segments = (recordPath) =>
  (recordPath.startsWith('./') ? recordPath.slice(2) : recordPath).split('/')

/** Base URL of the files, built the way the parser builds it. */
function filesBase(o, version) {
  const base = o.filesUrl
    ? new URL(o.filesUrl.replaceAll('{bundle_version}', version.bundle_version))
    : new URL('./', o.indexUrl)
  if (!base.pathname.endsWith('/')) base.pathname += '/'
  return base
}

function fileURL(base, parts) {
  const url = new URL(base)
  url.pathname += parts.map(encodeURIComponent).join('/')
  return url
}

const label = (url) => {
  const safe = new URL(url)
  safe.search = ''
  safe.hash = ''
  return safe.href
}

async function download(url, target, o) {
  const location = label(url)
  let response
  try {
    response = await fetch(url, {
      headers: { 'Accept-Encoding': 'gzip' },
      signal: AbortSignal.timeout(o.timeoutMs),
    })
  } catch {
    throw new ParseError('Http', { location })
  }
  if (response.status !== 200 || !response.body) {
    await response.body?.cancel()
    throw new ParseError('HttpStatus', { location, actual: response.status })
  }
  const file = await fsp.open(target, 'w')
  try {
    let size = 0
    for await (const chunk of response.body) {
      size += chunk.length
      if (size > o.maxFileBytes) {
        throw new SyncError('FileTooLarge', `${location} > ${o.maxFileBytes}`, {
          location,
        })
      }
      await file.write(chunk)
    }
    await file.sync()
  } catch (err) {
    if (err instanceof SyncError) throw err
    if (err?.syscall) throw new ParseError('Io', { location: target })
    throw new ParseError('Http', { location })
  } finally {
    await file.close()
  }
}

async function copy(source, target, o) {
  let size
  try {
    size = (await fsp.stat(source)).size
  } catch {
    throw new ParseError('Io', { location: source })
  }
  if (size > o.maxFileBytes) {
    throw new SyncError('FileTooLarge', `${source} > ${o.maxFileBytes}`, {
      location: source,
    })
  }
  await fsp.copyFile(source, target)
}

async function mirror(version, staging, o) {
  const base = o.localDir ? null : filesBase(o, version)
  const records = [version.categories, ...version.sentences]
  for (const record of records) {
    const parts = segments(record.path)
    const target = path.resolve(staging, ...parts)
    const relative = path.relative(staging, target)
    if (!relative || relative.startsWith('..') || path.isAbsolute(relative)) {
      throw new SyncError('PathEscape', record.path, { location: record.path })
    }
    await fsp.mkdir(path.dirname(target), { recursive: true })
    if (base) await download(fileURL(base, parts), target, o)
    else await copy(path.resolve(o.localDir, ...parts), target, o)
  }
}

// ---------------------------------------------------------------------------
// Sync

function checkIntegrity(version, o) {
  const integrity = integrityOf(version)
  if (integrity === 'sha256') return
  if (o.integrity === 'required') {
    throw new SyncError(
      'MissingIntegrity',
      `bundle ${version.bundle_version} (protocol ${version.protocol_version}) has files without sha256/size, and sentences.integrity is "required". Use a source that publishes protocol 1.0.1 bundles, or set sentences.integrity to "auto" to accept bundles without digests (structure checks only).`,
    )
  }
  if (integrity === 'partial') {
    o.logger.warn(
      `[sentences] bundle ${version.bundle_version}: only some records have sha256/size; checking those`,
    )
  }
}

function checkContent({ version, categories, index }, o) {
  if (index.total === 0) {
    throw new SyncError(
      'EmptyBundle',
      `bundle ${version.bundle_version} has no sentence`,
    )
  }
  const listed = new Set(version.sentences.map((r) => r.key))
  const described = new Set(categories.map((c) => c.key))
  const differ =
    listed.size !== described.size || [...listed].some((k) => !described.has(k))
  if (differ) {
    o.logger.warn(
      `[sentences] bundle ${version.bundle_version}: the categories of version.json and categories.json differ`,
    )
  }
}

/**
 * Bring the local snapshot up to date with the source.
 *
 * @returns {Promise<{status: 'updated'|'unchanged'|'older', pointer: object,
 *   previous?: object, total?: number}>}
 * @throws {ParseError|SyncError} the pointer is unchanged and no staging
 *   directory is left behind
 */
async function sync(options) {
  const o = normalize(options)
  await fsp.mkdir(path.join(o.root, SNAPSHOTS), { recursive: true })
  await cleanStaging(o.root)

  // 1. read and check the index only
  const source = o.localDir
    ? { dir: o.localDir }
    : { index: o.indexUrl, ...(o.filesUrl ? { files: o.filesUrl } : {}) }
  const { version } = await openBundle(source, { timeoutMs: o.timeoutMs })

  // 2. compare with the local snapshot
  const local = readPointer(o.root)
  if (local) {
    const order = compareVersions(version, local)
    if (order === 0) return { status: 'unchanged', pointer: local }
    if (order < 0) {
      o.logger.warn(
        `[sentences] the source offers ${version.bundle_version} (${version.updated_at}), older than the local ${local.bundle_version} (${local.updated_at}); keeping the local one`,
      )
      return { status: 'older', pointer: local }
    }
  }
  checkIntegrity(version, o)

  // 3. download once, 4. verify the bytes on disk, 5. commit
  const staging = await fsp.mkdtemp(
    path.join(o.root, `${STAGING}${process.pid}-`),
  )
  try {
    await fsp.writeFile(
      path.join(staging, 'version.json'),
      JSON.stringify(version, null, 2),
    )
    await mirror(version, staging, o)
    const staged = await readBundle({ dir: staging }, o)
    checkContent(staged, o)

    const name = snapshotName(version)
    const target = path.join(o.root, SNAPSHOTS, name)
    // left over from a sync whose pointer write was lost
    await fsp.rm(target, { recursive: true, force: true })
    await fsp.rename(staging, target)
    const pointer = pointerFor(name, version)
    await writePointer(o.root, pointer)
    await gc(o.root, o.retain, pointer)
    return {
      status: 'updated',
      pointer,
      previous: local,
      total: staged.index.total,
    }
  } finally {
    await fsp.rm(staging, { recursive: true, force: true })
  }
}

// ---------------------------------------------------------------------------
// Startup (Q26)

/**
 * A snapshot the service can start from: the current one if it reads to
 * EOF, else the newest other snapshot that does (the pointer is rewritten
 * to it). Null when there is none.
 */
async function resolveStartup(options) {
  const o = normalize(options)
  const pointer = readPointer(o.root)
  const dirs = [pointer?.dir, ...listSnapshots(o.root).map((s) => s.dir)]
  for (const dir of new Set(dirs.filter(Boolean))) {
    try {
      const staged = await readBundle({ dir: path.join(o.root, dir) }, o)
      checkContent(staged, o)
      checkIntegrity(staged.version, o)
      if (dir === pointer?.dir) return pointer
      const fallback = pointerFor(
        dir.slice(SNAPSHOTS.length + 1),
        staged.version,
      )
      await writePointer(o.root, fallback)
      o.logger.warn(`[sentences] falling back to the snapshot ${dir}`)
      return fallback
    } catch (err) {
      o.logger.error(
        `[sentences] snapshot ${dir} is unusable: ${err.code ?? err.message}`,
      )
    }
  }
  return null
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

/**
 * Start from a local snapshot when there is one; otherwise sync, retrying
 * `startupRetries` times with exponential backoff. Throws when there is
 * nothing to serve.
 */
async function prepareStartup(options) {
  const o = normalize(options)
  const ready = await resolveStartup(o)
  if (ready) return { pointer: ready, synced: false }
  for (let attempt = 1; ; attempt++) {
    try {
      const { pointer } = await sync(o)
      return { pointer, synced: true }
    } catch (err) {
      if (attempt >= o.startupRetries) throw err
      const wait = o.startupDelayMs * 2 ** (attempt - 1)
      o.logger.warn(
        `[sentences] startup sync failed (attempt ${attempt}/${
          o.startupRetries
        }): ${err.code ?? ''} ${err.message}; retrying in ${wait}ms`,
      )
      await sleep(wait)
    }
  }
}

module.exports = {
  SyncError,
  sync,
  resolveStartup,
  prepareStartup,
  readPointer,
  writePointer,
  listSnapshots,
  gc,
  cleanStaging,
  compareVersions,
}
