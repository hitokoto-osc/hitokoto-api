# Rust rewrite design · Components and sentence snapshots

Decided 2026-12-18 · v2.0.0 `cf5f717` → `rewrite/rust` · [Architecture](../../development/architecture.md) · [Acceptance](tasks.md)

**Publish one complete `index::IndexedSentences` at a time.** One background
writer verifies staged bytes and builds the index before committing the disk
pointer and replacing the in-memory snapshot. Old and new generations coexist
during updates. Measure peak memory and the effect of slow clients.

## Component choices

| Responsibility | Choice and constraint |
| --- | --- |
| HTTP and concurrency | Multithreaded Tokio, tokio-util, Axum, Tower, tower-http and tower-helmet 0.3.0 share listener state. Set headers, request IDs, CORS, compression, parameter errors, 404 and 405 explicitly against Koa. |
| Selection | Contiguous `Box<[Payload]>`, trimmed offsets, smallvec 1.16.6 and injectable `rand` integer draws preserve manifest order and repeated keys. |
| Publication | `ArcSwap<IndexedSentences>` pins data and metadata together. Sync owns disk transactions and ordering. |
| Bundle and version | Pin `hitokoto-bundle-parser` and `hitokoto-bundle-schema` to one revision. Use `semver` for downgrade protection. The API controls mirroring and integrity policy. |
| Encoding | Serde, serde_json, `bytes::Bytes` and encoding_rs produce ordered compact JSON and text. Independent row buffers keep slow clients from retaining the bundle. Test GBK substitutions against v2. |
| Configuration and timing | clap, Serde, yaml_serde 0.10.7, config 0.15.27 without default features and dotenvy 0.15.7. Validate six-field cron, time zones and next deadlines with croner and chrono-tz. The scheduler only signals sync. |
| Statistics | `StatsStore`, redb, a fixed ring, `tokio::sync::watch` and sysinfo. One writer publishes summaries each second and batches durable writes separately. |
| Diagnostics and outbound I/O | snafu 0.9.2, tracing, tracing-subscriber, tracing-appender, rolling-file 0.2.0 and reqwest with rustls. Preserve causes and map stable error codes at boundaries. Sentry remains optional future work. |
| Future extension | Isolate the music connection pool and timeouts. A `CacheStore` backed by bounded LRU or shared redis-rs can serve disposable entries without local files. |

Check [Cargo.lock](../../../Cargo.lock) for resolved versions. Review the
minimum Rust version, five native builds, TLS roots, features and binary sizes.
Follow the [Rust conventions](../../development/rust.md) and
[supervision rules](../../development/architecture.md).

Resolve `-c` or `data/config.yml` before reading configuration.
`yaml_serde` decodes YAML. `dotenvy::from_path_iter` reads only an adjacent
optional `.env` without searching parents or mutating process state.
A custom `Source` builds `Map<String, config::Value>` directly to preserve empty
arrays. Overlay defaults, YAML, `.env`, explicit `-D` and process variables in
that order. Both environment sources use `config::Environment`, `HITOKOTO_`
and `__`. Validate numbers, booleans and host lists by field. Preserve text.
See [migration](../../migration-rust.md) and [legacy JSON installation](../../development/README.md#run-from-a-local-bundle).

### Why ArcSwap

| Option | Read path | Update cost |
| --- | --- | --- |
| **ArcSwap** | Borrow one snapshot with `load()`. | One atomic publication. Old readers finish on the prior version. The last release may pay destruction latency. |
| `RwLock<Arc<IndexedSentences>>` | Clone under a short read lock. | Straightforward benchmark control with reader/writer coordination and reference counts. |
| One index per worker process | Read a private copy. | Process isolation costs repeated builds, memory and staggered visibility. |

Reads dominate whole-bundle replacements in one process. Measure tail latency
during switches and reclamation before drawing performance conclusions.

## Query and response compatibility

```text
Reader A   load V1 → choose a V1 window ───────────────────→ return V1
Writer                verify V2 → install current → store(V2)
Reader B                                             load V2 → return V2
```

### Pin one generation

`SentenceBundle` holds a candidate manifest, local source and metadata.
Drain a category to EOF, require a valid `summary()`, then encode and sort it
in a bounded blocking task before opening the next one. Initialize
`Arc<ArcSwap<IndexedSentences>>` only with a nonempty validated index.
Publish an `Arc<IndexedSentences>`. The immutable index owns bundle and protocol
versions, update time, integrity, display order, total count and query lookup.

Handlers receive a read handle. Call [load](https://docs.rs/arc-swap/latest/arc_swap/struct.ArcSwapAny.html#method.load)
once in a synchronous scope. Extract independent response bytes or a small
status copy and release the guard. Reserve `load_full()` for a snapshot that
must cross an async boundary. Monitor retained generations and destruction
time as the last reader releases each old index.

### Select a row

1. Match the [v2 index](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/sentence-store/src/sentence-index.ts).
   Stable-sort each category by `(length, id)` using the supplied length.
   `offsets[L]` locates the first row of length at least L. Inclusive bounds
   become `[offsets[min], offsets[max+1])` after validating the range and cap
   of 1000. Check that row counts fit `u32`. Empty categories need no offsets.
   Others store `Box<[u32]>` through `min(longest, 1000) + 1` inclusive.
   Legal indices past the table return the row count. Longer rows still count.
2. Discard sort fields. Keep `Box<[Category]>` with `Box<[Payload]>` per
   category. Each row owns separate text and JSON `Bytes`. Tighten the JSON
   buffer via `into_boxed_slice`. Store one-based single-byte category indices
   in `[Option<NonZeroU32>; 256]` and multibyte keys in a `HashMap`.
3. Without `c`, use manifest order. For the default 0–30 interval, precompute
   nonempty category indices and window ends. Look up a single key directly.
   For up to 16 input entries (or manifest categories), keep window slices
   inline in `SmallVec`. Above 16, `count` and then `nth` on the same snapshot.
   This avoids heap allocation for the candidate list. Parsing and responses
   may still allocate.
4. Skip unknown keys and empty windows. Preserve every repeated category.
   Draw uniformly among eligible entries, then uniformly within that window.
   Pooling all rows would overweight larger categories.

### Keep the v2 wire format

[Parameter handling](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/controllers/hitokoto/entry.ts)
preserves ordered duplicate keys and JavaScript `parseInt(String(value))`.
Clamp invalid or negative minima to zero. A maximum must exceed the minimum
and be at most 1000, otherwise reset it to 30. Check for an inverted interval
**after** fallback. Equal inputs of 30 can match length 30. A minimum of 50
and maximum of 10 produce 400. Inverted ranges and no matches have distinct
messages with `status`, `message`, `data: []` and `ts`.

Follow [v2 serialization](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/controllers/hitokoto/_utils.ts)
for JSON, text and JS. Unknown or repeated `encode` falls back to JSON.
Escape the sentence and `select` independently as JSON strings in JS.
`callback=cb` wraps the serialized string with the original leading and trailing
semicolons. [Raw snapshots](../../../tests/fixtures/responses.json)
fix key order, escaping, MIME, charset and whitespace.

## Parser and mirror boundary

The [upstream v2.2.0 parser](https://github.com/hitokoto-osc/sentence-generator/tree/9f3ebc7f39eec9439daf030764a1b74cb10288f3/crates/bundle-parser)
sets `publish = false`. M2 used only `fs`. M3 added HTTP and a direct schema
dependency for `RecordPath` without the generator or database.

```toml
[dependencies]
hitokoto-bundle-parser = { git = "https://github.com/hitokoto-osc/sentence-generator.git", rev = "9f3ebc7f39eec9439daf030764a1b74cb10288f3", default-features = false, features = ["fs", "http"] }
hitokoto-bundle-schema = { git = "https://github.com/hitokoto-osc/sentence-generator.git", rev = "9f3ebc7f39eec9439daf030764a1b74cb10288f3", default-features = false }
```

`SyncService::update_if_changed` returns `Result<Option<StagedBundle>, SyncError>`.
`None` skips work. `Some` owns the candidate and staging cleanup. The coordinator
compares versions, coalesces triggers and keeps serving the prior version on
failure. The parser reads and validates bundles.

1. **Discover.** A nonempty `sentences.local_dir` selects `FsSource` exclusively.
   Otherwise use `HttpSource::try_new` with `index_url` and optional `files_url`
   supporting `{bundle_version}`. Convert an empty URL override to `None`.
   [Bundle::open](https://github.com/hitokoto-osc/sentence-generator/blob/9f3ebc7f39eec9439daf030764a1b74cb10288f3/crates/bundle-parser/src/bundle.rs)
   reads one manifest. Check stable 1.0.x protocol, bundle version, paths and
   duplicate category keys. Clone the source to reuse its private HTTP client.
2. **Compare.** [SemVer precedence](https://docs.rs/semver/latest/semver/struct.Version.html#method.cmp_precedence)
   ignores build metadata. Break ties with `updated_at` in milliseconds.
   Skip an equal healthy copy and warn on older sources. If recovery finds a
   valid pointer but no usable copy, retain its version floor. Allow same-version repair.
3. **Check coverage.** `required` expects SHA-256 and size for the category
   file and every sentence file. `auto` permits absent fields, verifies supplied
   fields and warns on partial coverage. A digest proves agreement with the
   manifest. It does not authenticate that manifest.
4. **Mirror.** Create private `.staging-*` on the data filesystem. Serialize
   the opened `version()` to `version.json`. For every `Location::Record`,
   call [Source::open](https://github.com/hitokoto-osc/sentence-generator/blob/9f3ebc7f39eec9439daf030764a1b74cb10288f3/crates/bundle-parser/src/source/mod.rs)
   with the same bundle version. Write original decompressed bytes exactly
   once. Reject traversal, escaping links, duplicate destinations and manifest
   collisions.
5. **Bound I/O.** Match [v2 limits](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/sentence-store/src/config.ts)
   of 64 MiB per decompressed file and 30 seconds per HTTP request through
   the last chunk. Enforce both while streaming. Separate connect and read
   timeouts cannot enforce the overall deadline. Validate the parser's 16 KiB
   chunks, 64 KiB element limit and 1 MiB index limit against production data.
   The service uses reqwest 0.13.5 with defaults off and `rustls`, `gzip` and
   `stream` enabled. Reuse a client per upstream.
6. **Reopen and build.** Reopen staging with `FsSource`. Read `categories()`
   and drain `sentences(key)` in `version.sentences` order. Abort on any error.
   Require EOF and `summary()` even after a valid first row. Individual
   categories may be empty. Reject an empty bundle. Warn on mismatched key
   sets. Query in manifest order and report categories in `categories.json`
   order. Startup, fallback and update share this validation path.

Use static dispatch for `Source`. Check `Send` at the concrete Tokio task
boundary because the trait gives no general guarantee for returned futures.
Use bounded `spawn_blocking` for sorting and encoding. Drop intermediate data
per category. Stale or cancelled workers cannot write pointers.

## Commit and recovery

Keep the [v2 disk format](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/sentence-store/src/snapshot.ts).
`sentences/current` contains JSON with `dir` such as
`snapshots/1.0.1401-<updated_at>`, plus `bundle_version`, `updated_at`,
`protocol_version`, `integrity` and `committed_at`. Hold the OS exclusive lock
on `sentences/.writer.lock`. The file may remain after the handle closes.
Use separate directories for parallel migration rehearsals.

```text
discover → stage → verify → build immutable candidate
                                         ↓
collect ← ArcSwap.store ← replace current ← install in snapshots/
```

`current` commits restart state. `store` changes what new requests see.

- **Schedule.** One owner handles `sentences.sync_cron` in Asia/Shanghai
  (default `1 */30 * * * *`). Merge overlapping triggers and reread the source
  next round. Build once per candidate without worker IPC, polling or jitter.
- **Commit.** Prepare the index and pointer before the noncancellable section.
  Sync and close staging files. Rename on the same volume. Verify an existing
  same-version directory before reusing identical content. Quarantine corrupt
  remnants and protect the active copy. Sync and close a unique sibling file,
  atomically replace `current` and immediately publish the index.
- **Directory durability.** On Unix sync newly created directory parents up to
  the first existing ancestor. Deduplicate record ancestors and sync deepest
  first through staging. After rename sync `snapshots/` before replacing the
  pointer. Sync the data root after publication and before collection. Windows
  uses file `sync_all` and same-volume renames with no directory sync. Real
  power loss still needs platform testing.
- **Recover.** Verify the pointer path, version and contents. On failure scan
  snapshots newest first and repair the pointer to the first valid copy.
  Only then fetch if needed. `startup_retries` defaults to three total attempts
  with 1 s and 2 s waits, then exit 1. Configure backon with attempts minus
  one retries, doubling from 1 s up to 32 s without jitter. Local offline
  fallback is independent of remote downgrade protection.
- **Collect.** Keep `retain` copies (default two), always protecting the active
  directory. Remove only inactive staging older than one hour. On Windows
  retry install, pointer replacement, reread and deletion for OS errors
  5, 32, 33 and 145 at 20, 40, 80, 160 and 320 ms. Old readers use memory.

| Failure | Immediate result | Recovery |
| --- | --- | --- |
| Disconnect, timeout, limit, unsupported protocol, digest, empty bundle or build error | Discard candidate. Keep memory and pointer. | Record stage and code, retry next round. |
| Full disk, install or pointer replacement failure | Never truncate the old pointer or publish. | Prefer the old pointer and validate remnants. |
| Kill between install and pointer replacement | The old pointer remains valid. | Scan complete directories only if the pointer fails. |
| Kill between replacement and publication | The new directory is complete. | Revalidate and load the committed pointer. |
| Root sync failure after replacement | Warn, serve the new version and skip all cleanup even with `retain=1`. | Retry root sync during a later successful check or restart before cleanup. |
| Collection failure | Warn and continue serving. | Retry and monitor disk space. |

## Compatibility decisions

| Decision | Contract and trade-off |
| --- | --- |
| D1 · Workers | `workers=0` selects threads automatically. Positive values set Tokio workers. `primary` and `shared` use the same single process. Reject `reuseport` as the standalone v2 executable does. Validate and warn on ineffective `reload_jitter_ms`. Linux Node parity would require platform sockets and tests. |
| D2 · Shared disk | One writer per directory. External pointer replacement would require polling, cross-process locking and coordinated cleanup. |
| D3 · Music cache | Defer `/nm/*`. Future bounded memory fallback would replace [v2's repeated-error exit](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/utils/cache.ts). Discard fallback entries on Redis recovery. Accept cold starts, temporary divergence and extra upstream traffic. Consider compressed snapshots only if measured load justifies them. |
| D4 · Memory | Report process RSS as numeric MiB in `server_status.memory.usage`. Rebaseline alerts because v2 summed Node memory fields. |
| D5 · History | Use observed counts, zero for uncovered buckets and opt-in coverage. Keep legacy `null` behavior in comparison tests. |
| D6 · Durability | Respond after in-memory accumulation. Batch into local redb every ten seconds by default and flush on normal exit. A crash can lose more than ten seconds on a failing disk. Surviving disk loss requires replicated storage. |

See [storage measurements and window semantics](storage.md) for the independent
recovery contracts of snapshots, statistics and disposable caches.
