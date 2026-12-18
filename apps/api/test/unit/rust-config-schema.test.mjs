import { readFileSync } from 'node:fs'
import Ajv from 'ajv'
import yaml from 'js-yaml'
import { expect, test } from 'vitest'

const root = new URL('../../../../crates/hitokoto-api/', import.meta.url)
const read = (name) => readFileSync(new URL(name, root), 'utf8')
const validate = new Ajv({ strict: true }).compile(
  JSON.parse(read('config.schema.json')),
)

test('Rust editor schema accepts the local example and optional overrides', () => {
  const example = read('config.example.yml')
  expect(example.split(/\r?\n/)[0]).toBe(
    '# yaml-language-server: $schema=./config.schema.json',
  )
  expect(validate(yaml.load(example))).toBe(true)
  expect(validate({})).toBe(true)
  expect(
    validate({
      $schema: './config.schema.json',
      server: { port: 0, hosts: ['::1'] },
      sentences: { integrity: 'auto', reload_jitter_ms: null },
      redis: { username: '00123' },
    }),
  ).toBe(true)
})

test('Rust editor schema catches typos, internal fields and invalid values', () => {
  for (const config of [
    { data_dir: '.' },
    { stats_command: 'Export' },
    { server: { host: 'localhost' } },
    { server: { hosts: ['8000'] } },
    { server: { port: 65536 } },
    { server: { accept: 'reuseport' } },
    { sentences: { root: '.' } },
    { sentences: { integrity: 'off' } },
    { sentences: { timeout_ms: 0 } },
    { requests: { save_interval_ms: 2147483648 } },
    { requests: { hosts: [' '] } },
    { redis: { database: -1 } },
    { redis: { username: 123 } },
    { dev: 'false' },
  ])
    expect(validate(config), JSON.stringify(config)).toBe(false)
})
