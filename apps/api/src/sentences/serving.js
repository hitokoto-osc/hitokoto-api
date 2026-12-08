'use strict'
// The SentenceStore this worker process serves from (set at worker start).
let store = null

module.exports = {
  set(value) {
    store = value
  },
  get() {
    return store
  },
  /** The current index; take it once per request. */
  index() {
    return store?.index ?? null
  },
}
