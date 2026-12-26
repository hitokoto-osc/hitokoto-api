<p align="center">
  <img src="./img/logo.png" width="160" alt="Hitokoto" />
</p>

<h1 align="center">Hitokoto API v3 (Rust)</h1>

<p align="center">
  Serve a random quote from your own collection, online or offline.
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#docker-image-tags">Docker image tags</a> ·
  <a href="https://developer.hitokoto.cn/">API reference</a> ·
  <a href="docs/migration-rust.md">Upgrade from v2</a> ·
  <a href="https://github.com/hitokoto-osc/hitokoto-api/issues/new">Report an issue</a>
</p>

<p align="center">
  <a href="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust.yml"><img alt="Rust CI" src="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust.yml/badge.svg?branch=main" /></a>
  <a href="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/deploy_to_dockerhub_latest.yml"><img alt="Docker alpha" src="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/deploy_to_dockerhub_latest.yml/badge.svg?branch=main" /></a>
  <a href="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust-preview.yml"><img alt="Release packaging" src="https://github.com/hitokoto-osc/hitokoto-api/actions/workflows/rust-preview.yml/badge.svg?branch=main" /></a>
</p>

<p><strong>English</strong> &middot; <a href="README-zh.md">简体中文</a></p>

> [!NOTE]
> **Upgrading from v2?** Read the [migration guide](docs/migration-rust.md)
> before reusing any data.
> For **v2 (Node.js)**, including the NetEase music routes, see
> [hitokoto-api-node](https://github.com/hitokoto-osc/hitokoto-api-node).

## Features

- **Filter a quote** by category and length. Return JSON, plain text, JavaScript
  or JSONP, with UTF-8 or GBK encoding.
- **Keep serving during updates.** A single Rust process shares an in-memory
  index across listeners. A new bundle replaces the active one only after verification.
- **Restart offline** from a saved snapshot or point the service at a local bundle.
- **Inspect traffic** on `/status`. Request totals and recent history persist
  locally without a Redis server.

## Quick start

**Starting with v3.1.0, official binaries and images report errors to Hitokoto's
Sentry project by default.** Set `HITOKOTO_SENTRY__ENABLED=false` in the process
environment before startup to disable reporting. For Docker, add
`-e HITOKOTO_SENTRY__ENABLED=false` before the image name.

### Docker

**Start with `hitokoto/api:latest`**, the recommended stable image based on
Debian slim. The first run downloads a sentence bundle. Keep the named volume
for subsequent starts.

```sh
docker run --rm --name hitokoto \
  -p 127.0.0.1:8000:8000 \
  -v hitokoto-data:/data \
  hitokoto/api:latest
```

The container writes to `/data` as UID/GID 10001. Give each running instance
its own volume. Stop it with `docker stop hitokoto` before switching variants.

#### Docker image tags

All v3 images on [Docker Hub](https://hub.docker.com/r/hitokoto/api/tags)
support Linux on amd64 and arm64.

| Image | When to use it |
| --- | --- |
| `hitokoto/api:latest` | **Recommended for production.** Tracks the latest stable release on Debian slim. |
| `hitokoto/api:latest-alpine` | Use the latest stable release on lightweight Alpine Linux with musl. |
| `hitokoto/api:release` | Compatibility alias for `latest` on Debian. |
| `hitokoto/api:<version>` | Stay on a specific stable release on Debian. |
| `hitokoto/api:<version>-alpine` | Stay on a specific stable release on Alpine. |
| `hitokoto/api:alpha` | Test changes from `main` on Debian before release. |
| `hitokoto/api:alpha-alpine` | Test changes from `main` on Alpine before release. |

For `<version>`, use the release number without the leading `v`.
Pin the image digest for repeatable deployments.

For OTLP tracing, append `-telemetry` to a version, `latest` or `alpha` tag,
after `-alpine` if present. For example, use `hitokoto/api:3.2.0-telemetry`
or `hitokoto/api:3.2.0-alpine-telemetry`. Standard images such as
`hitokoto/api:3.2.0` omit OTLP.

Each push to `main` builds all four `alpha` images. These previews
can change between releases. Use a stable tag for production.

### Standalone binary

Download the [latest stable executable](https://github.com/hitokoto-osc/hitokoto-api/releases/latest)
for Linux or macOS (x64 or arm64) or Windows (x64). Check its SHA-256 against
`SHA256SUMS`. On Unix, run `chmod +x` on the file before starting it.
For macOS, check the release notes for Developer ID signing and notarization
status. Gatekeeper may block downloads without notarization.

### Build from source

With [rustup](https://rustup.rs/) installed, run these commands in the
repository root. The build uses the pinned toolchain and lockfile.

```sh
cargo build --release --locked --features sentry
HITOKOTO_SERVER__HOSTS=127.0.0.1 ./target/release/hitokoto-api
```

On Windows, use PowerShell after building.

```powershell
$env:HITOKOTO_SERVER__HOSTS = '127.0.0.1'
.\target\release\hitokoto-api.exe
```

For an offline trial, run `cargo run --release --locked -- -c crates/hitokoto-api/config.example.yml`
instead. The example uses the small [test bundle](tests/fixtures/bundle) in
this checkout. Use a separate data directory when changing sources.

### Try the API

Once the service reports `HTTP ready`, open a second terminal.

```sh
curl -fsS 'http://127.0.0.1:8000/ping'
curl -fsS 'http://127.0.0.1:8000/?c=k&encode=text'
curl -fsS 'http://127.0.0.1:8000/?c=a&c=b&min_length=10&max_length=30'
curl -fsS 'http://127.0.0.1:8000/status?coverage=1'
```

Enable local metrics with `HITOKOTO_MANAGEMENT__ENABLED=true` in either edition.
Starting with v3.2.0, either edition can also [push snapshots to Moe](docs/observability.md#push-snapshots-to-moe)
without opening a management port.
For traces, select the `-telemetry-` download or a `-telemetry` image and set
`HITOKOTO_TELEMETRY__EXPORTER=otlp`. Metrics and tracing are off by default.
See [Node observability](docs/observability.md) for Sentry settings,
reported data, sampling and Docker networking.

## Configuration

Set `HITOKOTO_DATA_DIR` to choose where to keep the configuration, snapshots,
logs and request history. The binary defaults to `data/` beside the executable.
It reads `config.yml` there unless you pass `-c <path>`. An empty host list
listens on all interfaces.

Keep the [YAML example](crates/hitokoto-api/config.example.yml) and
[JSON Schema](crates/hitokoto-api/config.schema.json) together for editor
completion. Replace the example's `sentences.local_dir` with your own bundle
directory or omit that field to sync from the remote mirror.

```yaml
# yaml-language-server: $schema=./config.schema.json
server:
  hosts: ["127.0.0.1"]
  port: 8000
sentences:
  integrity: required
```

This loopback configuration is for a standalone process. In Docker, use
the default container listeners and restrict the host port as shown above.
Environment variables override YAML. For example, `HITOKOTO_SERVER__PORT=8010`
sets `server.port`. Only the `.env` next to the selected YAML file is read.

## Documentation

| Guide | What it covers |
| --- | --- |
| [Migration from v2](docs/migration-rust.md) | Environment variables, volume layout, request history and rollback |
| [Development](docs/development/README.md) | Local setup, tests, configuration and troubleshooting |
| [Architecture](docs/development/architecture.md) | Request handling, index updates and storage ownership |
| [Rust conventions](docs/development/rust.md) | Code review, error handling and workspace checks |
| [Release builds](docs/spec/2026-12-18-rust-rewrite/tasks.md#release-builds) | Native targets, checksums and signing |
| [Container builds](docs/spec/2026-12-18-rust-rewrite/tasks.md#container-builds) | GNU and musl binaries, image tests and tags |

[License](LICENSE)
