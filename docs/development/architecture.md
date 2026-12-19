# Architecture and ownership

[Development guide](README.md) · [Snapshot design](../spec/2026-12-18-rust-rewrite/design.md) · [Acceptance evidence](../spec/2026-12-18-rust-rewrite/tasks.md)

One Tokio process serves multiple listeners from one replaceable sentence
index. Queries read memory. Sync and statistics have separate writers, so a
failed update leaves the active index intact and a successful one preserves
request counts. The NetEase extension and its cache are deferred.

## Request path

```text
HTTP → Tower → Axum
                ├─ /        → ordered parameters → snapshot → pick → encode
                ├─ /status  → snapshot + counter summary + system sample
                └─ /ping    → fixed response shape + timestamp

scheduler → sync coordinator → stage → verify → build → commit current → ArcSwap
response  → counter writer   → checkpoint in redb every 10 seconds by default
                             └→ publish a summary every second → /status
```

One `/status` response takes categories, total and update time from the same
snapshot. Counters may reflect the previous sample. For
`GET /?c=a&c=b&c=a&c=c&min_length=35&max_length=40` the fixture has one
38-character match in `a`, none in `b` and one 36-character match in `c`.
The eligible sequence is `[a, a, c]`. The two records therefore have probabilities
2/3 and 1/3. An in-flight reader finishes against its original window even if
a newer version becomes available.

## Where code belongs

The [workspace crate](../../crates/hitokoto-api) produces `hitokoto-api`.
`main.rs` owns startup and exit codes. `lib.rs` exposes assembly and integration
test entry points. Use module visibility to enforce dependencies. Extract a
crate once there is another consumer.

| Module | Responsibility and authority | v2 reference |
| --- | --- | --- |
| `bootstrap`, `config` | Load immutable settings, create the runtime, clients and listeners, supervise tasks and shutdown. | [core](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/core.ts), [prestart](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/prestart.ts) |
| `http` | Parse parameters, route, apply middleware and map responses. Handlers receive read handles and a counting interface. | [routes](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/adapter/routes.ts), [plugins](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/adapter/plugins.ts) |
| `sentence_bundle` | Open staged bundles, drain each category to EOF, verify summaries and convert records. | [store](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/sentence-store/src/store.ts) |
| `index` | Own immutable metadata, categories and length windows. Inject randomness for both draws. | [sentence index](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/sentence-store/src/sentence-index.ts) |
| `snapshot` | `SyncService` holds the directory write lock and publication authority. Recover, compare versions, mirror, commit and collect old files. | [snapshot](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/sentence-store/src/snapshot.ts), [store](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/sentence-store/src/store.ts) |
| `requests`, `http/status.rs` | Own the time ring in one task and define `StatsStore`. Combine summaries and system samples in the handler. | [counter](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/requests/counter.ts), [status](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/controllers/status/entry.ts) |
| `storage` | Implement `StatsStore`, own the stats file and handle group commit, recovery and migration. | [legacy import](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/http/primary.ts) |
| `logging` | Own local log sinks and writer lifetime. | [request ID](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/middlewares/requestId.ts), [tracing](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/tracing.ts) |
| Future `cache` | Implement bounded memory eviction, optional Redis and failover. | [Redis client](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/utils/cache.ts) |
| Future `netease` | Validate upstream responses and define `CacheStore` keys, values and expiry. | [controller](https://github.com/hitokoto-osc/hitokoto-api-node/tree/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/controllers/netease), [cache](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/cache.ts) |

`bootstrap::App` assembles, supervises and shuts down the service.
`snapshot` builds the first index with `SentenceBundle::into_index`.
`index` has no parser, Axum, Tokio or filesystem dependency.
Separate `Router<AppState>` values for quotes, status and health share state
and fallbacks after merging. `FromRef` gives quote handlers a `Reader` and
status handlers read-only snapshot, counter and system views. Health is
stateless. `FromRequestParts` keeps ordered repeated query keys. Handlers
cannot publish snapshots. Only the migration importer reads legacy Redis totals.

## Lifecycle

1. **Configure.** Resolve CLI options and the data directory, then follow
   [configuration precedence](../migration-rust.md#map-environment-variables).
   `config::Environment` strips `HITOKOTO_` and splits on `__`. Convert typed
   values only at the destination field. Validate before installing logging.
   First-run example generation and an embedded favicon remain future work.
2. **Become ready.** Recover a nonempty snapshot. Bind all deduplicated
   `server.hosts` addresses, defaulting to every interface on port 8000.
   One bind failure closes the other listeners and exits with code 1.
   Restore counters and take the first system sample before serving. Black-box
   checks require HTTP 200 from `/`.
3. **Serve.** Each `axum::serve` shares the router state. A `JoinSet` supervises
   listeners and long-lived tasks. Sync and system sampling run in the background.
   Expected sync errors stay in the loop. Bound candidate builds and upstream
   calls. Supervise the counter writer separately to protect commits from the
   HTTP drain timeout.
4. **Stop.** Signals, unexpected task exits and panics share one shutdown path.
   Withdraw readiness, stop scheduling and accepting, notify child
   `CancellationToken`s and protect commits in progress. Allow ten seconds for
   HTTP to drain, then abort remaining listeners. Close counter input, flush,
   join writers and release the log guard last. Preserve the first fatal error
   and exit with code 1. A hard kill relies on disk recovery.

## Readiness and terminal output

Register shutdown signals before the [banner](README.md#startup-banner) can
probe stderr. On Unix, open a separate nonblocking descriptor for the same
foreground terminal, preserve signal handling and restore terminal mode on
scope exit. Read metadata and the optional quote with one `Reader::read`.
Release the snapshot before writing once. Sync records local commit time
between installing the pointer and publishing the index, without changing
the disk format.

After updating [logo.png](../../img/logo.png), run
`cargo run --locked --manifest-path tools/banner-assets/Cargo.toml --target-dir target/banner-assets`.
Review the 16 × 16 stroke corrections and [hash and protocol tests](../../crates/hitokoto-api/src/banner/artwork_tests.rs).
The generator locks image dependencies separately. The service embeds shared
Base64, 128 × 128 Sixel and half-block indices. Kitty sends `a=T` in the first
chunk and splits data at 4096 bytes. Linux CI adds `-- --check` and runs
[pseudoterminal tests](../../tools/test-banner.py) for replies, fallback and
mode restoration. Pixel rendering, fonts and scrolling still need a real terminal.

## HTTP and logging

- `/` accepts all routed methods including POST and HEAD. `/ping` retains
  `status/message/data/ts`. Only development mode registers `/test` and `/crash`.
  Count responses in the outermost `ServiceBuilder` layer, including errors
  and preflight. Strip empty IDs and remove compression negotiation for HEAD.
  `SetRequestIdLayer` with `MakeRequestUuid` fills missing IDs with UUID v4.
  `TraceLayer` records the result and `PropagateRequestIdLayer` echoes the ID.
- Enable ten policies explicitly from `tower-helmet`'s `blank()`. Use
  `SetResponseHeaderLayer`, header constants and `HeaderValue::from_static`
  for CSP ordering and HSTS `includeSubDomains` casing. Keep COEP and Expect-CT off.
- Before CORS, limit JSON and form POST, PUT and PATCH bodies to 10 MiB by both
  declared size and streamed bytes. Return 413 on overflow. Adapt `CorsLayer`
  for 204 preflight, ordinary OPTIONS pass-through, Vary and exposed header
  spelling. Optional compression applies only to `text/plain` from 2048 bytes.
- Console `EnvFilter` defaults to application info, development debug and
  dependency warn. `RUST_LOG` overrides filtering and `json_logging` selects
  JSON over compact formatting. Startup failures reach stderr synchronously.
  File output sends ERROR JSON through a 4096-line nonblocking queue to
  `rolling-file`. Rotate at 5 MiB with nine backups and a fixed current filename.
  Keep the named `WorkerGuard` through runtime shutdown and report dropped lines.
- Log request IDs, route templates, duration and status. For updates record
  stage, old and new versions, count, duration and stable error codes. Exclude
  credentials, raw queries and bodies. Error and performance telemetry default
  off. No transport or version check runs. `HITOKOTO_NO_UPDATE_CHECK` leaves
  sentence updates enabled.

## Statistics and cache boundaries

The counter owner controls sequence numbers, totals and second buckets.
A 90,120-slot ring with prefix sums feeds windows, 24 hourly differences
and five minute differences. Apply `LIMITED_HOSTS`, report observed counts
or zero, and include coverage only with `coverage=1`. Separate `watch`
channels carry counters and system samples. HTTP never queries redb or samples
the system directly.

`StatsStore` uses a 4 MiB cache budget and short recovery reads of at most
512 rows. Each immediate-durability batch commits the checkpoint, origin,
changed buckets and evictions. Coalesce changes during writes. For uncertain
commits, reopen under the exclusive lock and compare instance, generation,
sequence and digest before retrying. Reserve `requests.json` for migration.

The deferred music extension follows v2's `extensions.netease` group switch
(enabled by default in v2). Its planned `CacheStore` preserves TTL and `nocache`,
uses shared Redis when available and falls back to a bounded in-memory LRU.
Cache failures must leave statistics and quotes available.
See the [storage design](../spec/2026-12-18-rust-rewrite/storage.md).
