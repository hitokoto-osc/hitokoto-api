// Read a sentence bundle with @hitokoto/bundle-parser and build the index
// (doc#79 §5.3 step 5, §5.6). The cron child uses it to verify a staged
// snapshot, the primary to check a snapshot at startup, and each worker to
// load the snapshot it serves: one code path for all three (Q24).
import { openBundle } from '@hitokoto/bundle-parser'
import type { Categories, Source, VersionData } from '@hitokoto/bundle-parser'
import { IndexBuilder } from './sentence-index.ts'
import type { Integrity, SentenceIndex } from './sentence-index.ts'

const BATCH = 256

/**
 * How much of the bundle is covered by digests: 'sha256' when every record
 * (categories and sentences) has sha256 and size, 'none' when none has,
 * 'partial' otherwise.
 */
export function integrityOf(version: VersionData): Integrity {
  const records = [version.categories, ...version.sentences]
  const covered = records.filter((r) => r.sha256 != null && r.size != null)
  if (covered.length === records.length) return 'sha256'
  return covered.length === 0 ? 'none' : 'partial'
}

export interface ReadOptions {
  timeoutMs?: number
  /**
   * awaited after each category, so a worker keeps serving requests while
   * it builds the next index
   */
  pause?: () => Promise<void>
}

export interface ReadResult {
  version: VersionData
  categories: Categories
  index: SentenceIndex
}

/**
 * Read a whole bundle to EOF (every digest is checked at EOF) and build the
 * index. Throws the parser's ParseError on any problem.
 */
export async function readBundle(
  source: Source,
  { timeoutMs, pause }: ReadOptions = {},
): Promise<ReadResult> {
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
