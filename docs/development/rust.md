# Rust code style

Follow the [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html)
and the community conventions it references for handwritten services, tests,
examples and build scripts. Apply Chrome or Fuchsia rules only in those
environments. Regenerate generated files with their owning tool.

## Review checklist

| Area | What to check |
| --- | --- |
| Modules and names | Keep declarations and necessary re-exports in parent modules. Implement types in leaves, such as `SentenceBundle` in `sentence_bundle.rs`. Avoid glob imports. Import types directly and qualify module functions. |
| APIs | Model policies as `IntegrityMode::{Required, Auto}`. Name fields for offsets and ranges. Introduce a trait for shared behavior or replaceable implementations. |
| Ownership | Borrow `&IndexedSentences` and slices for queries. Share an `Arc` across threads and pass borrows within a request. Never clone an index to read it. |
| Errors | Return `Result` for expected failures and `Option` for an ordinary miss. Match variants, preserve causes and explain assertions about internal invariants. Never panic or `unwrap()` on external input, configuration or I/O. |
| Public documentation | Describe inputs, units, errors and edge cases. Explain inclusive bounds, repeated category weights and misses for `pick`. Specify publication preconditions and cancellation boundaries. |

## Project conventions

- Use Rust 2024 and stable rustfmt. The pinned parser needs Rust 1.100 or
  later. Verify the full dependency graph in CI before claiming a minimum
  toolchain. Commit the toolchain pin and `Cargo.lock`.
- Use Tokio for async I/O. Release synchronous locks, temporary ArcSwap guards
  and thread-local random generators before `.await`. Bound blocking work for
  expensive sorts and encoding. Only the sync coordinator commits candidates.
- Prefer safe Rust. Define errors in the module that owns the operation. Map
  them to compatible public responses at the HTTP boundary.
- Inject clocks, randomness, temporary directories and fake upstreams. Use
  synchronization points to force update interleavings and check what old
  and new readers see. Keep tests off production services.

## Parse values at the boundary

Parse input once and pass the resulting type through the application.
Use `IpAddr` for an IP address and `SocketAddr` for an address with a port.
Use `u16` for a port when zero is valid and `NonZeroU16` when it is forbidden.
Keep raw strings at the input boundary.

When a standard type cannot express a domain rule, use a newtype with a
private field and a checked constructor, `FromStr` or `TryFrom`. For example,
enforce port policy in `Port`, identifier syntax in `ServerId` and the finite
range `0.0..=1.0` in `SampleRate`. Accept these types in downstream APIs so
callers cannot bypass the checks.

Define each fixed string once in the module that owns its meaning. Never
repeat magic string literals for fallback buckets such as `"other"`, site
labels, storage keys, table names or protocol tags. Share a named `const`
with the narrowest visibility that works, using `pub(crate)` for crate-wide
values. For a closed set, parse into an enum or a checked newtype with
`FromStr`, `TryFrom` or a domain-specific parser at the boundary. Match
variants internally and keep the wire spelling in one place. Use the same
definitions in tests and fixtures.

For closed enums, prefer `strum` derives. Use `VariantArray` for a static
slice of variants or `EnumIter` for iteration. Use `AsRefStr` for borrowed
labels, `IntoStaticStr` for static labels and `EnumString` for parsing.
Set the wire format once with `#[strum(serialize_all = "snake_case")]` or
a per-variant `serialize` attribute. Avoid hand-written `const ALL` arrays
and duplicate `match` tables for string conversions.

## Security-sensitive code

Prefer mature, audited crates for authentication, cryptography, CSRF
protection and constant-time comparisons. Use their supported primitives
and verification APIs. Do not implement these operations by hand.

## HTTP responses and data models

- Define known fields in Rust structs and derive `Serialize`. Use typed enums
  for alternatives and typed maps for variable keys such as hostnames.
  Do not assemble known HTTP payloads or internal models with
  `serde_json::Value`, `json!()`, dynamic `any` or `object` values, or untyped
  maps. Keep genuinely open-ended data at the boundary that requires it.
- Build responses with typed wrappers that implement `IntoResponse`.
  Prefer a builder such as
  `JsonResponse::new(body).with_status(status).with_query(query)`.
  Return the wrapper from the handler. Keep serialization, content type,
  cache policy, JSONP and charset conversion in the wrapper. Do not assemble
  a bare `Response` or pair a header tuple with `body.to_string()` in a handler.
- Return `Result<T, E>` from fallible handlers. Both the success type and
  the error type must implement `IntoResponse`. For example, return
  `Result<NoStoreJson<Snapshot>, ManagementError>` from `/snapshot`. Map
  errors to status codes and sanitized bodies in the error implementation.
- Test the serialized contract, including omitted fields, explicit `null`,
  and empty objects and arrays. Preserve existing response headers on
  success and error paths.

## Model errors with snafu

Derive `Debug, Snafu` for module error enums. Match variants to decide what
to do. Include only the operation and safe context in `Display`. Preserve the
source for diagnostics and keep full error chains out of routine logs.

| Boundary | Decision |
| --- | --- |
| `config` and `logging` | Distinguish file, format, validation and setup failures with `ConfigError` and `LogError`. Avoid blind startup retries. Report once to stderr before logging is available. |
| `index` and `sentence_bundle` | Use `IndexError` for capacity, duplicate keys and empty bundles. Add parsing, integrity and build stages in `LoadError`. Pass a query miss to HTTP as `None`. |
| `bootstrap` | Preserve the first fatal `Error` until the supervisor drains tasks. Use stable `code()` values such as `bundle`, `listener_task` and `drain_timeout`. Never parse prose to decide retries. |
| `http` | Centralize 400, 404, 405, 413 and sanitized 5xx in `HttpError::into_response`. Preserve both length messages and JSONP. Keep even echoed malformed JSON out of logs. |
| Sync | Let the coordinator back off on transient failures. Discard invalid candidates and retain the active copy. A healthy same-version skip can return `Ok(None)`. |

Use `ResultExt::context` at the failing operation, `with_context` for lazy
context and `ensure!` for preconditions. In the bundle adapter, retain the
parser source and check the final summary after consuming the stream.

```rust
use snafu::{ResultExt as _, ensure};

let source = Bundle::open(FsSource::new(root), OpenOptions::default())
    .await
    .context(ParseSnafu { stage: "manifest" })?;
// Drain the category stream before checking its summary.
ensure!(stream.summary().is_some(), IncompleteSnafu);
```

Log once where the failure is handled. Avoid logging at every `map_err` or
returning `format!("{error:?}")` to a client. For requests log only the ID,
method, route template, status and elapsed time. Keep raw configuration,
environment values, full URIs, bodies and credentials out of logs and telemetry.
Assert the domain variant, public status and exact bytes. Check that marked
inputs never appear in errors or logs and that final file logs flush at exit.

## Workspace checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
```

[Rust CI](../../.github/workflows/rust.yml) runs these checks. For observable
changes run the relevant [black-box and failure tests](../spec/2026-12-18-rust-rewrite/tasks.md).
See [architecture](architecture.md) for dependency direction.
