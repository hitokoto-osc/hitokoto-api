# Node observability

**Official v3.1 binaries and images send error reports to Hitokoto's Sentry
project by default.** Set `HITOKOTO_SENTRY__ENABLED=false` to opt out before
startup. Local metrics and sampled request traces are independent and off
by default.
Set these options in the **process environment** before starting the service.
The application's own `.env` loader ignores them. File-based `management`,
`telemetry` and `sentry` sections are ignored with a warning, even when set
to false.
The retired process variables `HITOKOTO_TELEMETRY__DEBUG`,
`HITOKOTO_TELEMETRY__ERROR` and `HITOKOTO_TELEMETRY__PERFORMANCE` have
no effect. Setting any of them produces one warning on stderr without
printing their values. CLI help, version and offline statistics commands
do not start exporters or the management listener.

Every business response includes `X-Server-Id` even when observation is
disabled. Cross-origin clients can read it alongside `X-Request-Id`.
It uses the same `api_name` as the `server_id` in `/status` and `/snapshot`.
Use a public-facing ASCII identifier without surrounding whitespace.
Empty or invalid names fall back to `unallocated`. The value is informational
and must never be trusted for authentication.

## Choose a v3.1 build

| Artifact | Metrics and snapshots | Sentry | OTLP traces |
| --- | --- | --- | --- |
| Standard `hitokoto-api-<platform>` download | Yes | Yes | No |
| `hitokoto-api-telemetry-<platform>` download | Yes | Yes | Yes |
| `hitokoto/api:3.1.0` and `hitokoto/api:3.1.0-alpine` | Yes | Yes | No |
| `hitokoto/api:3.1.0-telemetry` and `hitokoto/api:3.1.0-alpine-telemetry` | Yes | Yes | Yes |

On Windows append `.exe`. The old `-sentry-` download is now the standard
edition. For a matching source build, use `cargo build --release --locked
--features sentry` or add OTLP with `--features sentry,otlp`.
Cargo's default features remain empty. Both editions keep the management
listener and OTLP exporter off until configured.

### Configure a container

Pass settings through Docker's `--env-file` or Compose's `environment`.
For the standard edition with error reporting disabled, run
`docker run --rm -e HITOKOTO_SENTRY__ENABLED=false hitokoto/api:3.1.0`.

For a telemetry node with all three facilities enabled, run the following
command with a local collector.

```sh
docker run --rm --name hitokoto -p 127.0.0.1:8000:8000 \
  -v hitokoto-data:/data \
  -e HITOKOTO_MANAGEMENT__ENABLED=true \
  -e HITOKOTO_SENTRY__ENVIRONMENT=production \
  -e HITOKOTO_TELEMETRY__EXPORTER=otlp -e HITOKOTO_TELEMETRY__SAMPLE_RATE=0.01 \
  hitokoto/api:3.1.0-telemetry
```

Check metrics with `docker exec hitokoto curl -fsS http://127.0.0.1:9108/metrics`.
The scraper and OTLP collector must share the node's network namespace.
For a Compose sidecar, use `network_mode: "service:api"` when the node service
is named `api`. Listen for OTLP HTTP on loopback port 4318 in that namespace.
Publishing port 9108 or joining the same bridge alone does not give another
container access to the loopback listener.

### Stage local development variants

From the repository root run `python tools/build-rust-variants.py`.
This stages two native executables in `target/variants/release/`
(with `.exe` on Windows). `hitokoto-api` omits the exporter and warns
if asked to export traces. `hitokoto-api-otlp` includes it via
`cargo build --release --locked --features otlp`. Both variants support
scraping and omit Sentry. Local staging does not sign or publish the binaries.

## Scrape a node

```sh
HITOKOTO_MANAGEMENT__ENABLED=true HITOKOTO_MANAGEMENT__PORT=9108 hitokoto-api
```

The extra HTTP listener binds only to `127.0.0.1`. The port defaults to 9108
and must be in 1–65535. A bind failure prevents startup. Both endpoints
accept GET only, use in-memory data and bypass business counters. The listener
has no authentication. Keep it in a trusted network namespace. For remote
collection use a private authenticated proxy with an explicit route allowlist.
Do not forward the management port through the public ingress.

### GET /metrics

The default format is Prometheus text 0.0.4. Send
`Accept: application/openmetrics-text; version=1.0.0` for OpenMetrics.
Scrape each instance independently and attach stable target labels at the agent.

| Metric | Meaning |
| --- | --- |
| `hitokoto_http_requests_total{route,code_class}` | Responses returned by the application, including preflight and error responses. |
| `hitokoto_site_requests_total{site}` | Process-only totals at the latest accounting tick, without restored or imported history. |
| `hitokoto_http_request_duration_seconds{route}` | Classic histogram through response construction. The body may still be in flight. |
| `process_start_time_seconds`, `process_resident_memory_bytes` | Startup timestamp and most recent process memory sample. |
| `hitokoto_bundle_updated_timestamp_seconds`, `hitokoto_bundle_sentences` | Timestamp and sentence count of the active bundle. |
| `hitokoto_requests_checkpoint_age_seconds` | Age of the last confirmed accounting cutoff, omitted until known. |

Routes are `sentence`, `ping`, `status`, `debug` and `unknown`. Requests to
`/favicon.ico` count as business traffic under `unknown`. Status classes
range from 1xx to 5xx. Sites use the exact Host match shared with accounting,
limited to configured names on the six-site status allowlist plus `other`.
Route and site totals describe the same traffic at different sample times.
Never add them together. The limit is 92 series per process.

Buckets end at 1, 3, 10, 25, 50, 100, 250 and 1000 ms, plus infinity.
Use the following query for P99 (replace 0.99 with 0.50 or 0.95 as needed).
Check the fraction above one second separately. The last finite boundary
limits quantile estimates for the overflow bucket.

```promql
histogram_quantile(0.99, sum by (le, route) (
  rate(hitokoto_http_request_duration_seconds_bucket[5m])
))
```

### GET /snapshot

Schema version 1 returns `server_id`, `version`, `server_status`, `requests`
with coverage, `pending_import`, `system_sampled_at_s`, `sample`, `anchors` and
`durable`. Preserve the source timestamps. Coverage is in seconds and
`server_status.hitokoto.last_updated` retains the public millisecond unit.

Each accounting sample pairs `lifetime` and `process` counts (`all` and
disjoint `sites`) from the same drain. A null sample means no observation is
ready. A null lifetime means historical host totals could not be reconciled.
`anchors` holds up to **12 observed UTC hour boundaries**, oldest first.
The sampler records ticks on the hour while the listener or snapshot push
is enabled.
A skipped tick, downtime or a partial second rounded up at shutdown cannot
supply an anchor. Twelve entries can span more than twelve hours. Check the
timestamps for gaps before using a series as continuous evidence.

Each anchor keeps the original sample fields and adds a nested `durable`
receipt from the first storage batch that covered it. The batch commits the
anchor, receipt, checkpoint and changed seconds together in redb. Only a
successful commit or verified write publishes an anchor. Restarting preserves
its instance, writer generation, counters and receipt, even though the new
process starts with a fresh generation and zero process counts. Existing
databases without anchors start with an empty list. A completed Redis import
or explicit JSON import clears evidence from the previous baseline.

Archive these records outside the node. They preserve cutover evidence
across a six-hour polling outage when the node observes the boundaries.
They cannot fill gaps in the underlying metrics.

Match the configured node, `instance_id`, `generation`, `sample_seq` and
`sampled_at_s`. Use the top-level `durable` for the live sample and the
individual `anchors[].durable` for historical samples. Require complete
coverage, a non-null lifetime, no pending import and a receipt for the same
generation with `through_sample_seq >= sample_seq` and
`last_second >= sampled_at_s`. The receipt's `sequence` is the storage batch
number. A live sample can be newer than the last confirmed write.

## Push snapshots to Moe

Snapshot push is opt-in in builds containing this feature (after v3.1).
It works without a listening management port. Enable the loopback listener
separately if a local agent such as vmagent also scrapes `/metrics`.

```sh
HITOKOTO_MANAGEMENT__PUSH_URL=https://ingest.example.org \
HITOKOTO_MANAGEMENT__PUSH_TOKEN_FILE=/run/secrets/moe.token \
HITOKOTO_MANAGEMENT__PUSH_INTERVAL_SECS=6 hitokoto-api
```

Pass all settings in the process environment. Without `PUSH_URL` the worker
stays off. Use a base origin with an optional port and trailing slash.
Credentials, paths, queries and fragments are rejected. Use HTTPS for a
public collector. Plain HTTP is restricted to localhost, loopback, RFC 1918
IPv4 or unique-local IPv6 literals. Use it only over a trusted network
or encrypted tunnel, for example `http://127.0.0.1:18082` for a local
EasyTier port forward or `http://10.1.2.3:8082` on a private network.

Set exactly one of `HITOKOTO_MANAGEMENT__PUSH_TOKEN_FILE` and
`HITOKOTO_MANAGEMENT__PUSH_TOKEN`. Prefer a read-only file shared with
vmagent. Store only the raw node token (at most 4096 bytes including
whitespace). The worker opens and trims the file for every attempt.
Replace the file atomically for rotation. A missing, unreadable or invalid
file skips that attempt without reusing an old credential. A fixed token
requires restarting to rotate. Invalid startup settings fail configuration.

Every 6 seconds (configurable from 1 to 15), the worker sends the same
schema as `GET /snapshot` in a JSON POST to `/ingest/v1/snapshot` with
`Authorization: Bearer <token>`. It waits for a sample and the first
confirmed checkpoint, so the first POST can take longer than one interval.
There is one request at a time, with a 512 KiB payload limit, a 2-second
connect timeout and a 5-second overall deadline. Redirects and environment
proxies are disabled. Only 2xx succeeds. Failures log a warning and the
next interval uses a newer sample. There is no backlog or replay.

On graceful shutdown the node cancels any in-flight push, drains HTTP
requests and waits for the next real accounting tick (up to one second).
After confirming the final write it makes one last attempt with a 3-second
deadline. A clock rollback that prevents a fresh tick suppresses the final
POST while preserving cumulative counts on disk.

## Sample server spans

Use a build with OTLP support and a local collector listening on
`http://127.0.0.1:4318/v1/traces`.

```sh
HITOKOTO_TELEMETRY__EXPORTER=otlp HITOKOTO_TELEMETRY__SAMPLE_RATE=0.01 hitokoto-api
```

The exporter defaults to `off`. When enabled, the default probability is 0.01.
Zero disables tracing and one samples every business request. Invalid options,
`OTEL_SDK_DISABLED=true` or OTLP header overrides disable export. Legacy
flags, incoming tracing headers and log filters cannot enable sampling.
The application controls sampling and the destination directly. Configure
remote authentication and routing at the collector.

A sampled request creates one independent server span. Only the bounded
method, route class, matched template, status code and error type are eligible.
A server error sets ERROR. A cancelled request has no invented status.
Request identifiers, raw paths, headers and general events are excluded.
Sampling has no effect on the histogram.

A bounded 2048-span queue sends batches of up to 256 spans every second over
HTTP/protobuf. Slow or unavailable collectors may lose spans. Export never
waits on the request path. Shutdown allows up to three seconds to flush after
HTTP drains.

## Report errors to Sentry

The client starts only in server mode after configuration succeeds.
With the `sentry` feature, omitting the DSN selects the public Hitokoto
project (5768310 at `o673612.ingest.us.sentry.io`). An empty DSN, a zero
sample rate or `HITOKOTO_SENTRY__ENABLED=false` prevents client and worker
initialization and all Sentry network requests. Set the switch explicitly
in tests and offline installations.

| Process variable | Behavior |
| --- | --- |
| `HITOKOTO_SENTRY__ENABLED` | `true` (default) or `false`. Setting `false` takes precedence over all other Sentry settings. |
| `HITOKOTO_SENTRY__DSN` | Supply an HTTPS project DSN to override the default. Set it to an empty string to disable reporting. Private keys, query strings and fragments are rejected. |
| `HITOKOTO_SENTRY__ENVIRONMENT` | Set `production`, `staging` or `development` (default). Use separate projects to isolate environments. |
| `HITOKOTO_SENTRY__SAMPLE_RATE` | Error probability from 0 to 1, default 1. Zero disables the client. This also applies to panics. |

Invalid settings disable reporting. Generic Sentry environment variables,
upstream sampling headers and log levels do not control this client.
Tracing, profiling and sessions are disabled. Delivery uses direct HTTPS
with certificate verification, no proxy, no redirects and no retries.
The receiver can see the node's egress IP. Use an approved receiver and
review its retention and privacy settings before starting the service.

The service reports panics (including caught panics), unexpected business
5xx responses and the first internal fault that stops the service. It
excludes 4xx responses, the legacy charset error, the development crash
response, management responses and recoverable retries. A task panic
reaching the supervisor does not produce another event.

Each event carries a fixed exception title, classification, release and
environment. The reporting thread uses the [Sentry debug image API](https://docs.rs/sentry-debug-images/0.49.6/sentry_debug_images/)
to identify the executable by a code address. It keeps only that image in
`debug_meta`, replaces local filenames with fixed package names and omits
unrelated libraries. The faulting thread unwinds up to 64 native frames
without resolving symbols. Only instruction addresses inside that image
can reach the exception stacktrace. An async stack covers the current poll.
It cannot reconstruct tasks that scheduled the work.

The `stack_source` tag is `origin` for a panic hook or serialization failure,
`boundary` for an unexpected response or service failure, and `unavailable`
if no usable frame or image ID remains. In the last case the report omits
both stack and image. Reports exclude error text, panic payloads, request
data, logs, thread details, local symbols and absolute paths. HTTP errors
group by category and route, plus status for unclassified responses. Fatal
errors group by subsystem and reason. The panic fingerprint combines the
application category with Sentry's default grouping of the symbolicated stack.

The worker prioritizes eight panic and fatal slots over 128 ordinary slots.
In a rolling minute it allows five attempts per ordinary fingerprint and
60 overall, reserving eight for severe failures. It also honors
[receiver rate limits](https://develop.sentry.dev/sdk/foundations/transport/rate-limiting/).
Each attempt has a one-second timeout. Once the service drains, the worker
gets up to two additional seconds to finish. Overload, network failures
and abrupt exit can lose reports. Use full metrics for alerts.

To disable Sentry, set `HITOKOTO_SENTRY__ENABLED=false` in the process
environment and restart the service. You can also set
`HITOKOTO_SENTRY__DSN=""` or `HITOKOTO_SENTRY__SAMPLE_RATE=0` and restart.
Removing a custom DSN alone restores the default Hitokoto Sentry project
and leaves error reporting enabled.

### Match release symbols

Keep the `<binary-stem>-symbols.zip` from the **same tag, platform and
feature variant** as the executable. Verify both against `SHA256SUMS`.
Linux archives contain a separate `.debug` file, macOS archives a `.dSYM`
bundle and Windows archives an MSVC `.pdb`. The executable retains its
debug identifier. The symbol archives are public release assets and can
contain build paths, function names and line information. They are not
required on the running node.

The tag workflow attaches both variants' archives to the GitHub release
draft. Set the repository secret `SENTRY_AUTH_TOKEN` and the repository
variables `SENTRY_ORG` and `SENTRY_PROJECT` for automatic upload. The
latter two also accept repository secrets if the variables are unset.
Pull requests never upload to Sentry. If any setting is absent the upload
is skipped. A configured upload failure is visible in the symbols job and
does not prevent draft creation. The job uses a checksum-pinned
[Sentry CLI](https://github.com/getsentry/sentry-cli/releases/tag/3.8.4)
and does not request source bundles.

For a custom deployment, run `python tools/stage-rust-release.py <platform>`
on the target OS with its native build tools. Use the executable and archive
from `preview/` together. With the destination configured in a trusted
environment, run `sentry-cli debug-files upload <archive>`. Rebuilding the
same version can change its debug ID. An unmatched event can show raw
addresses until the receiver has the corresponding symbols.
