// `sentences.*` configuration (doc#79 §5.1).
import path from 'node:path'
import type { IntegrityMode } from './snapshot.ts'

export const DEFAULTS = {
  // fresh index (GitHub Pages, max-age=600)
  index_url: 'https://sentences-bundle.hitokoto.cn/version.json',
  // files pinned to the index's bundle_version (immutable on jsDelivr)
  files_url:
    'https://cdn.jsdelivr.net/gh/hitokoto-osc/sentences-bundle@v{bundle_version}/',
  // non-empty: import from this local bundle checkout, no network
  local_dir: '',
  // required: reject bundles without sha256/size (protocol 1.0.0);
  // auto: check them when present
  integrity: 'required',
  retain: 2, // snapshots kept on disk (current + previous)
  timeout_ms: 30000, // per request
  max_file_bytes: 64 * 1024 * 1024, // per mirrored file
  startup_retries: 3, // sync attempts at startup when there is no snapshot
  reload_jitter_ms: 1000, // max random delay before a worker reloads
  sync_cron: '1 */30 * * * *', // when the cron child checks for a new bundle
}

export class ConfigError extends Error {
  readonly code = 'ConfigError'

  constructor(key: string, message: string) {
    super(`config sentences.${key}: ${message}`)
    this.name = 'ConfigError'
  }
}

function httpURL(key: string, value: unknown, { optional = false } = {}) {
  if (optional && value === '') return ''
  let url: URL
  try {
    url = new URL(String(value).replaceAll('{bundle_version}', '0.0.0'))
  } catch {
    throw new ConfigError(key, `not a URL: ${value}`)
  }
  if (!['http:', 'https:'].includes(url.protocol)) {
    throw new ConfigError(key, `must be an http(s) URL: ${value}`)
  }
  if (url.username || url.password) {
    throw new ConfigError(key, 'must not contain credentials')
  }
  return String(value)
}

function integer(
  key: string,
  value: unknown,
  min: number,
  max = Number.MAX_SAFE_INTEGER,
) {
  const n = Number(value)
  if (!Number.isSafeInteger(n) || n < min || n > max) {
    throw new ConfigError(key, `must be an integer in [${min}, ${max}]`)
  }
  return n
}

export interface SentencesConfig {
  root: string
  indexUrl: string
  filesUrl: string
  localDir: string
  integrity: IntegrityMode
  retain: number
  timeoutMs: number
  maxFileBytes: number
  startupRetries: number
  reloadJitterMs: number
}

/**
 * Read and check `sentences.*` through an nconf-like `get`, e.g.
 * `(k) => nconf.get(k)`, returning the options of snapshot.ts and
 * store.ts. Throws ConfigError.
 */
export function sentencesConfig(
  get: (key: string) => unknown,
  dataDir: string,
): SentencesConfig {
  const value = (key: keyof typeof DEFAULTS): unknown =>
    get(`sentences:${key}`) ?? DEFAULTS[key]
  const integrity = value('integrity')
  if (integrity !== 'auto' && integrity !== 'required') {
    throw new ConfigError('integrity', `must be "auto" or "required"`)
  }
  const localDir = String(value('local_dir') ?? '')
  return {
    root: path.join(dataDir, 'sentences'),
    indexUrl: localDir ? '' : httpURL('index_url', value('index_url')),
    filesUrl: localDir
      ? ''
      : httpURL('files_url', value('files_url'), { optional: true }),
    localDir: localDir ? path.resolve(localDir) : '',
    integrity,
    retain: integer('retain', value('retain'), 1),
    // AbortSignal.timeout takes a 32-bit interval
    timeoutMs: integer('timeout_ms', value('timeout_ms'), 1, 0x7fffffff),
    maxFileBytes: integer('max_file_bytes', value('max_file_bytes'), 1),
    startupRetries: integer('startup_retries', value('startup_retries'), 1),
    reloadJitterMs: integer('reload_jitter_ms', value('reload_jitter_ms'), 0),
  }
}
