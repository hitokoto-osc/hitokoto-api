// The JSON response of / is a sentence of the bundle: it must match the
// bundle's own schema (doc#79 Q7).
import { describe, expect, test } from 'vitest'
import request from 'supertest'
import { schema } from '../support/schema.mjs'

const validSentence = schema('sentence')
const api = () => request('http://127.0.0.1:8000')

describe('GET /?encode=json matches sentence.schema.json', () => {
  test.each([
    '/',
    '/?encode=json',
    '/?c=k',
    '/?c=e',
    '/?c=f',
    '/?min_length=50&max_length=100',
  ])('%s', async (path) => {
    const res = await api().get(path).expect(200)
    const ok = validSentence(res.body)
    expect(validSentence.errors ?? []).toEqual([])
    expect(ok).toBe(true)
  })
})
