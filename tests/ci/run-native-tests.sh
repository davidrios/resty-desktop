#!/usr/bin/env bash
# Lints and tests the native app (crates/resty-mitsuami), headless, on a Linux amd64 runner with the
# GTK 4 and libadwaita development files. Its end-to-end tests skip themselves without a restic, so
# this brings one: the latest that run-restic-tests.sh uses.
set -euo pipefail

version=0.20.0
sha256=0ccd9fa7885074a24603b051e01bf9bd8b5e45d6a1791e9d9887e9e9372107f7

dir="${RUNNER_TEMP:-/tmp}/restic-native"
mkdir -p "$dir"
curl -sSfL --retry 3 -o "$dir/restic.bz2" \
  "https://github.com/restic/restic/releases/download/v$version/restic_${version}_linux_amd64.bz2"
echo "$sha256  $dir/restic.bz2" | sha256sum -c -
bunzip2 -f "$dir/restic.bz2"
chmod +x "$dir/restic"
export PATH="$dir:$PATH"
restic version

manifest=crates/resty-mitsuami/Cargo.toml
cargo clippy --locked --manifest-path "$manifest" --all-targets -- -D warnings
cargo test --locked --manifest-path "$manifest"
