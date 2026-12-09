#!/bin/bash
set -euo pipefail

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo"
export MACOSX_DEPLOYMENT_TARGET=14.0
# Keep the bundled executable independent of Cargo's shared target directory.
export CARGO_TARGET_DIR="$repo/target"
output="$CARGO_TARGET_DIR/desktop-sidecar"
mkdir -p "$output"

case "${TAURI_ENV_TARGET_TRIPLE:?run this hook through tauri build}" in
  universal-apple-darwin)
    for target in aarch64-apple-darwin x86_64-apple-darwin; do
      cargo build --release --locked -p relay-cli --target "$target"
    done
    lipo -create "$CARGO_TARGET_DIR"/{aarch64,x86_64}-apple-darwin/release/relay -output "$output/relay"
    ;;
  aarch64-apple-darwin|x86_64-apple-darwin)
    cargo build --release --locked -p relay-cli --target "$TAURI_ENV_TARGET_TRIPLE"
    cp "$CARGO_TARGET_DIR/$TAURI_ENV_TARGET_TRIPLE/release/relay" "$output/relay"
    ;;
  *) exit 1 ;;
esac
codesign --force --sign - "$output/relay"
