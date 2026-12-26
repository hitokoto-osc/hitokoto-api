# Migrate from v2 to Hitokoto API v3 (Rust)

**Rename environment variables before starting v3.** Rust ignores
unprefixed v2 overrides. Losing `server.hosts` can expose the service on every
interface. Losing `sentences.local_dir` can send an offline installation to a
remote mirror. Check the service manager, Compose file, container environment
and the `.env` next to your chosen configuration file.

See [hitokoto-api-node](https://github.com/hitokoto-osc/hitokoto-api-node) for the v2 source.
Keep a backup of the v2 executable, configuration, environment and data.
Rehearse the change on a copy with its own port. Stop the active writer before
copying live data, migrating totals or switching versions. The NetEase Cloud
Music extension is unavailable in v3. Remove the old `telemetry` block.
[Metrics, Sentry errors and OTLP traces](observability.md) use independent
process environment variables. None inherit v2 settings. Official v3.2
builds report errors to Hitokoto by default. For an offline deployment or
to opt out, set `HITOKOTO_SENTRY__ENABLED=false` in the process environment
before starting the new version. Metrics and tracing remain off by default.

## Move a container deployment

**Save your v2 image digest for rollback before pulling `latest` or `release`.**
We recommend `hitokoto/api:latest` for stable Debian deployments.
`hitokoto/api:release` is a compatibility alias for the same image.
Use `hitokoto/api:latest-alpine` for stable Alpine deployments.
See [Docker image tags](../README.md#docker-image-tags) to pin a release
or test a build from `main`.

1. Stop the v2 writer. Copy the volume mounted at `/usr/src/app/data` into a
   separate v3 volume. Keep the original for rollback. Make the copy
   writable by UID/GID 10001 and mount it at `/data` in the Rust container.
2. Start with the [Debian or Alpine build](spec/2026-12-18-rust-rewrite/tasks.md#container-builds)
   for the host architecture. Keep the root filesystem read-only and pass
   the renamed settings below. For a published Docker port, bind the service
   to the container interfaces and restrict access at the host port mapping.
   For offline use, bind the bundle read-only at a separate path and set
   `HITOKOTO_SENTENCES__LOCAL_DIR` to that path inside the container.
3. To switch between Debian and Alpine on one host, stop the old container
   with SIGTERM and wait for exit 0. Reuse the same `/data` volume with the
   other variant. Check the active bundle and counters before routing traffic.
   When rolling back to v2, follow the [export procedure](#roll-back-safely)
   and restore its mount path and environment.

## Map environment variables

YAML keeps its nesting and field names. Prefix process and `.env` overrides with
`HITOKOTO_`, separate levels with `__` and keep single underscores within names.

| v2 variable | Rust variable | Example |
| --- | --- | --- |
| `server.hosts` | `HITOKOTO_SERVER__HOSTS` | `127.0.0.1,::1` |
| `server.port` | `HITOKOTO_SERVER__PORT` | `8000` |
| `server.compress_body` | `HITOKOTO_SERVER__COMPRESS_BODY` | `true` |
| `workers` | `HITOKOTO_WORKERS` | `2` |
| `api_name` | `HITOKOTO_API_NAME` | `sh-01` |
| `dev` or `DEV` | `HITOKOTO_DEV` | `false` |
| `json_logging` | `HITOKOTO_JSON_LOGGING` | `true` |
| `sentences.local_dir` | `HITOKOTO_SENTENCES__LOCAL_DIR` | `/srv/sentences` |
| `sentences.sync_cron` | `HITOKOTO_SENTENCES__SYNC_CRON` | `1 */30 * * * *` |
| `requests.hosts` | `HITOKOTO_REQUESTS__HOSTS` | `["v1.hitokoto.cn","api.hitokoto.cn"]` |
| `requests.save_interval_ms` | `HITOKOTO_REQUESTS__SAVE_INTERVAL_MS` | `10000` |
| `redis.host` | `HITOKOTO_REDIS__HOST` | `redis` |
| `redis.port` | `HITOKOTO_REDIS__PORT` | `6379` |

For a local test, place this `.env` beside the selected `config.yml` and run
from the repository root. Replace the fixture path for a deployment.

```dotenv
HITOKOTO_SERVER__HOSTS=127.0.0.1
HITOKOTO_SERVER__PORT=8010
HITOKOTO_SENTENCES__LOCAL_DIR=tests/fixtures/bundle/v1.0.1
HITOKOTO_REQUESTS__HOSTS='["v1.hitokoto.cn","api.hitokoto.cn"]'
HITOKOTO_DEV=false
```

- Both host lists accept comma-separated values or JSON arrays of double-quoted
  strings. Arrays replace the entire list. An empty `server.hosts` binds all
  interfaces. An empty `requests.hosts` still counts global traffic.
- Booleans accept `true`, `false`, `1` and `0`. Integers must fit the field's
  range. Text preserves leading zeros. Remove a variable to clear an override.
  The literal `undefined` no longer removes a setting. Keep Redis credentials
  in protected configuration or environment variables.
- Select the file with `-c/--config_file`. In descending precedence, settings
  come from the process environment, explicit `-D/--dev`, adjacent `.env`,
  YAML and built-in defaults. Use `HITOKOTO_DEV=false` to force production mode.
  `HITOKOTO_DATA_DIR`, `HITOKOTO_NO_UPDATE_CHECK`, `HITOKOTO_BANNER` and
  `HITOKOTO_TEST_*` are separate process controls.
- The CLI also accepts `-v/--version`, `-h/--help` and the two offline commands
  below. Arbitrary switches such as `--server.port 8010` fail at startup.
  Use `HITOKOTO_SERVER__PORT=8010` or edit the YAML instead.

## Switch versions and verify history

1. Stop v2. Preserve `sentences/` and `requests.json` in the data directory.
   Point `HITOKOTO_DATA_DIR` to it. On first creation of `requests.redb` the
   service imports the JSON totals. Repair invalid JSON before retrying.
   Historical totals never populate recent windows.
2. If JSON is absent and `redis.host` is set, the service reads two legacy
   keys in the background. It honors `redis.port`, `redis.database`,
   `redis.username` and `redis.password`. During an outage quotes still work,
   and `/status` reports local totals with `X-Hitokoto-History: pending`.
   Restore connectivity and restart. The importer merges the old baseline
   with new requests and records completion in the same transaction.
3. Check the actual listener, port, bundle source, `/ping`, `/` and `/status`
   before routing traffic. Compare totals with v2 and wait for any pending
   import to finish. Recalibrate memory alerts for process RSS in MiB.
   See [status and persistence](development/README.md#status-and-persistence).

## Roll back safely

Stop Rust cleanly and keep the same `HITOKOTO_DATA_DIR`. Run
`hitokoto-api --export-requests` and verify success before starting v2.
A pending Redis import blocks export. Restore the v2 configuration and
environment, including its original [Compose keys](https://developer.hitokoto.cn/sentence/deploy.html).

To return to Rust, stop v2 and run `hitokoto-api --import-requests` with the
latest `requests.json` before restarting. This replaces absolute totals and
rejects decreases. Both commands work offline without listeners or bundle sync.
Retain the original files if a lock, format or corruption error occurs.

## Enable editor validation

Place [config.schema.json](../crates/hitokoto-api/config.schema.json) beside
`config.yml`. Copy the [example](../crates/hitokoto-api/config.example.yml)
or add this first-line comment in a
[YAML Language Server editor](https://github.com/redhat-developer/yaml-language-server#using-a-modeline).

```yaml
# yaml-language-server: $schema=./config.schema.json
server:
  hosts: ['127.0.0.1']
  port: 8000
```

The path is relative to the YAML file. Editors that support inline association
can also use a top-level `$schema: ./config.schema.json`. The server does not
load the schema. Use native integers, booleans and arrays in YAML. Quote text
such as `api_name: '00123'`. Editors flag misspellings and v2-only fields even
though the runtime ignores unknown fields for compatibility. Environment values
still follow the text rules above.
