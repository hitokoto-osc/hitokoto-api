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
import fs from 'node:fs'
import fsp from 'node:fs/promises'
import path from 'node:path'
import semver from 'semver'
import { openBundle, ParseError } from '@hitokoto/bundle-parser'
import type { Source, VersionData } from '@hitokoto/bundle-parser'
import { readBundle, integrityOf } from './read.ts'
import type { ReadResult } from './read.ts'
import type { Integrity } from './sentence-index.ts'

const POINTER = 'current'
const SNAPSHOTS = 'snapshots'
const STAGING = '.staging-'
const STAGING_MAX_AGE = 60 * 60 * 1000

// On Windows a virus scanner or the search indexer may hold a file that was
// just written; opening, renaming or removing it then fails for a moment
// with EPERM, EBUSY or EACCES (the errors graceful-fs retries). Without a
// retry, a sync fails on the pointer rename and a sound snapshot is judged
// unusable at startup.
const TRANSIENT = new Set(['EPERM', 'EBUSY', 'EACCES'])
const TRANSIENT_TRIES = 8 // waits of 20, 40 … 1280 ms: about 2.5 s in all

/** Run `fn`, retrying it on Windows while it fails with a transient error. */
export async function retryTransient<T>(
  fn: () => Promise<T>,
  platform: NodeJS.Platform = process.platform,
): Promise<T> {
  for (let attempt = 1; ; attempt++) {
    try {
      return await fn()
    } catch (err) {
      const code = (err as NodeJS.ErrnoException)?.code
      const transient =
        platform === 'win32' && code !== undefined && TRANSIENT.has(code)
      if (!transient || attempt >= TRANSIENT_TRIES) throw err
      await sleep(20 * 2 ** (attempt - 1))
    }
  }
}

function sleep(ms: number) {
  return new Promise<void>((resolve) => setTimeout(resolve, ms))
}

// fs.rm retries EBUSY, EPERM and the like itself, waiting 100 ms longer each time
const RM = { recursive: true, force: true, maxRetries: 5 } as const

export type SyncErrorCode =
  | 'SourceOlder'
  | 'MissingIntegrity'
  | 'EmptyBundle'
  | 'FileTooLarge'
  | 'PathEscape'

/** A sync failure that is not a parser error; `code` is stable. */
export class SyncError extends Error {
  readonly code: SyncErrorCode
  readonly location?: string

  constructor(
    code: SyncErrorCode,
    message: string,
    detail: { location?: string } = {},
  ) {
    super(`${code}: ${message}`)
    this.name = 'SyncError'
    this.code = code
    this.location = detail.location
  }
}

/** What the sync logs: warnings and errors. */
export interface Logger {
  warn(message: string): unknown
  error(message: string): unknown
}

export type IntegrityMode = 'auto' | 'required'

export interface SnapshotOptions {
  /** DATA_DIR/sentences */
  root: string
  indexUrl?: string
  filesUrl?: string
  localDir?: string
  /** Q22: 2.0 accepts only bundles with digests unless this is 'auto' */
  integrity?: IntegrityMode
  retain?: number
  timeoutMs?: number
  maxFileBytes?: number
  startupRetries?: number
  startupDelayMs?: number
  logger?: Logger
}

type Options = Required<SnapshotOptions>

const DEFAULTS: Omit<Options, 'root'> = {
  indexUrl: '',
  filesUrl: '',
  localDir: '',
  integrity: 'required',
  retain: 2,
  timeoutMs: 30000,
  maxFileBytes: 64 * 1024 * 1024,
  startupRetries: 3,
  startupDelayMs: 1000,
  logger: console,
}

function normalize(options: SnapshotOptions): Options {
  const o: Options = { ...DEFAULTS, ...dropUndefined(options) }
  if (!o.root) throw new TypeError('sentences: `root` is required')
  if (!o.localDir && !o.indexUrl) {
    throw new TypeError('sentences: set `index_url` or `local_dir`')
  }
  if (o.integrity !== 'auto' && o.integrity !== 'required') {
    throw new TypeError(
      `sentences.integrity must be "auto" or "required", got "${o.integrity}"`,
    )
  }
  return o
}

function dropUndefined<T extends object>(value: T): T {
  return Object.fromEntries(
    Object.entries(value).filter(([, v]) => v !== undefined),
  ) as T
}

// ---------------------------------------------------------------------------
// Pointer and snapshot directories

/** The `current` file: which snapshot is served. */
export interface Pointer {
  /** snapshots/<name>, relative to the root */
  dir: string
  bundle_version: string
  updated_at: number
  protocol_version?: string
  integrity?: Integrity
  committed_at?: string
}

export interface Snapshot {
  name: string
  dir: string
  bundle_version: string
  updated_at: number
}

type Versioned = Pick<VersionData, 'bundle_version' | 'updated_at'>

const snapshotName = (version: Versioned) =>
  `${version.bundle_version}-${version.updated_at}`

/** Order two {bundle_version, updated_at}: < 0 when a is older than b. */
export function compareVersions(a: Versioned, b: Versioned): number {
  return (
    semver.compare(a.bundle_version, b.bundle_version) ||
    Math.sign(a.updated_at - b.updated_at)
  )
}

/** The pointer, or null when it is missing or not a valid pointer. */
export function readPointer(root: string): Pointer | null {
  let pointer: Partial<Pointer> | null
  try {
    pointer = JSON.parse(fs.readFileSync(path.join(root, POINTER), 'utf8'))
  } catch {
    return null
  }
  const valid =
    pointer != null &&
    typeof pointer.dir === 'string' &&
    /^snapshots\/[^/\\]+$/.test(pointer.dir) &&
    !pointer.dir.endsWith('/..') &&
    semver.valid(pointer.bundle_version) != null &&
    Number.isSafeInteger(pointer.updated_at)
  return valid ? (pointer as Pointer) : null
}

export async function writePointer(
  root: string,
  pointer: Pointer,
): Promise<void> {
  const tmp = path.join(root, POINTER + '.tmp')
  const file = await fsp.open(tmp, 'w')
  try {
    await file.writeFile(JSON.stringify(pointer, null, 2))
    await file.sync()
  } finally {
    await file.close()
  }
  await retryTransient(() => fsp.rename(tmp, path.join(root, POINTER)))
}

function pointerFor(name: string, version: VersionData): Pointer {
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
export function listSnapshots(root: string): Snapshot[] {
  let names: string[]
  try {
    names = fs.readdirSync(path.join(root, SNAPSHOTS))
  } catch {
    return []
  }
  const snapshots: Snapshot[] = []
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
export async function gc(
  root: string,
  retain: number,
  current: Pointer | null = readPointer(root),
): Promise<string[]> {
  const removed: string[] = []
  const snapshots = listSnapshots(root)
  for (const [i, snapshot] of snapshots.entries()) {
    if (i < retain || snapshot.dir === current?.dir) continue
    await fsp.rm(path.join(root, snapshot.dir), RM)
    removed.push(snapshot.dir)
  }
  return removed
}

/** Remove staging directories left by a sync that died over an hour ago. */
export async function cleanStaging(
  root: string,
  maxAge = STAGING_MAX_AGE,
): Promise<void> {
  let names: string[]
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
      await fsp.rm(dir, RM)
    }
  }
}

// ---------------------------------------------------------------------------
// Mirroring the files of one bundle version (Q23)

// The record path as path segments; the parser has already rejected empty,
// `.`, `..` and `:`/`\` segments when it read the index.
const segments = (recordPath: string) =>
  (recordPath.startsWith('./') ? recordPath.slice(2) : recordPath).split('/')

/** Base URL of the files, built the way the parser builds it. */
function filesBase(o: Options, version: VersionData): URL {
  const base = o.filesUrl
    ? new URL(o.filesUrl.replaceAll('{bundle_version}', version.bundle_version))
    : new URL('./', o.indexUrl)
  if (!base.pathname.endsWith('/')) base.pathname += '/'
  return base
}

function fileURL(base: URL, parts: string[]): URL {
  const url = new URL(base)
  url.pathname += parts.map(encodeURIComponent).join('/')
  return url
}

const label = (url: URL) => {
  const safe = new URL(url)
  safe.search = ''
  safe.hash = ''
  return safe.href
}

async function download(url: URL, target: string, o: Options): Promise<void> {
  const location = label(url)
  let response: Response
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
    if ((err as NodeJS.ErrnoException)?.syscall) {
      throw new ParseError('Io', { location: target })
    }
    throw new ParseError('Http', { location })
  } finally {
    await file.close()
  }
}

async function copy(source: string, target: string, o: Options) {
  let size: number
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

async function mirror(version: VersionData, staging: string, o: Options) {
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

type Checks = Pick<Options, 'integrity' | 'logger'>

function checkIntegrity(version: VersionData, o: Checks) {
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

export function checkSnapshot(result: ReadResult, o: Checks) {
  checkIntegrity(result.version, o)
  checkContent(result, o)
}

function checkContent({ version, categories, index }: ReadResult, o: Checks) {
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

export type SyncResult =
  | { status: 'unchanged' | 'older'; pointer: Pointer }
  | {
      status: 'updated'
      pointer: Pointer
      previous: Pointer | null
      total: number
    }

/**
 * Bring the local snapshot up to date with the source.
 *
 * Throws ParseError or SyncError; then the pointer is unchanged and no
 * staging directory is left behind.
 */
export async function sync(options: SnapshotOptions): Promise<SyncResult> {
  const o = normalize(options)
  return syncFrom(o, readPointer(o.root))
}

// A rejected pointer still sets the rollback floor, but cannot serve requests.
async function syncFrom(
  o: Options,
  local: Pointer | null,
): Promise<SyncResult> {
  await fsp.mkdir(path.join(o.root, SNAPSHOTS), { recursive: true })
  await cleanStaging(o.root)

  // 1. read and check the index only
  const source: Source = o.localDir
    ? { dir: o.localDir }
    : { index: o.indexUrl, ...(o.filesUrl ? { files: o.filesUrl } : {}) }
  const { version } = await openBundle(source, { timeoutMs: o.timeoutMs })

  // 2. compare with the local snapshot
  const floor = local ?? readPointer(o.root)
  if (floor) {
    const order = compareVersions(version, floor)
    if (order < 0 && !local) {
      throw new SyncError(
        'SourceOlder',
        `source ${version.bundle_version} predates unusable snapshot ${floor.bundle_version}`,
      )
    }
    if (local && order === 0) return { status: 'unchanged', pointer: local }
    if (local && order < 0) {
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
  let moved = false
  try {
    await fsp.writeFile(
      path.join(staging, 'version.json'),
      JSON.stringify(version, null, 2),
    )
    await mirror(version, staging, o)
    const staged = await retryTransient(() => readBundle({ dir: staging }, o))
    checkContent(staged, o)

    const name = snapshotName(version)
    const target = path.join(o.root, SNAPSHOTS, name)
    // left over from a sync whose pointer write was lost
    await fsp.rm(target, RM)
    await retryTransient(() => fsp.rename(staging, target))
    const pointer = pointerFor(name, version)
    moved = true
    await writePointer(o.root, pointer)
    try {
      await gc(o.root, o.retain, pointer)
    } catch (err) {
      o.logger.warn(`[sentences] snapshot cleanup failed: ${errorCode(err)}`)
    }
    return {
      status: 'updated',
      pointer,
      previous: local,
      total: staged.index.total,
    }
  } finally {
    if (!moved) await fsp.rm(staging, RM)
  }
}

// ---------------------------------------------------------------------------
// Startup (Q26)

const errorCode = (err: unknown) =>
  (err as { code?: string })?.code ?? (err as Error)?.message

/**
 * A snapshot the service can start from: the current one if it reads to
 * EOF, else the newest other snapshot that does (the pointer is rewritten
 * to it). Null when there is none.
 */
export async function resolveStartup(
  options: SnapshotOptions,
): Promise<Pointer | null> {
  const o = normalize(options)
  const pointer = readPointer(o.root)
  const dirs = [pointer?.dir, ...listSnapshots(o.root).map((s) => s.dir)]
  for (const dir of new Set(dirs.filter((d) => d !== undefined))) {
    try {
      const staged = await retryTransient(() =>
        readBundle({ dir: path.join(o.root, dir) }, o),
      )
      checkSnapshot(staged, o)
      if (pointer && dir === pointer.dir) return pointer
      const fallback = pointerFor(
        dir.slice(SNAPSHOTS.length + 1),
        staged.version,
      )
      await writePointer(o.root, fallback)
      o.logger.warn(`[sentences] falling back to the snapshot ${dir}`)
      return fallback
    } catch (err) {
      o.logger.error(
        `[sentences] snapshot ${dir} is unusable: ${errorCode(err)}`,
      )
    }
  }
  return null
}

/**
 * Start from a local snapshot when there is one; otherwise sync, retrying
 * `startupRetries` times with exponential backoff. Throws when there is
 * nothing to serve.
 */
export async function prepareStartup(
  options: SnapshotOptions,
): Promise<{ pointer: Pointer; synced: boolean }> {
  const o = normalize(options)
  const ready = await resolveStartup(o)
  if (ready) return { pointer: ready, synced: false }
  for (let attempt = 1; ; attempt++) {
    try {
      const { pointer } = await syncFrom(o, null)
      return { pointer, synced: true }
    } catch (err) {
      if (attempt >= o.startupRetries) throw err
      const wait = o.startupDelayMs * 2 ** (attempt - 1)
      o.logger.warn(
        `[sentences] startup sync failed (attempt ${attempt}/${
          o.startupRetries
        }): ${(err as { code?: string }).code ?? ''} ${
          (err as Error).message
        }; retrying in ${wait}ms`,
      )
      await sleep(wait)
    }
  }
}
