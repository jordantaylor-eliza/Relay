#!/usr/bin/env bash
# Download the pinned TLA+ tools jar (TLC model checker) and verify its checksum.
# The jar is gitignored; run.sh calls this script when the jar is missing.
set -euo pipefail

VERSION="v1.7.4"   # "The Xenophanes release", latest stable as of Dec 2026
SHA256="936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88"
URL="https://github.com/tlaplus/tlaplus/releases/download/${VERSION}/tla2tools.jar"

here="$(cd "$(dirname "$0")" && pwd)"
dest="$here/tools/tla2tools.jar"
mkdir -p "$here/tools"

if [[ -f "$dest" ]] && echo "$SHA256  $dest" | shasum -a 256 -c - >/dev/null 2>&1; then
  echo "tla2tools.jar $VERSION already present and verified"
  exit 0
fi

tmp="$(mktemp "$here/tools/tla2tools.XXXXXX")"
trap 'rm -f "$tmp"' EXIT
curl -fsSL -o "$tmp" "$URL"
if ! echo "$SHA256  $tmp" | shasum -a 256 -c - >/dev/null 2>&1; then
  echo "checksum mismatch for $URL" >&2
  echo "expected $SHA256" >&2
  echo "got      $(shasum -a 256 "$tmp" | cut -d' ' -f1)" >&2
  exit 1
fi
mv "$tmp" "$dest"
trap - EXIT
echo "tla2tools.jar $VERSION downloaded and verified"
