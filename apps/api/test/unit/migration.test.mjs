import { readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import yaml from 'js-yaml'
import { expect, test } from 'vitest'

const require = createRequire(import.meta.url)
const nconf = require('nconf')
const { default: Cache } = require('../../src/cache.ts')
const { connectionConfig } = require('../../src/utils/cache.ts')
const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')

test('2.0 examples opt out of Redis and telemetry; a legacy host opts back in on 6379', () => {
  const example = yaml.load(read('../../config.example.yml'))
  expect(example.telemetry).toMatchObject({ error: false, performance: false })
  expect(example.requests).not.toHaveProperty('enabled')
  nconf.overrides(example)
  expect(Cache.redisConfigured()).toBe(false)
  nconf.overrides({ redis: { host: 'redis' } })
  expect(Cache.redisConfigured()).toBe(true)
  expect(connectionConfig()).toMatchObject({ host: 'redis', port: 6379 })
})

test('compose passes a JSON host list, and migration preserves the legacy databases', () => {
  const compose = yaml.load(read('../../../../docker-compose.yml'))
  const api = Object.values(compose.services).find(
    (service) => service.environment?.['requests.hosts'],
  )
  expect(JSON.parse(api.environment['requests.hosts'])).toEqual([
    'v1.hitokoto.cn',
  ])
  const guide = read('../../../../docs/migration-2.0.md')
  expect(guide).not.toMatch(/flushdb|flushall/i)
  expect(guide).toContain('备份')
  expect(guide).toContain('HITOKOTO_NO_UPDATE_CHECK=1')
})
