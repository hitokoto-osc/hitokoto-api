// IPC messages about sentences (doc#79 §5.6). Each is `{ key, data }`.

/**
 * cron child → primary → every worker: a new snapshot was committed.
 * data: the pointer ({ dir, bundle_version, updated_at, ... })
 */
export const UPDATED = 'sentencesUpdated'

/**
 * worker → primary: the worker now serves that snapshot.
 * data: { dir, bundle_version, total, ms }
 */
export const LOADED = 'sentencesLoaded'

/**
 * worker → primary: loading failed; the worker keeps its old index.
 * data: { dir, code, message }
 */
export const LOAD_FAILED = 'sentencesLoadFailed'
