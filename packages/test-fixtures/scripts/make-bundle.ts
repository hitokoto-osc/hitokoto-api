// Builds the fixed sentence bundles used by the tests from a real bundle
// release (written for sentences-bundle v1.0.1400):
//
//   pnpm -F @hitokoto/test-fixtures make <path to sentences-bundle checkout>
//
// The selection is deterministic: the same source always gives the same
// bytes. Output (replaced on every run) goes to bundle/:
//   v1.0.0/  protocol 1.0.0 (no digests), bundle_version = source version
//   v1.0.1/  same sentences, protocol 1.0.1 with sha256 + size per record,
//            bundle_version = source version + 1 patch
//   bad/*/   broken bundles, each expected to fail the parser with one code
// See bundle/README.md for what each category covers.
import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

const OUT = path.join(import.meta.dirname, '../bundle')

interface Sentence {
  id: number
  uuid: string
  hitokoto: string
  type: string
  from: string
  from_who: string | null
  creator: string
  creator_uid: number
  reviewer: number
  commit_from: string
  created_at: string
  length: number
}

interface FileRecord {
  path: string
  timestamp: number
  sha256?: string
  size?: number
}

interface VersionFile {
  protocol_version: string
  bundle_version: string
  updated_at: number
  categories: FileRecord
  sentences: Array<FileRecord & { key: string; name: string; id: number }>
}

type Files = Record<string, string>
type Pick = (rows: Sentence[]) => Sentence | undefined

// The generator writes JSON with Go's encoder: two-space indent, no trailing
// newline, and <, >, &, U+2028, U+2029 escaped as \uXXXX. Re-encoding every
// file of v1.0.1400 this way gives the original bytes back.
const GO_ESCAPED = new RegExp(
  '[<>&' + String.fromCharCode(0x2028, 0x2029) + ']',
  'g',
)
function goJSON(value: unknown): string {
  return JSON.stringify(value, null, 2).replace(
    GO_ESCAPED,
    (c) => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0'),
  )
}

const codePoints = (s: string) => [...s].length

function readJSON<T>(file: string): T {
  return JSON.parse(fs.readFileSync(file, 'utf8')) as T
}

function synthetic(id: number, type: string, hitokoto: string): Sentence {
  return {
    id,
    uuid: `00000000-0000-4000-8000-${String(id).padStart(12, '0')}`,
    hitokoto,
    type,
    from: 'hitokoto-api test fixture',
    from_who: null,
    creator: 'fixture',
    creator_uid: 0,
    reviewer: 0,
    commit_from: 'fixture',
    created_at: '1796654643',
    length: codePoints(hitokoto),
  }
}

// What each category keeps, on top of its first 3 sentences (by id) with
// length <= 25. `k` keeps exactly one sentence; `l` is emptied in v1.0.1.
const pickFirst =
  (pred: (s: Sentence) => boolean): Pick =>
  (rows) =>
    rows.find(pred)
const byId = (id: number) => pickFirst((s) => s.id === id)
const byLength = (min: number, max: number) =>
  pickFirst((s) => s.length >= min && s.length <= max)
const EXTRAS: Record<string, Pick[]> = {
  a: [byLength(38, 38), byLength(60, 70), byId(4634)], // 4634: "<A-RCV>"
  b: [byLength(45, 45)], // range [.., 45] but nothing in [35, 40]
  c: [
    byLength(36, 37),
    byLength(75, 90),
    (rows) => rows.reduce((m, s) => (s.length > m.length ? s : m)),
    byId(699), // "&"
  ],
  d: [byLength(30, 30)],
  e: [() => synthetic(990001, 'e', '烟花 🎆 与 emoji 😀 的测试句子')],
  f: [
    () =>
      synthetic(
        990002,
        'f',
        'line' + String.fromCharCode(0x2028) + 'separator 行分隔符',
      ),
  ],
  g: [byId(4507)], // "ypy&zyd&ym&ygy"
}
const ONLY_ONE = new Set(['k'])
// Emptied in v1.0.1 only: the 1.x sync rejects an empty category, so the
// bundle the current service syncs from (v1.0.0) keeps it filled.
const EMPTY_IN_V101 = 'l'

function selectSentences(key: string, rows: Sentence[]): Sentence[] {
  rows = [...rows].sort((x, y) => x.id - y.id)
  const short = rows.filter((s) => s.length <= 25)
  const picked = short.slice(0, ONLY_ONE.has(key) ? 1 : 3)
  for (const pick of EXTRAS[key] || []) {
    const s = pick(rows)
    if (!s) throw new Error(`category ${key}: an extra sentence is missing`)
    if (!picked.includes(s)) picked.push(s)
  }
  // ascending length, ties by id: a stable order
  return picked.sort((x, y) => x.length - y.length || x.id - y.id)
}

function writeBundle(dir: string, files: Files) {
  fs.rmSync(dir, { recursive: true, force: true })
  for (const [rel, text] of Object.entries(files)) {
    const file = path.join(dir, rel)
    fs.mkdirSync(path.dirname(file), { recursive: true })
    fs.writeFileSync(file, text)
  }
}

const digest = (text: string) => ({
  sha256: crypto.createHash('sha256').update(text).digest('base64'),
  size: Buffer.byteLength(text),
})

function main() {
  const src = process.argv[2]
  if (!src) {
    console.error('usage: make-bundle.ts <sentences-bundle dir>')
    process.exit(2)
  }
  const version = readJSON<VersionFile>(path.join(src, 'version.json'))
  const categoriesText = fs.readFileSync(
    path.join(src, 'categories.json'),
    'utf8',
  )

  const files: Files = { 'categories.json': categoriesText }
  for (const record of version.sentences) {
    const rows = readJSON<Sentence[]>(path.join(src, record.path))
    files[record.path.replace(/^\.\//, '')] = goJSON(
      selectSentences(record.key, rows),
    )
  }

  // protocol 1.0.0
  const v100 = goJSON(version)
  writeBundle(path.join(OUT, 'v1.0.0'), { 'version.json': v100, ...files })

  // protocol 1.0.1: one patch version later, category l emptied (with a
  // newer timestamp), digests on every record
  const files101: Files = {
    ...files,
    [`sentences/${EMPTY_IN_V101}.json`]: goJSON([]),
  }
  const [major, minor, patch] = version.bundle_version.split('.').map(Number)
  const v101: VersionFile = {
    ...version,
    protocol_version: '1.0.1',
    bundle_version: `${major}.${minor}.${patch + 1}`,
    updated_at: version.updated_at + 1000,
    categories: {
      ...version.categories,
      ...digest(files101['categories.json']),
    },
    sentences: version.sentences.map((r) => ({
      ...r,
      ...(r.key === EMPTY_IN_V101 ? { timestamp: r.timestamp + 1000 } : {}),
      ...digest(files101[r.path.replace(/^\.\//, '')]),
    })),
  }
  const v101Files = { 'version.json': goJSON(v101), ...files101 }
  writeBundle(path.join(OUT, 'v1.0.1'), v101Files)

  // broken bundles
  const a = files['sentences/a.json']
  const bad: Record<string, Files> = {
    // same size, different bytes (creator_uid 0 -> 1 in the first sentence)
    'integrity-mismatch': {
      ...v101Files,
      'sentences/a.json': a.replace('"creator_uid": 0', '"creator_uid": 1'),
    },
    // valid JSON with one extra byte
    'size-mismatch': { ...v101Files, 'sentences/a.json': a + '\n' },
    'unsupported-protocol': {
      ...files,
      'version.json': goJSON({ ...version, protocol_version: '1.1.0' }),
    },
    'invalid-record-path': {
      ...files,
      'version.json': goJSON({
        ...version,
        sentences: version.sentences.map((r) =>
          r.key === 'a' ? { ...r, path: '../sentences/a.json' } : r,
        ),
      }),
    },
    'type-mismatch': {
      ...files,
      'version.json': v100,
      'sentences/a.json': a.replace('"type": "a"', '"type": "b"'),
    },
    truncated: {
      ...files,
      'version.json': v100,
      'sentences/a.json': a.slice(0, Math.floor(a.length / 2)),
    },
  }
  fs.rmSync(path.join(OUT, 'bad'), { recursive: true, force: true })
  for (const [name, bundle] of Object.entries(bad)) {
    if (Object.values(bundle).some((t) => typeof t !== 'string')) {
      throw new Error(`bad/${name}: not all files are strings`)
    }
    writeBundle(path.join(OUT, 'bad', name), bundle)
  }

  const count = (bundle: Files) =>
    version.sentences.reduce(
      (n, r) =>
        n +
        (JSON.parse(bundle[r.path.replace(/^\.\//, '')]) as unknown[]).length,
      0,
    )
  console.log(
    `wrote ${OUT}: v${version.bundle_version} (1.0.0, ${count(
      files,
    )} sentences), v${v101.bundle_version} (1.0.1, ${count(
      files101,
    )} sentences), ${Object.keys(bad).length} broken bundles`,
  )
}

main()
