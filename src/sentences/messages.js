'use strict'
// IPC messages about sentences (doc#79 §5.6). Each is `{ key, data }`.

module.exports = {
  /**
   * cron child → primary → every worker: a new snapshot was committed.
   * data: the pointer ({ dir, bundle_version, updated_at, ... })
   */
  UPDATED: 'sentencesUpdated',
  /**
   * worker → primary: the worker now serves that snapshot.
   * data: { dir, bundle_version, total, ms }
   */
  LOADED: 'sentencesLoaded',
  /**
   * worker → primary: loading failed; the worker keeps its old index.
   * data: { dir, code, message }
   */
  LOAD_FAILED: 'sentencesLoadFailed',
}
