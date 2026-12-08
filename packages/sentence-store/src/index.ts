// @hitokoto/sentence-store: the sentence index, local snapshots, the
// transactional sync and the worker-side loader (doc#79 §5, Q4). Does not
// depend on Koa or on the service's configuration library.
export { IndexBuilder, SentenceIndex } from './sentence-index.ts'
export type {
  Category,
  IndexMeta,
  Integrity,
  Picked,
} from './sentence-index.ts'
export { readBundle, integrityOf } from './read.ts'
export type { ReadOptions, ReadResult } from './read.ts'
export {
  SyncError,
  sync,
  resolveStartup,
  prepareStartup,
  readPointer,
  writePointer,
  listSnapshots,
  gc,
  cleanStaging,
  compareVersions,
} from './snapshot.ts'
export type {
  IntegrityMode,
  Logger,
  Pointer,
  Snapshot,
  SnapshotOptions,
  SyncErrorCode,
  SyncResult,
} from './snapshot.ts'
export { SentenceStore } from './store.ts'
export type { LoadFailed, Loaded, StoreOptions } from './store.ts'
export { DEFAULTS, ConfigError, sentencesConfig } from './config.ts'
export type { SentencesConfig } from './config.ts'
export * as messages from './messages.ts'
