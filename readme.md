<p align="center">
  <img src="./img/logo.png" alt="Hitokoto API" />
</p>

<h1 align="center">Hitokoto API</h1>

<p align="center">
  Serve a random quote, filter it by category or length, and track requests on your own server.
</p>

<p align="center">
  <a href="https://github.com/hitokoto-osc/hitokoto-api/releases/latest">Stable release</a> ·
  <a href="https://developer.hitokoto.cn/">API documentation</a> ·
  <a href="docs/migration-rust.md">Rust v3.0 migration guide</a> ·
  <a href="https://github.com/hitokoto-osc/hitokoto-api/issues/new">Report an issue</a>
</p>

[![Node.js CI](https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/node.js.yml/badge.svg?branch=master)](https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/node.js.yml)
[![Rust CI](https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust.yml/badge.svg?branch=rewrite%2Frust)](https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust.yml)

![Hitokoto API screenshot](./img/screenshot.png)

## Choose a version

| Version | Where to start | What to expect |
| --- | --- | --- |
| **Stable v2** | [Releases](https://github.com/hitokoto-osc/hitokoto-api/releases), the `v2.0.0` source tag or a pinned v2 image | Node.js service, Bun executables, optional NetEase Cloud Music extension and opt-in telemetry |
| **Rust v3.0 preview** | `rewrite/rust` | One process with a shared sentence index, local request history and offline recovery. The music extension is deferred. |

Both versions can serve quotes without Redis. They support category and length
filters, JSON, plain text, JavaScript callbacks and GBK. Each loads a local
snapshot and keeps serving it while checking for a verified update.

## Run stable v2

### Single executable

Download the executable for Linux, macOS or Windows and the matching
`SHA256SUMS`. On Linux, run the following commands in the download directory
for x64. Check the downloaded file against its entry before running it.

```sh
sha256sum --ignore-missing -c SHA256SUMS
chmod +x hitokoto-linux-x64
./hitokoto-linux-x64
```

The first run creates `data/config.yml` next to the executable. Use `-c` to select
a different file and `HITOKOTO_DATA_DIR` to move persistent state. With an empty
data directory the server needs access to a sentence bundle before it can start.

### Docker

The example assumes `release` still points to v2. Pin your known v2 image
by digest before the first stable Rust release moves that alias. The Rust
containers use a different data path. See [container migration](docs/migration-rust.md#move-a-container-deployment).

```sh
docker run --name hitokoto --rm -p 127.0.0.1:8000:8000 \
  -v hitokoto-data:/usr/src/app/data hitokoto/api:release
```

The named volume preserves configuration, snapshots, logs and request totals.
The [Compose file](docker-compose.yml) also supports Redis. To share the music
cache, provide `etc/redis.conf`, enable `redis.host` in the file and run
`docker compose --profile redis up -d`.
Otherwise each worker keeps its own cache.

### From source

Use Node.js 24.12 or later and [pnpm](https://pnpm.io/installation). Use the
package manager pinned in [package.json](package.json) with the workspace lockfile.

```sh
git clone --branch v2.0.0 https://github.com/hitokoto-osc/hitokoto-api.git
cd hitokoto-api
pnpm install --frozen-lockfile
mkdir -p apps/api/data
cp -n apps/api/config.example.yml apps/api/data/config.yml
pnpm start
```

The service lives in [apps/api](apps/api). With Bun installed, use
`bun apps/api/entry.ts` to run the source or `pnpm build:bin` to compile it.
Run `pnpm build:manifest` after adding or removing controllers or cron jobs.

### Check the server

```sh
curl -fsS http://127.0.0.1:8000/ping
curl -fsS 'http://127.0.0.1:8000/?c=k&encode=text'
curl -fsS http://127.0.0.1:8000/status
```

- **Network.** The default listener binds all interfaces. For a local process,
  set `server.hosts` to `['127.0.0.1']` in YAML. Node defaults to `primary` for `server.accept`. On Linux, test `shared` or `reuseport` if accepting short connections
  limits throughput. Bun and compiled executables ignore this setting.
- **Data.** Each worker reads the snapshot selected by `sentences/current`.
  By default the service checks for updates every 30 minutes. For offline v2,
  point `sentences.local_dir` at a local [bundle](https://github.com/hitokoto-osc/sentences-bundle),
  set `HITOKOTO_NO_UPDATE_CHECK=1`, and disable telemetry and network extensions.
- **Operations.** Inspect console output and `logs/hitokoto_error.log` under
  the data directory. v2 restores totals from `requests.json`. Recent windows
  and charts need new samples after a restart.

## Try the Rust v3.0 preview

Use a separate checkout and data directory. From the root of `rewrite/rust`
with [rustup](https://rustup.rs/) installed, start a loopback-only server
using the bundled test data on a separate port.

```sh
HITOKOTO_DATA_DIR="$PWD/target/preview-data" \
HITOKOTO_SERVER__PORT=8010 \
cargo run --locked -- -c crates/hitokoto-api/config.example.yml
```

In a second terminal, run `curl -fsS 'http://127.0.0.1:8010/?c=k'`.
The example uses a test fixture. Choose your own source before deploying.
**Never run two writers against the same data directory.** Read the
[migration guide](docs/migration-rust.md) before reusing v2 data or environment
variables.

### Preview containers

The Rust v3.0 preview uses Debian 13 slim by default. Alpine is an optional
build with a separate static musl executable. Both run as UID/GID 10001 and
keep persistent state under `/data`. The public v2 image above uses a different
mount path. Use a new volume for preview tests.

See [native image builds, checks and tags](docs/spec/2026-12-18-rust-rewrite/tasks.md#preview-containers)
for local commands. PRs and preview tags never push images. After cutover,
successful `master` pushes update `hitokoto/api:alpha` and `hitokoto/api:alpha-alpine`.
Only a stable GitHub Release can move `latest`, `latest-alpine` or `release`.
The Rust crate still reports `2.0.0` until the separate version change.

## Documentation

- [Development and local testing](docs/development/README.md)
- [Architecture and ownership](docs/development/architecture.md)
- [Compatibility, benchmarks and release checks](docs/spec/2026-12-18-rust-rewrite/tasks.md)
- [Upgrade from 1.x to v2 (Chinese)](docs/migration-2.0.md) and
  [v2.0.0 release notes (Chinese)](docs/release-notes-2.0.0.md)

## Star History

<a href="https://www.star-history.com/?repos=hitokoto-osc%2Fhitokoto-api&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=hitokoto-osc/hitokoto-api&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=hitokoto-osc/hitokoto-api&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=hitokoto-osc/hitokoto-api&type=date&legend=top-left" />
 </picture>
</a>

## About

This project is maintained by WANG SONE HE.
