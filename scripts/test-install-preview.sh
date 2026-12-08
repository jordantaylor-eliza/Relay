#!/bin/bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/bin"
printf '#!/bin/bash\necho Darwin\n' > "$tmp/bin/uname"
cat > "$tmp/bin/curl" <<'MOCK'
#!/bin/bash
set -euo pipefail
url= out=
while [[ $# -gt 0 ]]; do
  case $1 in
    --config|-H|--proto|--proto-redir) shift 2 ;;
    -o) out=$2; shift 2 ;;
    https://*) url=$1; shift ;;
    *) shift ;;
  esac
done
case $url in
  *page=1) cat "$FIXTURE/page1" ;;
  *page=2) cat "$FIXTURE/page2" ;;
  *page=3) printf "[]\n" ;;
  */assets/22) cp "$FIXTURE/binary" "$out" ;;
  *) echo "unexpected URL: $url" >&2; exit 1 ;;
esac
MOCK
chmod +x "$tmp/bin/"*
printf 'fixture binary\n' > "$tmp/binary"
digest=$(shasum -a 256 "$tmp/binary" | cut -d ' ' -f 1)
cat > "$tmp/page1" <<JSON
[{"draft":false,"prerelease":true,"tag_name":"preview-new","published_at":"2026-02-01","assets":[{"name":"relay-macos-universal","state":"uploaded","id":99,"digest":"sha256:$digest"},{"name":"relay-macos-universal.dmg","state":"uploaded"}]}]
JSON
cat > "$tmp/page2" <<JSON
[{"draft":false,"prerelease":true,"tag_name":"preview-old","published_at":"2026-01-01","assets":[{"name":"relay-macos-universal","state":"uploaded","id":22,"digest":"sha256:$digest"},{"name":"relay-macos-universal.dmg","state":"uploaded"},{"name":"install-preview.sh","state":"uploaded"}]}]
JSON
export PATH="$tmp/bin:$PATH" FIXTURE="$tmp" RELAY_GITHUB_TOKEN=test RELAY_INSTALL_DIR="$tmp/install"
export HOME="$tmp/home" RELAY_ROOT="$tmp/home/root" RELAY_AGENT=preview-owner
mkdir "$HOME"
bash "$root/scripts/install-preview.sh"
[[ $(cat "$tmp/install/relay") == 'fixture binary' ]]
[[ -z $(ls -A "$HOME") ]]
rm "$tmp/install/.relay-preview-sha256"
bash "$root/scripts/install-preview.sh"
[[ $(cat "$tmp/install/.relay-preview-sha256") == "$digest" ]]
printf 'modified\n' > "$tmp/install/relay"
if bash "$root/scripts/install-preview.sh"; then echo 'modified target replaced' >&2; exit 1; fi
[[ $(cat "$tmp/install/relay") == modified ]]
rm -rf "$tmp/install"
mkdir -p "$tmp/install/.relay-preview-install.lock"
if bash "$root/scripts/install-preview.sh"; then echo 'concurrent install accepted' >&2; exit 1; fi
rmdir "$tmp/install/.relay-preview-install.lock"
ln -s "$tmp/binary" "$tmp/install/relay"
if bash "$root/scripts/install-preview.sh"; then echo 'symlink target accepted' >&2; exit 1; fi
[[ -L $tmp/install/relay ]]
rm -rf "$tmp/install"
printf 'corrupt\n' > "$tmp/binary"
if bash "$root/scripts/install-preview.sh"; then echo 'checksum mismatch accepted' >&2; exit 1; fi
[[ ! -e $tmp/install ]]
if [[ -n ${RELAY_TEST_BIN:-} ]]; then
  rm -rf "$tmp/install"
  mkdir "$tmp/install"
  cp "$RELAY_TEST_BIN" "$tmp/install/relay"
  chmod +x "$tmp/install/relay"
  cp "$tmp/install/relay" "$tmp/binary"
  digest=$(shasum -a 256 "$tmp/binary" | cut -d ' ' -f 1)
  printf '%s\n' "$digest" > "$tmp/install/.relay-preview-sha256"
  cat > "$tmp/page2" <<JSON
[{"draft":false,"prerelease":true,"tag_name":"preview-old","published_at":"2026-01-01","assets":[{"name":"relay-macos-universal","state":"uploaded","id":22,"digest":"sha256:$digest"},{"name":"relay-macos-universal.dmg","state":"uploaded"},{"name":"install-preview.sh","state":"uploaded"}]}]
JSON
  before=$(stat -f '%i' "$tmp/install/relay")
  printf 'touch "%s"\n' "$tmp/bash-env-ran" > "$tmp/bash-env"
  BASH_ENV="$tmp/bash-env" RELAY_INSTALL_DIR="$tmp/ignored" "$tmp/install/relay" update
  [[ ! -e $tmp/bash-env-ran ]]
  [[ $(stat -f '%i' "$tmp/install/relay") == "$before" ]]
  [[ ! -e $RELAY_ROOT ]]
  "$tmp/install/relay" pod create retained >/dev/null
  "$tmp/install/relay" send --thread retained --to preview-worker --body 'Installer smoke' >/dev/null
  cp -R "$RELAY_ROOT" "$tmp/before-root"
  printf corrupt > "$tmp/binary"
  if "$tmp/install/relay" update; then echo 'CLI accepted checksum mismatch' >&2; exit 1; fi
  [[ $(shasum -a 256 "$tmp/install/relay" | cut -d ' ' -f 1) == "$digest" ]]
  printf 'replacement binary\n' > "$tmp/binary"
  replacement=$(shasum -a 256 "$tmp/binary" | cut -d ' ' -f 1)
  sed "s/$digest/$replacement/" "$tmp/page2" > "$tmp/next-page"
  mv "$tmp/next-page" "$tmp/page2"
  "$tmp/install/relay" update
  [[ $(shasum -a 256 "$tmp/install/relay" | cut -d ' ' -f 1) == "$replacement" ]]
  [[ $(cat "$tmp/install/.relay-preview-sha256") == "$replacement" ]]
  diff -qr "$tmp/before-root" "$RELAY_ROOT"
fi
echo 'Installer fixture checks passed'
