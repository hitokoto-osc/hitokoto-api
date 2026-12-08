'use strict'
// Read a sentence bundle with @hitokoto/bundle-parser and build the index
// (doc#79 §5.3 step 5, §5.6). The cron child uses it to verify a staged
// snapshot, the primary to check a snapshot at startup, and each worker to
// load the snapshot it serves: one code path for all three (Q24).
const { openBundle } = require('@hitokoto/bundle-parser')
const { IndexBuilder } = require('./index')

const BATCH = 256

/**
 * How much of the bundle is covered by digests: 'sha256' when every record
 * (categories and sentences) has sha256 and size, 'none' when none has,
 * 'partial' otherwise.
 */
function integrityOf(version) {
  const records = [version.categories, ...version.sentences]
  const covered = records.filter((r) => r.sha256 != null && r.size != null)
  if (covered.length === records.length) return 'sha256'
  return covered.length === 0 ? 'none' : 'partial'
}

/**
 * Read a whole bundle to EOF (every digest is checked at EOF) and build the
 * index. Throws the parser's ParseError on any problem.
 *
 * @param {{dir: string} | {index: string, files?: string}} source
 * @param {object} [options]
 * @param {number} [options.timeoutMs]
 * @param {() => Promise<void>} [options.pause] awaited after each category,
 *   so a worker keeps serving requests while it builds the next index
 */
async function readBundle(source, { timeoutMs, pause } = {}) {
  const bundle = await openBundle(source, timeoutMs ? { timeoutMs } : {})
  const { version } = bundle
  const categories = await bundle.categories()
  const builder = new IndexBuilder()
  for (const record of version.sentences) {
    builder.category(record.key)
    for await (const rows of bundle.sentences(record.key, { batch: BATCH })) {
      for (const sentence of rows) builder.add(record.key, sentence)
    }
    if (pause) await pause()
  }
  const index = builder.finish({
    bundle_version: version.bundle_version,
    protocol_version: version.protocol_version,
    updated_at: version.updated_at,
    integrity: integrityOf(version),
    // /status lists the categories of categories.json, as before
    categories: categories.map((c) => c.key),
  })
  return { version, categories, index }
}

module.exports = { readBundle, integrityOf }
