#!/usr/bin/env bash
# Install only for subsequent steps on the Ubuntu x64 runner.
set -euo pipefail
version=2.14.2
sha256=fa21e2fc70046fcfd0e43e5e4613873ab799aff3d9dc8559c00d31b270e417d0
dest=$(mktemp -d "$RUNNER_TEMP/cliff.XXXXXXXX")
cd "$dest"
curl -fsSL --retry 3 "https://github.com/orhun/git-cliff/releases/download/v$version/git-cliff-$version-x86_64-unknown-linux-musl.tar.gz" -o cliff.tar.gz
echo "$sha256  cliff.tar.gz" | sha256sum --check -
tar -xzf cliff.tar.gz --strip-components=1 "git-cliff-$version/git-cliff"
./git-cliff --version
echo "$dest" >> "$GITHUB_PATH"
