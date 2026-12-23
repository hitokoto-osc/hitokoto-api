# Node observability

Local metrics, sampled request traces and error reports are independent
and off by default.
Set these options in the **process environment** before starting the service.
The application's own `.env` loader ignores them. File-based `management`,
`telemetry` and `sentry` sections are ignored with a warning, even when set
to false.
The retired process variables `HITOKOTO_TELEMETRY__DEBUG`,
`HITOKOTO_TELEMETRY__ERROR` and `HITOKOTO_TELEMETRY__PERFORMANCE` have
no effect. Setting any of them produces one warning on stderr without
printing their values. CLI help, version and offline statistics commands
start neither facility.

Every business response includes `X-Server-Id` even when observation is
disabled. Cross-origin clients can read it alongside `X-Request-Id`.
It uses the same `api_name` as the `server_id` in `/status` and `/snapshot`.
Use a public-facing ASCII identifier without surrounding whitespace.
Empty or invalid names fall back to `unallocated`. The value is informational
and must never be trusted for authentication.

## Build both variants

From the repository root run `python tools/build-rust-variants.py`.
This stages two native executables in `target/variants/release/`
(with `.exe` on Windows). `hitokoto-api` omits the exporter and warns
if asked to export traces. `hitokoto-api-otlp` includes it via
`cargo build --release --locked --features otlp`. Both variants support
scraping. Local staging does not sign or publish the binaries.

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
The sampler records only ticks on the hour while management is enabled.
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

## Sample server spans

Use the OTLP binary with a local collector listening on
`http://127.0.0.1:4318/v1/traces`.

```sh
HITOKOTO_TELEMETRY__EXPORTER=otlp HITOKOTO_TELEMETRY__SAMPLE_RATE=0.01 hitokoto-api-otlp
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

Build with `cargo build --release --locked --features sentry`. Use
`--features otlp,sentry` to include both exporters. The standard and OTLP
release artifacts do not include Sentry. The client starts only in server
mode after configuration succeeds.

| Process variable | Behavior |
| --- | --- |
| `HITOKOTO_SENTRY__DSN` | Supply an HTTPS project DSN through the service secret store. Omit it to disable reporting. Private keys, query strings and fragments are rejected. |
| `HITOKOTO_SENTRY__ENVIRONMENT` | Set `production`, `staging` or `development` (default). Use separate projects to isolate environments. |
| `HITOKOTO_SENTRY__SAMPLE_RATE` | Error probability from 0 to 1, default 1. Zero disables the client. This also applies to panics. |

Invalid settings disable reporting. Generic Sentry environment variables,
upstream sampling headers and log levels do not control this client.
Tracing, profiling and sessions are disabled. Delivery uses direct HTTPS
with certificate verification, no proxy, no redirects and no retries.
The receiver can see the node's egress IP. Use an approved receiver and
review its retention and privacy settings before enabling reports.

The service reports panics (including caught panics), unexpected business
5xx responses and the first internal fault that stops the service. It
excludes 4xx responses, the legacy charset error, the development crash
response, management responses and recoverable retries. A task panic
reaching the supervisor does not produce another event.

Each event carries a fixed exception title and classification, release,
environment and up to eight application frames. These frames record observed
call boundaries, not a native backtrace. `stack_source` distinguishes an
observed origin, a boundary and an unavailable stack. Explicit fingerprints
group by stable error category and subsystem or route. Unclassified HTTP
errors also include the numeric status. Line numbers and release changes
do not split groups. Reports exclude raw error text, panic payloads, request
data, logs, thread details and absolute paths.

The worker prioritizes eight panic and fatal slots over 128 ordinary slots.
In a rolling minute it allows five attempts per ordinary fingerprint and
60 overall, reserving eight for severe failures. It also honors
[receiver rate limits](https://develop.sentry.dev/sdk/foundations/transport/rate-limiting/).
Each attempt has a one-second timeout. Once the service drains, the worker
gets up to two additional seconds to finish. Overload, network failures
and abrupt exit can lose reports. Use full metrics for alerts. To roll back,
remove the DSN and restart the process.
