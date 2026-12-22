# Storage research · Caches, counters and rolling windows

2026-12-18 · [Decisions D3, D5 and D6](design.md#compatibility-decisions) · [Architecture](../../development/architecture.md) · [Acceptance](tasks.md)

**Keep request history independent of disposable cache entries.** Version 3.0.0
batches local redb commits every ten seconds by default. Responses can precede
those commits. Guaranteeing a durable count for every released response would
require waiting for storage before sending headers, increasing latency and
making service availability depend on storage.

## Writers and shutdown

M2 counted responses in process-local atomics and lost totals on restart.
M3 gave the synchronizer exclusive control of `current` and the ArcSwap
index. Switching sentence generations leaves statistics alone.

In M4 one aggregator publishes a read-only summary each second. A separate
blocking thread commits to redb. A `JoinSet` supervises long-lived async tasks
and the writer reports its exit to the supervisor. Stop accepting requests
and scheduling work, protect active commits, drain HTTP and then close counter
input. Merge the remaining deltas, flush, join the writer and flush logs last.
Retain the first error.

## Cache and storage contracts

The [v2 primary](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/http/primary.ts) saves ordinary totals
to `requests.json`. Only migration reads `cache:requests` and
`cache:requests:hosts` via `Cache.get`. The [v2 counter](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/requests/counter.ts)
keeps its ring in memory. Rust keeps a one-time importer. Eviction, TTL and
cache resets cannot erase live counters.

| Boundary | Conceptual operations | Failure contract |
| --- | --- | --- |
| Future `netease::CacheStore` | `get(key, now)`, `put(key, entry)` and `remove(key)` through memory or Redis | Distinguish a miss from a backend failure. Writes may be dropped and entries rebuilt. |
| `requests::StatsStore` | Load an instance checkpoint, commit a batch and verify uncertain outcomes | Distinguish empty, corrupt, inaccessible and uncertain states. Fence stale writers. Acknowledgment covers the selected durability boundary. |

### Disposable cache · D3

The music extension remains deferred. The proposed default is a bounded local
LRU, with optional Redis for shared workloads.

- Follow the [v2 memory store](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/utils/memoryStore.ts)
  limits of 1000 entries and 32 MiB, counting keys and values. Skip oversized
  entries, check absolute expiry on read, sweep in bounded batches and evict
  least recently used entries. Coalesce concurrent misses per key and cap
  upstream concurrency. Preserve [normalization](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/cache.ts),
  the `cache:` prefix, TTL in seconds and `nocache` bypassing reads while
  allowing successful writes.
- When configured, use shared Redis directly. Fall back on the first timeout.
  After three consecutive failures, pause ordinary Redis calls and probe with
  exponential backoff and jitter. After two successful read/write probes,
  resume shared caching and clear fallback entries. Fence late writes by
  generation. Never replay stale data into Redis.
- Reconsider periodic compressed snapshots only if cold-start traffic exceeds
  budget. Limit output bytes, decoded bytes and entry count. Save reconstructible
  hot entries with a format version, checksum and original expiry. Use one
  writer and same-volume replacement with space for both copies. Discard
  corrupt, excessive or expired data. The initial design refreshes on demand.
- Revisit per-entry redb or fjall persistence only for a working set too large
  for memory that requires disk random access. It adds expiry indices,
  eviction, transactions, compaction and disk-space monitoring.

### Commit boundary · D6

| Policy | When a response can leave | Recoverable after interruption |
| --- | --- | --- |
| **Periodic (selected)** | After memory accumulation. A healthy ten-second cadence yields about 8,640 batches per day. | Through the last successful commit. Slow or failed writes can lose more than one interval. |
| Strict local (alternative) | After synchronous local group commit, before handing headers to the network. | Released responses survive a process restart if the volume survives and the filesystem and device honor sync. |
| Strict replicated (alternative) | After synchronous replica acknowledgment. | The configured replica failure set. Wait or reject without enough replicas. Asynchronous replication can lose the tail. |

Count ordinary responses, handled 4xx and 5xx, and `/status` itself.
Read the previous summary before counting that status request. Normal shutdown
adds a final flush.

**Atomicity.** Identify each commit by durable instance ID, writer generation
and increasing sequence. Atomically write totals, configured hosts, coverage,
changed second buckets, evictions and a batch digest. Check absolute timestamps
inside reused slots. Allow one unresolved batch. Identical replay returns the
original acknowledgment. Reject conflicting or skipped sequences. Reopen and
compare the last sequence and digest before retrying an uncertain batch.

**Recovery.** Prefer the valid store for this instance. On first creation,
try `requests.json` before legacy Redis and record the source transactionally.
Expose pending history during an outage. Preserve the original on corruption,
version conflict or writer contention and refuse readiness. Stop writes before
exporting `all`, `hosts` and `saved_at`. On re-upgrade import fresh v2 totals
as a new generation to avoid double counting. See [migration](../../migration-rust.md).

**Strict alternative.** Enqueue each ready response before sending headers.
Bound the queue and batch by count or maximum wait on a dedicated blocking
writer. Neither timer authorizes release. A full queue, storage failure or
acknowledgment timeout withdraws readiness and returns an independent 503 or
closes the connection. Track these rejections separately to avoid recursion.
Never silently downgrade. A disconnect after commit still counts. Client
retries are new requests. This cannot guarantee exactly-once client delivery.

**Multiple instances.** Keep one local volume and status view per instance.
For shared history, a future PostgreSQL adapter could fence generations,
deduplicate by instance and sequence and update totals and buckets within one
transaction. Serialize each instance with unique constraints and a row lock.
Aggregate separately by second with explicit missing-instance coverage.
For host-loss protection use fsync, synchronous standbys and
[synchronous_commit](https://www.postgresql.org/docs/current/runtime-config-wal.html#GUC-SYNCHRONOUS-COMMIT).
Test promotion of sufficiently current replicas. Never share a local database
file across machines.

## Compression, reclamation and the page cache

Measure encoded bytes, reusable or returned space, and resident pages separately.
The versions inspected were redb 5.0.1, fjall 3.1.13 and lsm-tree 3.1.10.

| Question | redb | fjall |
| --- | --- | --- |
| What is compressed? | Copy-on-write B+ tree pages have no transparent block compression. The application can encode values. | The default [policy](https://docs.rs/fjall/latest/fjall/struct.KeyspaceCreateOptions.html#method.data_block_compression_policy) leaves L0, L1 and index blocks uncompressed. Later data levels use LZ4 unless disabled. |
| When does deletion free space? | Pages become reusable after readers release them. Commits may trim a free tail. Interior holes can persist. Balanced moves pages and trims. Maximum also repacks entries. | Tombstones precede background SST compaction. Snapshots and references delay old-table deletion. Logs and both table generations can coexist, especially with little write traffic. |
| What limits compaction? | [compact](https://docs.rs/redb/latest/redb/struct.Database.html#method.compact) needs exclusive mutable access. Transactions, references and savepoints can block it. Measure temporary growth during maintenance. | CPU, I/O, workspace, long snapshots and Windows file handles. Avoid forcing a full merge after every expiry pass. |
| What lives in process? | The default [cache budget](https://docs.rs/redb/latest/redb/struct.Builder.html#method.set_cache_size) is 1 GiB. Start at 4 MiB for counters. Budget transactions, tracking and the allocator separately. The budget neither reserves memory nor caps RSS. | The default [block cache](https://docs.rs/fjall/latest/fjall/struct.DatabaseBuilder.html#method.cache_size) is 32 MiB. Include decompressed blocks, memtables, pinned indices and filters, and merge buffers. |

Both engines use system file caching. Compressed SSTs can need fewer file pages
while the process retains decoded blocks. Logs and merges touch other pages.
[Windows](https://learn.microsoft.com/en-us/windows/win32/fileio/file-caching)
and [Linux](https://www.kernel.org/doc/html/latest/admin-guide/mm/concepts.html)
can reclaim clean pages under pressure. Dirty pages need writeback first.
Cache limits, fsync and compaction cannot force proportional system memory
release. Compare private memory, RSS, file cache, dirty pages, live database
bytes, logical length and allocated disk blocks separately.

Source references include redb [database](https://docs.rs/crate/redb/5.0.1/source/src/db.rs)
and [try_shrink](https://docs.rs/crate/redb/5.0.1/source/src/tree_store/page_store/page_manager.rs),
fjall [level policy](https://docs.rs/crate/fjall/3.1.13/source/src/keyspace/options.rs),
[cache defaults](https://docs.rs/crate/fjall/3.1.13/source/src/db_config.rs) and
[journal preallocation](https://docs.rs/crate/fjall/3.1.13/source/src/journal/writer.rs),
and lsm-tree [decoding](https://docs.rs/crate/lsm-tree/3.1.10/source/src/table/block/mod.rs),
[cache insertion](https://docs.rs/crate/lsm-tree/3.1.10/source/src/table/util.rs)
and [table destruction](https://docs.rs/crate/lsm-tree/3.1.10/source/src/table/inner.rs).

### Windows x64 file experiment

Give each engine 4 MiB of internal cache. Write 1,024 values of 1,024 bytes
each with a four-byte key followed by one repeated byte. Delete 15/16 of the
keys, leaving 64. This deliberately compressible sample illustrates mechanisms.
The redb column measures open-file logical length. The fjall columns measure
`Keyspace::disk_space()` for tables. **The byte counts cannot rank the engines.**

| Stage | redb file | fjall default | fjall data compression off |
| --- | ---: | ---: | ---: |
| First commit and table flush | 2,232,320 | 1,074,306 | 1,074,306 |
| Force first fjall merge | 2,232,320 | 33,938 | 1,074,306 |
| After deletion, before further compaction | 2,232,320 | 40,147 | 1,080,515 |
| redb Balanced and second fjall merge | 147,456 | 2,122 | 67,144 |
| redb Maximum | 106,496 | — | — |

- An active redb read transaction caused `TransactionInProgress`. Compaction
  succeeded after release. Closing changed metadata and length to 126,976 bytes.
- LZ4 on every fjall level yielded 33,938 bytes at first flush. After closing
  with defaults, directory logical lengths totaled 67,116,923 bytes, including
  a preallocated 67,108,864-byte (64 MiB) `0.jnl`. Allocation and residency
  were unmeasured. Hidden test hooks controlled flush and merge timing only.
- Low free space ended a larger trial early. Only the complete small run is
  shown. Real corpus compression, page residency and steady merge peaks remain
  unmeasured.

### Choosing the statistics engine

| Candidate | Durability and operating cost |
| --- | --- |
| **redb** | [Immediate](https://docs.rs/redb/latest/redb/enum.Durability.html) transactions fit a single writer, fixed slots, few hosts and sequential batches. Keep reads short and cache bounded. Measure write amplification and P99. |
| fjall | Atomic batches plus [SyncAll](https://docs.rs/fjall/latest/fjall/enum.PersistMode.html) need log and merge headroom. Buffer alone cannot cover power loss. Compare at equal durability if redb queues exceed budget. |
| SQLite | [WAL](https://www.sqlite.org/wal.html) with `synchronous=FULL` offers SQL and tooling. One host and one writer, long readers can delay checkpoints, and Rust bindings add native dependencies. |

Borrow the single-writer, summary and interface patterns from nyanpasu-tsdb.
The current fixed window needs no extra time-series engine. Revisit compressed
history or downsampling as volume grows. Minute rollups lose second boundaries.

A separate Windows x64 experiment used MSVC, `rustc 1.102.0-nightly (5f4effd57)`,
release mode, thin LTO, one codegen unit and stripped symbols. The baseline
read arguments and printed output. Both database examples created a store,
wrote a short string pair, committed durably and checked the read. redb used
defaults and fjall disabled default LZ4. Sizes exclude data and debug symbols.

| Program | Executable bytes | Increase |
| --- | ---: | ---: |
| Baseline | 134,144 | 0 |
| redb | 1,178,112 | 1,043,968 |
| fjall | 1,428,480 | 1,294,336 |

Both reopened successfully and rejected a second writable handle in process.
After `process::exit` bypassed destructors, only the committed entry survived.
This measures neither power loss nor final service size or throughput. The
experiment covered Windows x64 only. Validate native binaries on the
[five-platform matrix](../../../.github/workflows/rust-preview.yml) and test
cross-process locks, forced termination, disk exhaustion and reclamation.
On Windows release transactions, iterators, stores and backups before
[moving or deleting files](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-deletefilew).
Bound transient retries and never delete a lock to force access.

## Why incomplete v2 windows return null

The [v2 counter](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/src/requests/counter.ts) samples cumulative
`C(t)` each second into `25 × 3600 + 120 = 90,120` timestamped slots.
`C(t) − C(t−W)` lacks a starting point after slot reuse, a missed timestamp,
a late host or a totals-only restart. A special zero for the first host
`day_map` element cannot be generalized.

Restore 1000 at second 0, add one in each of the first seven seconds, sample
every second without further traffic and restart after second 60.

| Second | Total | Measured v2 minute | Observed model |
| --- | ---: | ---: | --- |
| 20 | 1007 | `null` | 7 |
| 59 | 1007 | `null` | 7 |
| 60 | 1007 | 7 | 7 |
| 61 after restart | 1007 | `null` | 6 in (1,61] if the first 60 seconds were saved |

In another trial, start at zero, add ten and sample next at 120 seconds.
v2 backfills second 60 with ten and reports zero for the last minute. The
total survives but the timing is unknowable.

| Approach after seven requests in 20 seconds | Result and limitation |
| --- | --- |
| Require a complete window | `null` until enough history exists. |
| Replace missing output with zero | Loses seven requests. Zeroing the missing baseline instead includes 1000 historical requests. |
| Count since startup | 7, but restarts and interior gaps lose older observations. |
| Extrapolate | About 21. Bursts magnify error and [rate extrapolation](https://prometheus.io/docs/prometheus/latest/querying/functions/#increase) can return fractions. |
| Calendar buckets | Possibly fewer than seven. Sliding windows need partial edges. Proration assumes uniform arrivals. |
| **Persistent seconds and coverage** | 7 with 20/60 seconds observed. Preserves arbitrary second boundaries across restarts at the cost of storage and recovery logic. |

[Filling nulls](https://docs.influxdata.com/influxdb/v2/query-data/flux/fill/)
cannot recreate missing observations.

### Observed windows · D5

1. Bucket global and configured host counts independently. Unix second `s`
   represents `(s−1,s]`. Periodic mode swaps accumulators at sample boundaries.
   Attribute an undated delayed aggregate to the resumed sample and mark the
   gap unknown. Never spread it uniformly. A strict writer would group by
   response readiness and publish after commit. Schedule with monotonic time.
   On clock rollback flag the anomaly and rebase without overwriting old seconds.
2. Store deltas and observation flags. Sum both over `(t−W,t]` using two
   prefix differences and the base preceding the oldest slot. Imported totals
   stay outside windows. Complete coverage matches v2. Seven columns of u64
   deltas for global plus six hosts cost about 4.81 MiB before timestamps,
   coverage, prefix sums and storage overhead.
3. Use 60, 3600 and 86400 seconds for `past_minute`, `past_hour` and `past_day`.
   `day_map[i]` spans `(t−(i+1)×3600,t−i×3600]` for 24 newest-first entries.
   Require `sum(day_map) = past_day`. Only `all.five_minutes_map` has five
   60-second entries. Filter hosts by `LIMITED_HOSTS` and positive traffic.
4. Validate generation, timestamps and checkpoint sequence before rebuilding
   prefixes for the last 90,120 seconds. Retain verifiable buckets through
   restarts. Downtime and uncommitted tails stay unknown. Recover only totals
   beyond retention. A sampled idle second is a known zero. A new or re-added
   host receives coverage only while enabled.
5. Return nonnegative integers including zero for uncovered entries.
   `/status?coverage=1` adds `requests.coverage` mirroring `all` and `hosts`
   with observed seconds per window and chart entry. Default responses keep
   their shape. Monitoring can distinguish 0/60, 20/60 and 60/60 coverage.
6. Keep [legacy assertions](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/test/unit/request-counter.test.mjs)
   for initial gaps, late hosts and backfill. Test observed behavior separately.
   [Routes](../../../tests/test_http.py) check selected
   fields, [snapshots](../../../tests/test_http.py)
   omit `requests` and [restart tests](../../../tests/test_runtime.py)
   emphasize totals. They cannot establish window correctness alone.
