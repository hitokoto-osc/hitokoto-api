import crypto from 'node:crypto'

/** MD5 hex digest of a string, or of the JSON of anything else. */
export function md5(rawData: unknown): string {
  const text = typeof rawData === 'string' ? rawData : JSON.stringify(rawData)
  return crypto.createHash('md5').update(text).digest('hex')
}
