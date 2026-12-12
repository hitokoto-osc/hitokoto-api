import { describe, expect, test } from 'vitest'
import request from 'supertest'

describe('GET /ping', () => {
  test('check response', async () => {
    const response = await request('http://127.0.0.1:8000')
      .get('/ping')
      .set('Accept', 'application/json')
      .expect('Content-Type', /json/)
      .expect(200)
    expect(response.body.status).toBe(200)
    expect(response.body.message).toBe('ok')
  })
})
