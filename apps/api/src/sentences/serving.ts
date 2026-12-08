// The SentenceStore this worker process serves from (set at worker start).
import type { SentenceIndex, SentenceStore } from '@hitokoto/sentence-store'

let store: SentenceStore | null = null

export function set(value: SentenceStore): void {
  store = value
}

export function get(): SentenceStore | null {
  return store
}

/** The current index; take it once per request. */
export function index(): SentenceIndex | null {
  return store?.index ?? null
}
