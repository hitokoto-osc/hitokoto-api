# Development guide

The [Rust service](../../crates/hitokoto-api) runs in one process. HTTP workers
share an immutable sentence index. Each request takes one snapshot. Background
sync publishes a candidate only after verification and commit. A separate
writer batches request statistics into redb every ten seconds by default.

For the v2 source and toolchain, see [hitokoto-api-node](https://github.com/hitokoto-osc/hitokoto-api-node).
The [migration guide](../migration-rust.md) covers data and configuration changes.

## Choose a guide

| When you are working on | Read |
| --- | --- |
| Module boundaries, state ownership and the request path | [Architecture](architecture.md) |
| Writing or reviewing Rust | [Rust code style](rust.md) |
| ArcSwap, the upstream parser and interrupted updates | [Snapshot design](../spec/2026-12-18-rust-rewrite/design.md) |
| Disposable caches, durable counters and page cache | [Storage](../spec/2026-12-18-rust-rewrite/storage.md) |
| Compatibility evidence, benchmarks and releases | [Implementation and acceptance](../spec/2026-12-18-rust-rewrite/tasks.md) |
| Environment changes, counter import and rollback | [Migration](../migration-rust.md) |

Keep standing rules here. Record decisions, open questions and acceptance
evidence under `docs/spec/YYYY-MM-DD-topic/`. Update the architecture guide
as ownership changes. Read each design together with its task list.

## Prepare release notes

For a breaking change or a rollout reminder, commit an optional Markdown
introduction at `docs/release-notes/<tag>.md` before tagging the release.
Use the exact tag, including the leading `v` or the full preview suffix.
The draft starts with that file, then lists Conventional Commits grouped
by [cliff.toml](../../cliff.toml) and ends with the packaging job's signing
result. The comparison starts at the highest earlier stable version in the
tag's ancestry. Preview tags never split a stable release.

With full Git history, tags, Python 3.11+ and git-cliff 2.14.2 installed,
check the three historical releases and preview behavior offline. Use a
placeholder signing result only for a local preview.

```sh
python tools/test-release-notes.py
python tools/release_notes.py v3.2.0 --signing "Local preview only"
```

## Run from a local bundle

From the repository root, use a separate data directory for each test source.
The v1.0.1 fixture includes the digests and byte lengths required by the default
integrity policy.

```sh
cargo build --locked
HITOKOTO_DATA_DIR="$PWD/target/local-data" \
HITOKOTO_SENTENCES__LOCAL_DIR=tests/fixtures/bundle/v1.0.1 \
HITOKOTO_SERVER__HOSTS=127.0.0.1 ./target/debug/hitokoto-api
```

Check `http://127.0.0.1:8000/ping` and `http://127.0.0.1:8000/?c=k`.
Alternatively, run `cargo run --locked -- -c crates/hitokoto-api/config.example.yml`.
The default file is `config.yml` under `HITOKOTO_DATA_DIR`, which defaults to
`data/` beside the executable. Only the selected file's adjacent `.env` is read.
See [configuration precedence](../migration-rust.md#map-environment-variables).

If the target YAML is missing and the data directory contains `config.json`,
the service writes a temporary file beside the target, syncs and rereads it,
then installs it without overwriting any existing file. It preserves the JSON.
When both exist it warns and uses YAML. Set `log_path` to change the default
`logs/hitokoto_error.log` under the data directory.

## Startup banner

An interactive terminal can receive one card on stderr after `HTTP ready`.
The service skips it for redirected output, JSON logging, CI, filtered readiness
INFO, unknown terminal size or dimensions below 24 columns by 4 rows. The card
leaves stdout and existing logs alone.

| `HITOKOTO_BANNER` | Rendering |
| --- | --- |
| `auto` (default) | Prefer Kitty, iTerm2 Inline or Sixel with reliable local support, then fall back to half blocks or text. |
| `halfblock` | Draw a purple half-block logo at the available color depth without querying the terminal. |
| `plain` | Print text only. Invalid values also select this mode. |
| `off` | Keep the readiness log and omit the card. |

A nonempty `NO_COLOR` or `TERM=dumb` disables graphics and color. Below 80 × 14
the card uses one text column and retains all runtime fields. Wide Unicode
terminals can show a short quote. Up to three candidates, their sources and
categories are checked for control characters and display width. A classic
quote or no footer is the fallback. Sampling sends no HTTP request and adds
no traffic to counters.

`Ready` measures startup through listener and task initialization, excluding
terminal probes. The address uses the bound port. Wildcard listeners show a
loopback probe URL for the same network namespace. `Updated` is the publisher's
time. `Last sync` is the local commit time or `unknown (recovered)` after restart.
`Next sync` uses the scheduler's first deadline. Times use Asia/Shanghai.

Only a local Unix foreground process with stdin and stderr on the same terminal
and no pending input may probe. Probes share 30 ms and 4 KiB of replies.
Keystrokes can race late replies. Use `halfblock`, `plain` or `off` to prevent
queries. Windows uses passive detection. SSH and multiplexers get no images
or queries.

## Test the executable

Use Python 3.11 or later. From the repository root, point the test launcher
at a native binary. On Windows set `$env:HITOKOTO_TEST_BINARY` to the absolute
path of `target/debug/hitokoto-api.exe` and run the same unittest command.

```sh
cargo build --locked
export HITOKOTO_TEST_BINARY="$PWD/target/debug/hitokoto-api"
python -m unittest discover -s tests -v
```

The [HTTP tests](../../tests/test_http.py) compare responses with
[recorded snapshots](../../tests/fixtures/responses.json).
[Runtime checks](../../tests/test_runtime.py) and [sync tests](../../tests/test_sync.py)
use temporary data directories, loopback servers and bundled data.
The executable tests use only the Python standard library. The
[snapshot checks](../../tests/test_anchors.py) also invoke Cargo to create
temporary redb fixtures with a test-only clock. They exercise the selected
binary without changing the system clock.

## Maintain the configuration schema

Keep the [example](../../crates/hitokoto-api/config.example.yml) and
[schema](../../crates/hitokoto-api/config.schema.json) together for
[editor validation](../migration-rust.md#enable-editor-validation).
After changing fields, defaults or constraints, run these commands at the
repository root and commit the regenerated JSON. Only tests need `schemars`.
Rust checks freshness. The editor tests use Python with `jsonschema` and `PyYAML`.

```sh
python -m pip install jsonschema PyYAML
cargo test --locked --lib write_config_schema -- --ignored
cargo test --locked --lib config::
python tools/test-schema.py
```

## Sync and recovery

- Give one writer exclusive access to a data directory. Startup tries
  `sentences/current`, scans `sentences/snapshots/` for a valid fallback and
  fetches a bundle only when local recovery fails.
- `sentences.local_dir` selects local files exclusively. For HTTP,
  `sentences.index_url` locates the manifest. `sentences.files_url` supports
  `{bundle_version}` and defaults to the manifest directory.
- The default six-field `sync_cron` is `1 */30 * * * *` in Asia/Shanghai.
  `timeout_ms` defaults to 30000 and `max_file_bytes` limits each decompressed
  record file to 67108864 bytes. `integrity: required` requires SHA-256 and
  length metadata on every record file. Reserve `auto` for older bundles.
- Initial sync has three attempts by default. An update failure keeps the
  active version. `retain` defaults to two snapshots including the current one.
  Watch `server_status.hitokoto.last_updated` on `/status`.

## Status and persistence

`/status` combines the current snapshot with two background summaries. System
memory uses MiB. `server_status.memory.usage` reports process RSS. Counters
refresh once per second, so this request appears in the next sample.
Every response counts globally. Only exact `requests.hosts` matches, including
the port, count separately. Public hosts must also pass `LIMITED_HOSTS` and
have a positive total.

The last 60, 3600 and 86400 seconds and both charts count observed traffic
without extrapolation. The hourly chart has 24 entries and the global minute
chart has five, newest first. Request `/status?coverage=1` to inspect
`requests.coverage`. A zero count with zero seconds of coverage is unknown.
With 60 seconds of coverage it means a full minute of silence. Downtime,
uncommitted tails and time before a host was added stay uncovered.

`requests.save_interval_ms` defaults to 10000. Shutdown drains HTTP and
flushes outstanding counts. A hard kill loses anything after the last
successful commit, potentially more than one interval on a slow or failing
disk. Startup rejects a corrupt, incompatible or locked store. Preserve it,
check for another writer and restore a backup if needed. Follow the
[import and rollback procedure](../migration-rust.md#switch-versions-and-verify-history)
when crossing the v2 boundary.

Development mode (`-D`) enables `/test` and a controlled `/crash` (500).
Diagnostics expose only allowed headers and limited CPU details. Official v3.2 builds enable
[Sentry reporting](../observability.md) by default. Set
`HITOKOTO_SENTRY__ENABLED=false` for tests and offline deployments.
Local metrics are opt-in. Only the telemetry edition includes OTLP.
Legacy telemetry settings produce a warning. There is no program
update check. `HITOKOTO_NO_UPDATE_CHECK=1` leaves sentence sync
active. Use `sentences.local_dir` for an offline deployment.
