# Rust v3 · Implementation and acceptance

2026-12-18 · [Design](design.md) · [Architecture](../../development/architecture.md)

The v2.0.0 baseline lives in [hitokoto-api-node](https://github.com/hitokoto-osc/hitokoto-api-node). M1 and M2 shared one PR and
review preceded M3. Record the commit, fixture version, commands, platforms,
coverage, omissions and explanations for differences in each PR.
[Windows measurements](#windows-x64-benchmark) cover performance and rollback.
**Production migration and publication remain open.**

| Stage | Scope |
| --- | --- |
| [M1](#m1-reproducible-baseline) | Freeze the v2 reference. |
| [M2](#m2-offline-queries) | Match offline query behavior. |
| [M3](#m3-sync-and-recovery) | Exercise updates and interrupted commits. |
| [M4](#m4-runtime-and-persistence) | Verify runtime behavior and statistics. |
| [M5](#m5-performance-release-and-rollback) | Measure, rehearse and decide on cutover. |

Deployments using `/nm/*` must continue routing those requests to v2 until the
[separate extension migration](#deferred-netease-extension). Keep the two
instances' data and counters separate. Each `/status` covers one instance.

## M1 Reproducible baseline

- [x] Freeze TypeScript, the lockfile, [fixtures](../../../tests/fixtures/bundle)
  and response snapshots at `cf5f717`. Run Node source and save the
  [Bun executable](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/.github/workflows/binary.yml). Select each executable
  by absolute `HITOKOTO_TEST_BINARY` and run serially with isolated ports,
  directories and environments.
- [x] Verify the [test launcher](../../../tests/support.py) forwards `-c` and
  isolated environment variables. Check readiness on `/ping`, early exit,
  timeout, cleanup and Windows forced termination. Test listener modes in
  the [runtime suite](../../../tests/test_runtime.py).
- [x] Check SIGTERM shutdown on Linux CI.
- [x] Use the [loopback mirror](../../../tests/test_sync.py) and bundled data.
  Keep public traffic, update checks and telemetry off. Exercise Redis import
  with a local RESP stub.
- [x] Repeat startup, shutdown and offline tests. Separate dynamic fields from
  static byte comparisons. Never rerecord snapshots to erase differences.

## M2 Offline queries

- [x] Cover five configuration layers, adjacent dotenv, empty arrays, legacy
  JSON preservation, YAML precedence, redaction, log rotation and fatal flush.
- [x] Separate candidates from immutable indices. Test 16, 17 and 64 entries,
  single- and multibyte keys, empty windows, extreme lengths, repeated weights
  and readers spanning generations. Exercise listener failure, cancellation
  and supervisor timeout.
- [x] Establish the Cargo workspace, toolchain and [style checks](../../development/rust.md).
  Enable the pinned parser's `fs` feature and override HTTP defaults with
  `sentences.local_dir`. Load a nonempty snapshot and serve `/` and `/ping`.
- [x] Run [routes](../../../tests/test_http.py)
  and [snapshots](../../../tests/test_http.py).
  Normalize only specified times, system samples and generated IDs. Echo
  supplied request IDs exactly.

| Input | Expected behavior |
| --- | --- |
| `?c=k` with text, JS, select, unknown encoding, callback or GBK | Unique ID 4850. Compare bytes, JS escaping, JSONP string, MIME and charset. Include emoji, U+2028 and GBK substitution. |
| `?c=d&min_length=30&max_length=30`, maximum above 1000, negative or repeated lengths | Preserve fallback order and filter on supplied lengths. Include malformed percent encoding, empty values and repeated categories. |
| `?min_length=50&max_length=10` and `?c=zzz` | Preserve both distinct 400 messages and shapes. |
| `a,b,a,c` with lengths 35–40 | Only `a,a,c` qualify. Enumerate both draw indices with injected randomness and sample a fixed seed for 2:1 weighting. |
| Unequal category sizes, an empty category or an empty bundle | Choose eligible categories uniformly, then rows uniformly. Skip empty categories and reject empty bundles. |
| POST, HEAD, ordinary OPTIONS, preflight, 404 and malformed bodies | Compare status, body, ID, security headers and CORS. Replace empty IDs. Test chunked forms at 10 MiB and one byte over, oversized JSON declarations and compression around 2048 bytes by type and setting. |

### Offline evidence for M1 and M2

Run the [Cargo checks](../../development/rust.md#workspace-checks) and
[executable tests](../../development/README.md#test-the-executable) at the repository root.
The original comparison used the [pre-cutover harness](https://github.com/hitokoto-osc/hitokoto-api/tree/c3298d048f7773061885fd4a3a58a1fa48cbef72/apps/api/test).
The Python suite retains its [response snapshots](../../../tests/fixtures/responses.json).

On 2026-12-18 the Windows x64 run used baseline `cf5f717` and fixtures based
on `35fe23d`. Two music tests later moved to `blackbox_http/netease.test.mjs`
to avoid cross-platform regex quoting. All runs used local 1.0.1400 (46 rows,
`auto`). Two compression cases changed byte lengths in temporary copies.
Snapshots and v2 service code stayed unchanged. No external HTTP, telemetry,
version check or Redis ran.

| Target | Passed | Excluded |
| --- | ---: | --- |
| Node 26.12.1 source | 47 | Linux Node `reuseport` success |
| Bun 1.4.5 executable | 47 | Same |
| Rust 1.100.1 debug | 45 | Same plus two music tests |
| Rust unit and startup integration | 18 + 1 | Production bundle |

- Rust accepted `primary` and `shared` and rejected `reuseport`. With 1.0.1401
  (43 rows, `required`), two loopback addresses shared counts. Occupying the
  second caused exit 1 and released the first. The fixture also tested early
  exit, readiness timeout and a missing executable.
- Compare fixed quote bytes and ignore timestamps in errors and `/ping`.
  Verify status shape, bundle fields and accept totals. RSS, time strings
  and copyright text differed. At M2, history returned `null` and host
  counts were empty. M4 introduced D5 and D6.
- Compare the entire 400 for JSON with a scalar root. For malformed JSON
  compare only status because parser messages vary. Remote sync, restart
  recovery and durable statistics were outside M2.

## M3 Sync and recovery

- [x] Enable HTTP and reqwest. Verify private pool reuse, a 30-second file
  deadline, a 64 MiB decoded limit and the [commit sequence](design.md#commit-and-recovery)
  for local and HTTP sources, scheduling, retention and recovery.
- [x] Run the [startup and hot update tests](../../../tests/test_sync.py).
  Watch `/status` switch from 1.0.1400 (46) to 1.0.1401 (43) in `auto`.
  Check `?c=l` returns 400 after switching, then advance to 1.0.1402 after
  a bad version. Default `required` rejects 1.0.1400 because its digests are missing.
- [x] Exercise six [bad fixtures](../../../tests/fixtures/bundle/bad),
  404, 500, timeout, downgrade, equal-version repair, oversized files,
  simulated disk exhaustion and Windows sharing violations. Check the old
  pointer and responses survive, followed by a successful update.
- [x] Pause a V1 reader, publish V2 and resume. Verify consistency and
  uninterrupted queries, one builder under overlapping triggers and offline
  restart after termination at each commit boundary.
- [x] Repair a corrupt current version from a valid predecessor. Exit 1 if
  no copy or source works. Read v2 snapshots in Rust and Rust snapshots offline in v2.

### Sync evidence

The 2026-12-18 run used Windows x64, Rust 1.100.1 and parser `9f3ebc7`. Run the
[workspace checks](../../development/rust.md#workspace-checks),
`cargo build --locked` and the offline suite above. Run the following against
the loopback fixture, using the absolute `.exe` path on Windows.

```sh
export HITOKOTO_TEST_BINARY="$PWD/target/debug/hitokoto-api"
python -m unittest discover -s tests -p test_sync.py -v
```

| Area | Windows x64 result |
| --- | --- |
| Rust | Formatting, strict Clippy, build, 34 unit tests and one startup integration test passed, including Windows sharing conflicts. |
| Local | 45 passed. Linux Node `reuseport` success skipped. Raw snapshots unchanged. |
| Loopback | Four startup and two update cases passed. Rust recovered or fell back offline from v2 pointers. v2 `resolveStartup` read Rust 1.0.1401. Node also passed four startup cases. |
| Faults | None of six bad bundles committed. Covered HTTP failures, gzip expansion, timeouts, ordering, downgrade and repair. Delaying a check across multiple deadlines left one request in flight. Cancellation kept the old copy. |
| Interruptions | Exit after directory installation recovered 46 rows. Exit after pointer replacement or publication recovered 43. Injected `StorageFull` halfway through pointer writing. Checked replacement retries, exclusive locks, staging cleanup and readers across versions. |

### Review follow-up

- backon 1.7.1 covered 1, 3 and 9 total attempts, from no retry through 1 s
  and 2 s delays to a 32 s cap. Sync and async file retries used 20, 40, 80,
  160 and 320 ms. A fake sleeper verified notifications. Windows also tested
  releasing an occupied handle.
- Verify parent sync through the first existing ancestor and one child-first
  sync per shared staging directory. Propagate intermediate failures. Unix
  performed directory sync. Windows used injected callbacks.
- With `retain=1`, fail root sync after publication. Disk selected 1.0.1401,
  memory served 43 rows and both directories survived. A same-version check
  synced the root before cleanup without changing pointer bytes.

These tests used temporary directories, controlled processes and local
fixtures. No real power loss, production load or public download was tested.
[CI](../../../.github/workflows/rust.yml) runs local and loopback tests
on Linux and Windows.

## M4 Runtime and persistence

- [x] Apply [D1, D2 and D4–D6](design.md#compatibility-decisions). Test file
  and environment overrides, invalid input, multiple binds, partial failure,
  container signals, logging and telemetry defaults.
- [x] Run local redb `StatsStore` contracts for duplicate batches, sequence
  conflicts, stale writers, uncertain results and verified retries. Check
  ten-second default batches, immediate responses, forced restart at the last
  commit and clean shutdown flush.
- [ ] For any shared backend, retest isolation, deduplication, standby loss,
  failover and fencing. Distinguish local recovery from surviving disk loss.
- [x] Check first JSON import, legacy Redis, deduplication, export and re-upgrade.
  Inject slow writes, disk errors, forced termination, interrupted transactions,
  lock contention and corrupt checkpoints. Recover totals and buckets together.
- [x] Retain [legacy black-box](../../../tests/test_runtime.py)
  and [unit assertions](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/test/unit/request-counter.test.mjs).
  Test seven requests in 20 seconds, seconds 59/60/61, hour and day boundaries,
  bursts, late hosts, silence, clock reversal, gaps and ring reuse. Verify
  chart order, sizes, coverage and full-window parity.
- [x] Test cold, committed, expired and lost-tail status. Return integers
  throughout observed windows and arrays. Default responses retain the old
  shape. Opt-in coverage separates quiet intervals from missing samples.

### Runtime evidence

On 2026-12-18 Windows x64 used `26c4066` with locked dependencies, formatting,
strict Clippy, all-feature tests and build. The [runtime suite](../../../tests/test_runtime.py)
now runs with the [executable tests](../../development/README.md#test-the-executable).

| Area | Evidence |
| --- | --- |
| Runtime | 47 unit, one startup integration and 51 offline cases passed. Skipped Linux Node `reuseport` success. Also ran 11 v2 counter tests, four startup and two update cases. Covered shared IPv4/IPv6 totals, released binds, production isolation, controlled 500, 404 and counted status requests. |
| Rolling windows | [Clock tests](../../../crates/hitokoto-api/src/requests/window_tests.rs) covered cold starts, bursts, gaps, absent hosts and full ring reuse. An expired redb checkpoint restored only totals. Sampled zero and unobserved zero had different coverage. |
| Persistence | [Store contracts](../../../crates/hitokoto-api/src/storage/db_tests.rs) tested identities, generations, conflicts, reopen verification, aborts, corruption and JSON rollback. A running server blocked export. Forced termination preserved committed host counts and windows but lost the pending tail. Linux CI sent SIGTERM within a 600 s interval and verified exported totals. |
| Slow and failed writes | [Writer tests](../../../crates/hitokoto-api/src/requests/service_tests.rs) paused the first batch while summaries continued, then merged pending writes. Injected `StorageFull` retried the verified original batch. Lost acknowledgment after commit required no replay. No physical disk exhaustion or loss was tested. |
| Migration | A loopback RESP2 stub allowed one legacy MGET. Quotes continued offline. Restart merged 85 old requests with one local request for 86 total and one in the minute window. Another restart skipped import. No live Redis connection. |

Only local periodic storage is implemented. Telemetry defaults off. No Sentry
transport or remote program update check runs. See [operations](../../development/README.md)
and [rollback](../../migration-rust.md#roll-back-safely).

### Configuration changes

- [x] Remove dotted CLI overrides and the manual key table. Use `HITOKOTO_`
  and `__` for process and adjacent dotenv values. [Source tests](../../../crates/hitokoto-api/src/config/source_tests.rs)
  cover precedence, numeric-looking strings, lists, dedicated process controls,
  legacy isolation and invalid values.
- [x] Update [Rust CI](../../../.github/workflows/rust.yml), startup integration
  and [migration instructions](../../migration-rust.md). The [launcher](../../../tests/support.py)
  excludes inherited `HITOKOTO_` settings and uses isolated test data.

## Deferred NetEase extension

- [ ] Run [cache contracts](storage.md#cache-and-storage-contracts) against LRU
  and isolated Redis. Check TTL, capacity, `nocache`, disabled Redis, failover
  and fallback eviction after recovery. Cache resets and shutdown must preserve
  counters. Keep local cache files off by default.

Match the [16 controllers and three inline routes](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/adapter/routes.ts).
Capture each v2 contract with fixed upstream responses before replacing it.

| Group | Paths under `/nm` |
| --- | --- |
| Lookup and resources (5) | `/search/:keyword`, `/playlist/:id`, `/picture/:id{/:height}`, `/artist/:id`, `/album/:id` |
| Music (6) | `/lyric/:id`, `/url/:id`, `/detail/:id`, `/summary/:id`, `/redirect/music/:id`, `/comment/music/:id` |
| Video and radio (5) | `/mv/:mvid`, `/mv/url/:mvid`, `/dj/:rid`, `/dj/program/detail/:id`, `/dj/detail/:rid` |
| Inline (3) | `/url/mv/:mvid` redirects with 301 to `/nm/mv/:mvid`. `/record/:uid` and `/user/dj/:uid` return 503. |

- [ ] Test success, parameter errors and details, redirects, timeouts, upstream
  errors, hits, expiry and disabled routes. Run [live smoke tests](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/apps/api/test/upstream/netease.test.mjs)
  separately and note regional differences. Keep deterministic fixtures.
- [ ] Move the Rust binary outside the checkout without Node, Bun or
  `node_modules`. Verify all routes and assets before retiring split routing.

## M5 Performance, release and rollback

- [ ] **Storage.** Across five native targets with identical release options
  and lockfile, record executable size, logical and allocated database and log
  sizes, private memory, RSS, file cache, dirty pages, bytes written per minute
  and restart time. Measure query latency in normal operation, failed writes,
  recovery and commits. Check Windows retries and handle closure. Vary batch
  size and wait limits. Capture queue time, commit P99 and HTTP P99 across
  repeated ring wraps, long reads and maintenance compaction.
- [x] **Controlled comparison.** Fix hardware, resource policy, bundle,
  concurrency, connection reuse, request mix, warmup and duration. Compare
  Node, compiled Bun and Rust process trees using one OS sampler. Separate
  first fetch from local recovery.
- [ ] **Acceptance.** Agree on the deployed v2 baseline and acceptable noise.
  Repeat at the same target rate and retain each run and median. Require P99,
  steady memory and update peaks within budget, explained contract differences
  and demonstrated rollback. Investigate regressions before accepting.
- [ ] **Stable release.** Run native release black-box tests on all five
  platforms and check Docker volumes, read-only resources, ports and shutdown.
  Retain v2.0.0 executables, image and configuration backups.
- [ ] **Traffic switch.** Begin with a small share. Stop expansion for a
  contract regression, unrecoverable sync error or metric breach. Withdraw
  traffic, stop Rust writes and preserve a diagnostic copy. Start v2 with
  verified compatible data or the pre-switch backup. Check `/`, `/ping`,
  `/status` and totals before resuming. Record any counter gap. Never run
  both writers against one directory.

### Windows x64 benchmark

Built v2.0.0 and Rust at `7114976` without service changes. A small auditable
fixture supports preview decisions but cannot establish production capacity.
The five-platform release matrix exercises offline HTTP. Performance and
rollback numbers below apply only to this Windows host. Cross-platform storage
faults, long reads, repeated ring wraps and write amplification remain open.

#### Workload and measurement

- Windows 11 build 26300, Core i9-14900KF, 32 logical CPUs and about 64 GiB RAM.
  Pin the service tree to CPUs 0–3 and load generator and mirror to 8–15.
  Use shared physical memory with no individual cap. Node 26.12.1 ran
  `apps/api/entry.ts`. Bun 1.4.5 compiled the v2 Windows binary. Rust 1.100.1
  built a locked release. Bun and Rust occupied 119,176,704 and 13,660,160 bytes.
- Start each run in a new directory. Fetch `v1.0.0` (bundle 1.0.1400, 46 rows)
  over loopback, disable mirror content and restart with the same snapshot.
  Measure from before process creation through the first complete `GET /` 200.
  Leave the OS cache warm on restart. Restore the mirror after startup.
  Rotate Node → Bun → Rust, Bun → Rust → Node and Rust → Node → Bun.
- Set `workers=2` (two v2 HTTP workers or two Tokio threads), Redis off,
  one-second saves, three-second sync polling and zero reload jitter.
  Discard stdout and stderr. Use loopback HTTP/1.1 with 16 reusable connections,
  no compression and only `GET /`. Target 1,000 requests/s, then saturate
  16 closed-loop clients. Warm each for 4 s and sample for 12 s. Divide
  successful requests initiated in the interval by elapsed seconds. Count
  timeout, non-200, read failure and empty bodies as errors.
- Time dispatch through complete body reads, including failed attempts and
  excluding client pacing. Use QueryPerformanceCounter and nearest-rank
  percentiles. Discard preliminary Go clock trials with submillisecond zeros.
- Sample the process tree recursively with Python psutil, including console
  hosts. Sleep 100 ms after each sample. Summed RSS can count shared pages
  twice. Report private commit separately. Steady memory is the median in
  the paced window. For updates warm for 1 s at 1,000 requests/s and sample
  for 8 s. Switch to `v1.0.1` (1.0.1401, 43 rows) at the start. Require ten
  consecutive matching `/status` timestamps and counts. Exclude probes from
  throughput. Short spikes may escape the sampled maximum. Report medians
  across runs.

#### Three runs

All 3,762,946 measured requests succeeded. Each runtime had a 0% error rate.
Throughput is requests/s and latency is milliseconds. Updates used the paced
rate. Errors span all three phases of each run.

| Runtime | Run | Paced rate | Paced P95 | Paced P99 | Saturated rate | Saturated P95 | Saturated P99 | Update P99 | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Node | 1 | 1000 | 0.323 | 0.475 | 31211 | 0.889 | 1.117 | 0.404 | 0 |
| Node | 2 | 1000 | 0.324 | 0.453 | 31424 | 0.881 | 1.091 | 0.393 | 0 |
| Node | 3 | 1000 | 0.327 | 0.456 | 31366 | 0.890 | 1.107 | 0.395 | 0 |
| Node | Median | 1000 | 0.324 | 0.456 | 31366 | 0.889 | 1.107 | 0.395 | 0 |
| Bun | 1 | 1000 | 0.280 | 0.404 | 21234 | 1.033 | 1.917 | 0.462 | 0 |
| Bun | 2 | 1000 | 0.276 | 0.447 | 21718 | 0.996 | 1.868 | 0.466 | 0 |
| Bun | 3 | 1000 | 0.262 | 0.386 | 21848 | 0.978 | 1.850 | 0.402 | 0 |
| Bun | Median | 1000 | 0.276 | 0.404 | 21718 | 0.996 | 1.868 | 0.462 | 0 |
| Rust | 1 | 1000 | 0.238 | 0.338 | 46564 | 0.592 | 0.762 | 0.328 | 0 |
| Rust | 2 | 1000 | 0.240 | 0.348 | 46704 | 0.592 | 0.758 | 0.362 | 0 |
| Rust | 3 | 1000 | 0.231 | 0.331 | 46511 | 0.595 | 0.745 | 0.337 | 0 |
| Rust | Median | 1000 | 0.238 | 0.338 | 46564 | 0.592 | 0.758 | 0.337 | 0 |

Memory is in MiB and startup times are in milliseconds.

| Runtime | Run | Steady RSS | Steady private | Update peak RSS | Update peak private | First fetch | Local recovery |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Node | 1 | 419.3 | 412.8 | 416.6 | 408.9 | 849.0 | 768.1 |
| Node | 2 | 420.6 | 414.2 | 419.3 | 411.1 | 860.3 | 733.0 |
| Node | 3 | 420.0 | 413.3 | 419.7 | 411.3 | 846.9 | 726.8 |
| Node | Median | 420.0 | 413.3 | 419.3 | 411.1 | 849.0 | 733.0 |
| Bun | 1 | 269.7 | 773.9 | 292.4 | 782.5 | 353.9 | 288.1 |
| Bun | 2 | 271.7 | 779.6 | 283.2 | 781.6 | 347.7 | 289.9 |
| Bun | 3 | 270.2 | 765.9 | 292.8 | 766.7 | 365.1 | 293.3 |
| Bun | Median | 270.2 | 773.9 | 292.4 | 781.6 | 353.9 | 289.9 |
| Rust | 1 | 33.0 | 12.4 | 35.6 | 14.9 | 401.7 | 272.4 |
| Rust | 2 | 33.1 | 12.4 | 36.1 | 15.3 | 378.6 | 269.0 |
| Rust | 3 | 33.1 | 12.4 | 34.5 | 13.8 | 413.4 | 266.5 |
| Rust | Median | 33.1 | 12.4 | 35.6 | 14.9 | 401.7 | 269.0 |

On this machine median Rust throughput at saturation exceeded Node by 48.5%
and Bun by 114.4%. At 1,000 requests/s Rust P99 was 26% lower than Node
and 16.4% lower than Bun. Rust's first fetch (401.7 ms) took 47.8 ms longer
than Bun. Local recovery (269.0 ms) finished 20.9 ms sooner. Steady and update
samples cover different windows, so a measured update peak can fall below a
steady median. Confirm the deployment baseline and tolerance before sign-off.

#### Reproduce on Windows

For the v2 comparison only, check out [hitokoto-api-node](https://github.com/hitokoto-osc/hitokoto-api-node) at `cf5f717` next to this repository.
Use pnpm, Node, the Bun version in the v2 checkout’s `.bun-version`,
the pinned Rust toolchain, Go 1.25+ and Python with psutil. The run used
Go 1.27.3, Python 3.15.2 and psutil 7.0.0. Adjust both affinity groups in
[the harness](../../../tools/bench/windows.py) if CPUs 0–15 are unavailable.
Build the [load client](../../../tools/bench/load.go) into `target/m5`.
Replace the scratch drive with a writable location outside the checkout so
the service cannot inherit source dependencies.

```powershell
$work = Join-Path (Get-Location) 'target/m5'
New-Item -ItemType Directory -Force "$work/tmp" | Out-Null
$env:TEMP = "$work/tmp"
$env:TMP = $env:TEMP
$env:TMPDIR = $env:TEMP
$env:GOCACHE = "$work/go-cache"
cargo build --release --locked
$env:HITOKOTO_V2_ROOT = (Resolve-Path ../hitokoto-api-node).Path
Push-Location $env:HITOKOTO_V2_ROOT
pnpm install --frozen-lockfile
bun build --compile --minify --target=bun-windows-x64 --loader .yml:file --loader .ico:file apps/api/entry.ts --outfile "$work/hitokoto-v2.exe"
Pop-Location
go build -o "$work/load.exe" tools/bench/load.go
python -u tools/bench/windows.py --scratch G:\ | Tee-Object -FilePath "$work/results.jsonl"
```

#### Standalone execution and rollback

Copy only the Rust executable and fixture into an empty directory outside the
checkout on drive G. Limit the process search path to Windows System32.
Rust served JSON, category-filtered text, `/ping` and `/status`. The only
additional process was the console host. After Ctrl+C and exit 0,
`--export-requests` reported 33 global requests and 30 for `v1.hitokoto.cn`.

Remove the original bundle, stop the upstream and start Node v2 in the same
data directory. The first quote succeeded after 758.0 ms. `sentences/current`
remained byte-identical and selected `snapshots/1.0.1401-1796654644553` with
43 rows. After `/ping`, five more quotes on that host and status polling,
totals reached 35 for the host and 45 globally. Probe counts may vary.

Use `python tools/bench/windows.py --scratch G:\ --rollback-only` to repeat
only this exercise. Stop writes before export. After v2 accepts traffic,
stop it and [import updated totals](../../migration-rust.md#roll-back-safely)
with `--import-requests` before restarting Rust.

#### Release builds

The [release workflow](../../../.github/workflows/rust-preview.yml) rehearses
packaging on PRs targeting `main` or `rewrite/rust`. Linux x64/arm64, macOS x64/arm64
and Windows x64 run `cargo build --release --locked` natively and test each
executable offline before signing. Linux x64 regenerates the schema from that
commit, compares bytes and validates with [jsonschema](../../../tools/test-schema.py). The collector checks five
executables, `config.schema.json` and `config.example.yml` before generating
and verifying `SHA256SUMS`. Extract `rust-distribution`, run
`sha256sum -c SHA256SUMS` and grant execute permission on Unix. Replace the
example's test fixture in `sentences.local_dir` or configure a mirror.

Push a `vX.Y.Z` tag matching the crate version to create a stable draft
after all checks pass. Review the notes, signatures and hashes
before publishing. Mark it as the latest release to update floating image tags.
Use `rust-preview-v<crate version>-<positive integer>` for a draft prerelease.
Keep the prerelease flag when publishing it.

### Container builds

[Dockerfile](../../../Dockerfile) expects a context containing one
native executable named `hitokoto-api`. The default Debian 13 slim target uses
the same GNU executable as the native download. Alpine 3.23 requires a static
musl build for its own CPU. Keep it outside `preview/` so the seven-file
distribution and its checksums stay unchanged.

| Variant | Binary on native x64 or arm64 | Diagnostics |
| --- | --- | --- |
| Debian (`trixie-slim`) | GNU, dynamically linked | CA certificates, curl, ip, ss, procps including ps and top |
| Alpine | `x86_64-unknown-linux-musl` or `aarch64-unknown-linux-musl` | CA certificates, curl, ip, ss, BusyBox ps and top |

Use a native Ubuntu 24.04 x64 or arm64 host with rustup, the pinned toolchain,
a C/C++ build environment, Docker with BuildKit, curl, jq and gzip. From the
repository root, build both variants and run the test matrix.

```sh
sudo apt-get update
sudo apt-get install -y --no-install-recommends musl-tools
cargo build --release --locked
bash tools/build-rust-musl.sh
bash tools/test-rust-docker.sh target/release/hitokoto-api \
  "target/$(uname -m)-unknown-linux-musl/release/hitokoto-api"
```

[The image tests](../../../tools/test-rust-docker.sh) report executable bytes,
Docker's local image size and the byte count of a gzip level 1 compressed
`docker image save` archive per architecture. Archive size is a local comparison
measure. Registry layer compression and reuse can change actual transfer size.

Each variant resolves a private mirror by its Docker network alias. A fresh
server must reject the mirror without its disposable CA. With the public root
mounted, the Rust client must fetch and verify the 43-row bundle over HTTPS.
Check the loopback-published port, runtime tools, PID 1, user, read-only root
and competing writer rejection. With a 600-second save interval, send SIGTERM
and require exit 0. Recover in the other variant on the same named volume
with networking disabled and no JSON export. Verify the quote, snapshot and
restored totals. Stop again, export offline and require one counted host
request from each run. Repeat in the opposite direction.

#### Run locally

After building the binaries above, make local tags with separate minimal build
contexts. The following commands start Debian with the read-only fixture.
Select `hitokoto-local:alpine` instead to exercise Alpine.

```sh
context=$(mktemp -d)
install -m 0755 target/release/hitokoto-api "$context/hitokoto-api"
docker build -f Dockerfile -t hitokoto-local:debian "$context"
install -m 0755 "target/$(uname -m)-unknown-linux-musl/release/hitokoto-api" "$context/hitokoto-api"
docker build -f Dockerfile --build-arg VARIANT=alpine -t hitokoto-local:alpine "$context"
rm "$context/hitokoto-api"
rmdir "$context"
docker run --rm --read-only --tmpfs /tmp:rw,noexec,nosuid \
  --mount type=volume,src=hitokoto-v3,dst=/data \
  -v "$PWD/tests/fixtures/bundle/v1.0.1:/bundle:ro" \
  -e HITOKOTO_SENTENCES__LOCAL_DIR=/bundle \
  -p 127.0.0.1:8010:8000 hitokoto-local:debian
```

The application runs directly as PID 1 under UID/GID 10001. A bind-mounted
data directory must allow that identity to write. Keep a single writer per
volume. Use `docker stop --timeout 20` with the container ID to allow time
for HTTP drain and the last counter commit. See [container migration](../../migration-rust.md#move-a-container-deployment).

#### Image publication

The [push workflow for `main`](../../../.github/workflows/deploy_to_dockerhub_latest.yml)
and [stable release workflow](../../../.github/workflows/deploy_to_dockerhub_release.yml)
call the same [native image pipeline](../../../.github/workflows/rust-images.yml).
The table lists tags under `hitokoto/api`. Use `latest` for stable deployments
by default. See [Docker image tags](../../../readme.md#docker-image-tags)
for variant and version selection. Keep the previous v2 digests and volume
backups before switching.

| Event | Debian | Alpine |
| --- | --- | --- |
| Successful push build on `main` | `alpha` | `alpha-alpine` |
| Published stable GitHub Release for a validated `vX.Y.Z` tag | `X.Y.Z` | `X.Y.Z-alpine` |
| That release is also GitHub's latest stable release | `latest`, `release` | `latest-alpine` |
| Pull request, tag push alone, draft or prerelease | No push | No push |

Each channel serializes runs without cancelling an active publish. Both
native runners export the exact Docker images that passed the volume handoff
tests. Podman combines those archives into one OCI index per variant. Skopeo
checks that both indexes contain precisely Linux amd64 and arm64. Relevant PRs
exercise assembly without a registry login. The separate publishing job
downloads the verified layouts and copies all manifests with digest preservation.

Before publishing alpha, verify that `main` still points to the tested SHA.
For a stable release, require a tag matching the crate version on the released
commit. Recheck release state and the tag target before copying version tags.
Only GitHub's current latest stable release may move the floating aliases.
Tag updates are separate registry writes. After any partial failure verify both
architectures and all aliases before retrying the run. Preview tags and draft
releases never trigger the Docker Hub publisher.

### Release signing and notarization

Use the `release-signing` environment for tag builds. List names only from
the repository root.

```sh
gh variable list --env release-signing --json name --jq '.[].name'
gh secret list --env release-signing --json name --jq '.[].name'
```

Restrict [environment deployments](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments)
to approved release tag patterns `v*` and `rust-preview-v*`. Require reviewers
and restrict tag creation and updates. Check the target commit, workflow and
build before approving. Encode certificates and private keys as single-line
Base64. Never put credentials in source, logs or PRs.

| Platform | Environment type | Name | Purpose |
| --- | --- | --- | --- |
| Windows | Secret | `CERTUM_USER` | SimplySign account |
| Windows | Secret | `CERTUM_OTPAUTH_URI` | Complete `otpauth://totp/` URI with seed and parameters |
| Windows | Variable | `CERTUM_CERT_SHA1` | Certificate thumbprint, 40 hex digits without spaces. File and timestamp digests use SHA-256. |
| macOS | Secret | `APPLE_CERTIFICATE_BASE64` | PKCS#12 containing the Developer ID Application certificate and private key |
| macOS | Secret | `APPLE_CERTIFICATE_PASSWORD` | PKCS#12 export password |
| macOS | Variable | `APPLE_TEAM_ID` | Developer team owning the certificate |
| macOS | Secret | `APPLE_API_KEY_BASE64` | App Store Connect team API private key (.p8) authorized for notarization |
| macOS | Variable | `APPLE_API_KEY_ID` | API key identifier |
| macOS | Variable | `APPLE_API_ISSUER_ID` | Team issuer identifier |

PRs skip the signing environment and draft creation. After tag validation and
five native builds, stable releases require both Certum and Developer ID
signatures. Only previews allow an entirely absent signing configuration
for a platform. The summary and draft identify any unsigned downloads.
Incomplete required settings, failed signing, failed verification or
missing replacements block the draft. Hash the final seven files after replacing
signed assets. Use `rust-distribution` or draft attachments. Intermediate
`rust-preview-*` artifacts have no release signature.

**Verify a release draft**

1. Push a new matching tag on an approved commit and review the deployments.
   Check SimplySign login, signing, verification and logout. Confirm that the
   draft reports both signing results and the actual notarization status.
2. Download all assets from that draft. Verify all seven files with
   `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on macOS.
3. In a Windows SDK shell run [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)
   with `signtool verify /pa /all /tw hitokoto-api-windows-x64.exe` and require
   exit 0. Use `Get-AuthenticodeSignature .\hitokoto-api-windows-x64.exe` to
   check `Valid`, the expected signer thumbprint and a timestamp certificate.
4. On each macOS architecture set `file` to the corresponding download,
   run `chmod +x "$file"`, `codesign --verify --strict "$file"` and
   `codesign --display --verbose=4 "$file"`. Check Developer ID Application,
   TeamIdentifier, runtime and Timestamp. Test Gatekeeper online with the
   quarantine attribute intact. Run `--version` on every platform.

#### Apple notarization

The v3.0.0 release set `ENABLE_APPLE_NOTARIZATION` to `"false"` pending
Apple team configuration (status 7000). With this setting, the job skips
the API credentials, ZIP creation and submission. Gatekeeper may block
the downloads. Both architectures still require timestamped Developer ID
signatures with the Hardened Runtime, a matching Team ID and strict
verification. Before uploading `signed-macos`,
the job checks both SHA-256 hashes recorded after signing and repeats strict
signature verification.

Once Apple enables the team, set `ENABLE_APPLE_NOTARIZATION` to `"true"` in
[the release workflow](../../../.github/workflows/rust-preview.yml). The job
then requires all three App Store Connect settings for signed builds and
creates one ZIP per architecture. It uploads both with
[`notarytool submit --no-wait`](https://developer.apple.com/documentation/technotes/tn3147-migrating-to-the-latest-notarization-tool)
and prints each submission ID as soon as the upload finishes. Keep the IDs
and hashes with the run so that a slow submission can be investigated.

Both `notarytool wait` calls run concurrently under one **120-minute deadline**
measured from the start of the waits. The job allows 150 minutes for signing,
uploads, polling and final verification. A stalled wait is stopped two minutes
before the deadline to leave time for status checks and diagnostics.

After a timeout, network interruption or pending result, the job queries
`notarytool info` for the original ID. Each lookup has a 30-second limit.
Pending results and transient failures trigger retries after 5, 10, 20, 40
and then 60 seconds, with a final lookup in the last minute. Neither the
deadline nor the submission ID changes on retry.

An `Accepted` result ends that submission's wait. An `Invalid` or `Rejected`
result stops both waits immediately. A mismatched ID, malformed response,
permanent error or unconfirmed final status also fails the job. The job tries
`notarytool log` up to three times for each failed submission, with eight
seconds per attempt and delays of two and four seconds within the same
deadline. Apple can keep processing after a local timeout. Check the original
ID before resubmitting.

Both IDs must be accepted. The job then rechecks the recorded hashes and
signatures before uploading `signed-macos`. A pending, invalid or unverifiable
submission blocks distribution checksums and draft creation.
[Apple's workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)
accepts a ZIP containing a standalone Mach-O. Neither supports stapling.
Distribute the same signed binaries. Gatekeeper may need network access on
first inspection. Offline ticket verification would require a separately
notarized and stapled DMG or PKG.
