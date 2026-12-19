# Fixture sentence bundles

These bundles were generated from sentences-bundle **v1.0.1400** using the
[v2 fixture generator](https://github.com/hitokoto-osc/hitokoto-api-node/blob/cf5f71708622a12281c2e0178867dc654aee1b33/packages/test-fixtures/scripts/make-bundle.ts).
Keep the original bytes.

The files are byte-exact (`.gitattributes` turns off EOL conversion): the `v1.0.1` digests and the payload comparisons depend on it.

| Directory     | Protocol | `bundle_version` | Content                                                                           |
| ------------- | -------- | ---------------- | --------------------------------------------------------------------------------- |
| `v1.0.0/`     | 1.0.0    | 1.0.1400         | 46 sentences, all 12 categories                                                   |
| `v1.0.1/`     | 1.0.1    | 1.0.1401         | same, but category `l` is empty (43 sentences); `sha256` + `size` on every record |
| `bad/<name>/` | —        | —                | broken bundles, see below                                                         |

## Categories (`v1.0.0` and `v1.0.1`)

Every category starts with its first 3 sentences (by id) of length ≤ 25. Sentences inside a file are sorted by length.

| Key     | Lengths                          | Covers                                                                                                                         |
| ------- | -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| a       | 11, 15, 22, 28, 38, 68           | `<A-RCV>` (Go escape `\u003c`/`\u003e`), the only 38 in `[35,40]`, a 68 for `[50,100]`                                         |
| b       | 8, 8, 21, 45                     | length range `[8,45]` overlaps `[35,40]` but has nothing in it: the "spurious 400" (doc#79 Q14)                                |
| c       | 10, 16, 19, 20, 36, 84, 255      | `&` (Go escape `\u0026`), the longest sentence of v1.0.1400 (255)                                                              |
| d       | 13, 16, 25, 30                   | a sentence of exactly 30 (the default `max_length`)                                                                            |
| e       | 14, 20, 25, 25                   | synthetic id 990001: emoji (astral code points)                                                                                |
| f       | 8, 19, 21, 22                    | synthetic id 990002: U+2028 (Go escape `\u2028`)                                                                               |
| g       | 7, 8, 12, 16                     | `ypy&zyd&ym&ygy` in `from`                                                                                                     |
| h, i, j | 3 sentences                      | —                                                                                                                              |
| k       | 20                               | exactly one sentence: `?c=k` always returns the same body                                                                      |
| l       | v1.0.0: 14, 16, 24; v1.0.1: none | empty category in v1.0.1 only (newer timestamp): the 1.x sync rejects an empty category, and the tests' core syncs from v1.0.0 |

v1.0.1400 has no sentence with U+2028 or emoji, so those two are synthetic (`creator: "fixture"`).

With these lengths, `min_length=35&max_length=40` can pick `a`, `b` or `c`; `b` has no sentence in range, so the Rust index excludes it before sampling. `min_length=50&max_length=100` only matches `a` and `c`, both of which have sentences in range.

## Broken bundles (`bad/`)

Rust rejects each bundle without publishing it. The codes below identify the original fixture errors.

| Name                   | Base   | Change                                          | Code                  |
| ---------------------- | ------ | ----------------------------------------------- | --------------------- |
| `integrity-mismatch`   | v1.0.1 | `sentences/a.json`: one byte changed, same size | `IntegrityMismatch`   |
| `size-mismatch`        | v1.0.1 | `sentences/a.json`: one extra byte              | `SizeMismatch`        |
| `unsupported-protocol` | v1.0.0 | `protocol_version: 1.1.0`                       | `UnsupportedProtocol` |
| `invalid-record-path`  | v1.0.0 | record `a` points to `../sentences/a.json`      | `InvalidRecordPath`   |
| `type-mismatch`        | v1.0.0 | first sentence of `a.json` has `type: "b"`      | `TypeMismatch`        |
| `truncated`            | v1.0.0 | `sentences/a.json` cut in half                  | `UnexpectedEof`       |
