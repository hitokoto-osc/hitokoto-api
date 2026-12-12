// The fixture bundles are what the parser and the schemas say a bundle is,
// and each broken one fails with its own ParseError code.
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { describe, expect, test } from 'vitest'
import { openBundle, ParseError } from '@hitokoto/bundle-parser'
import { schema } from '../support/schema.mjs'

const dir = (name) =>
  fileURLToPath(new URL(`../fixtures/bundle/${name}/`, import.meta.url))
const readJSON = (name, file) =>
  JSON.parse(readFileSync(dir(name) + file, 'utf8'))

async function readAll(name) {
  const bundle = await openBundle({ dir: dir(name) })
  const categories = await bundle.categories()
  let sentences = 0
  for (const record of bundle.version.sentences) {
    for await (const rows of bundle.sentences(record.key, { batch: 256 })) {
      sentences += rows.length
    }
  }
  return { version: bundle.version, categories, sentences }
}

describe.each([
  ['v1.0.0', '1.0.0', '1.0.1400', 46],
  ['v1.0.1', '1.0.1', '1.0.1401', 43],
])('fixture %s', (name, protocol, bundleVersion, total) => {
  test('reads to the end with the parser', async () => {
    const { version, categories, sentences } = await readAll(name)
    expect(version.protocol_version).toBe(protocol)
    expect(version.bundle_version).toBe(bundleVersion)
    expect(categories).toHaveLength(12)
    expect(sentences).toBe(total)
  })

  test('matches the JSON schemas', () => {
    const version = readJSON(name, 'version.json')
    for (const [schemaName, data] of [
      ['version', version],
      ['categories', readJSON(name, 'categories.json')],
      ...version.sentences.map((r) => ['sentences', readJSON(name, r.path)]),
    ]) {
      const validate = schema(schemaName)
      expect(validate(data), JSON.stringify(validate.errors)).toBe(true)
    }
  })
})

describe('broken fixtures', () => {
  test.each([
    ['integrity-mismatch', 'IntegrityMismatch'],
    ['size-mismatch', 'SizeMismatch'],
    ['unsupported-protocol', 'UnsupportedProtocol'],
    ['invalid-record-path', 'InvalidRecordPath'],
    ['type-mismatch', 'TypeMismatch'],
    ['truncated', 'UnexpectedEof'],
  ])('bad/%s fails with %s', async (name, code) => {
    const error = await readAll(`bad/${name}`).then(
      () => null,
      (e) => e,
    )
    expect(error).toBeInstanceOf(ParseError)
    expect(error.code).toBe(code)
  })
})

describe('CommonJS', () => {
  // src/ is CommonJS and will require() the parser (doc#79 Q20)
  test('require() loads the same parser and reads a fixture', async () => {
    const { createRequire } = await import('node:module')
    const require = createRequire(import.meta.url)
    const parser = require('@hitokoto/bundle-parser')
    const bundle = await parser.openBundle({ dir: dir('v1.0.1') })
    expect(bundle.version.bundle_version).toBe('1.0.1401')
  })
})
