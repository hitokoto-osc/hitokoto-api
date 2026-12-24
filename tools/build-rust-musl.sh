#!/usr/bin/env bash
# Native Linux only. Keep this image-only binary outside preview/ and SHA256SUMS.
set -euo pipefail
case "$(uname -sm)" in
  'Linux x86_64'|'Linux aarch64') target="$(uname -m)-unknown-linux-musl" ;;
  *) echo 'Use a native Linux x86_64 or aarch64 runner' >&2; exit 1 ;;
esac
compiler=$(command -v musl-gcc)
rustup target add "$target"
key=${target//-/_}
export "CC_${key}=$compiler" "CARGO_TARGET_${key^^}_LINKER=$compiler"
cargo build --locked --release --features sentry,otlp --target "$target"
binary="target/$target/release/hitokoto-api"
headers=$(readelf -lW "$binary")
dynamic=$(readelf -dW "$binary")
if [[ $headers == *INTERP* || $dynamic == *NEEDED* ]]; then
  echo 'The Alpine executable must be statically linked' >&2
  exit 1
fi
"$binary" --version
