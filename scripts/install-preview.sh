#!/bin/bash
set +x
set -euo pipefail
: "${RELAY_GITHUB_TOKEN:?Set RELAY_GITHUB_TOKEN to a GitHub token with Contents read access}"
unset relay_token
relay_token=$RELAY_GITHUB_TOKEN
unset RELAY_GITHUB_TOKEN
[[ $relay_token =~ ^[A-Za-z0-9_]+$ ]] || { echo 'Invalid token format' >&2; exit 1; }
[[ $(uname -s) == Darwin ]] || { echo 'macOS is required' >&2; exit 1; }
command -v ruby >/dev/null || { echo 'Ruby is required' >&2; exit 1; }
install_dir=${RELAY_INSTALL_DIR:-"$HOME/.local/bin"}
tmp=$(mktemp -d)
staged='' marker_staged='' lock=''
cleanup() {
  [[ -z $staged ]] || rm -f "$staged"
  [[ -z $marker_staged ]] || rm -f "$marker_staged"
  [[ -z $lock ]] || rmdir "$lock"
  rm -rf "$tmp"
}
trap cleanup EXIT
umask 077
api=https://api.github.com/repos/jordantaylor-eliza/Relay
page=1
while :; do
  printf 'header = "Authorization: Bearer %s"\n' "$relay_token" | curl -q -fsSL --proto '=https' --proto-redir '=https' --config - -H 'Accept: application/vnd.github+json' "$api/releases?per_page=100&page=$page" > "$tmp/page-$page"
  count=$(ruby -rjson -e 'v=JSON.parse(File.read(ARGV[0])); abort "Invalid releases response" unless v.is_a?(Array); puts v.length' "$tmp/page-$page")
  [[ $count -gt 0 ]] || break
  page=$((page + 1))
done
ruby -rjson -e '
  releases = ARGV.flat_map { |path| JSON.parse(File.read(path)) }
  release = releases.select { |r| !r["draft"] && r["prerelease"] && r["tag_name"].start_with?("preview-") }.sort_by { |r| r["published_at"] || "" }.reverse.find { |r|
    names = r["assets"].select { |a| a["state"] == "uploaded" }.map { |a| a["name"] }
    %w[relay-macos-universal relay-macos-universal.dmg install-preview.sh].all? { |name| names.include?(name) }
  }
  abort "No complete preview release found" unless release
  asset = release["assets"].find { |a| a["name"] == "relay-macos-universal" && a["state"] == "uploaded" }
  abort "Preview has no SHA-256 digest" unless asset["digest"].to_s.match?(/\Asha256:[0-9a-f]{64}\z/) && asset["id"].is_a?(Integer)
  puts asset["id"], asset["digest"].delete_prefix("sha256:"), release["tag_name"]
' "$tmp"/page-* > "$tmp/selection"
asset_id=$(sed -n '1p' "$tmp/selection")
expected=$(sed -n '2p' "$tmp/selection")
tag=$(sed -n '3p' "$tmp/selection")
printf 'header = "Authorization: Bearer %s"\n' "$relay_token" | curl -q -fsSL --proto '=https' --proto-redir '=https' --config - -H 'Accept: application/octet-stream' "$api/releases/assets/$asset_id" -o "$tmp/relay"
unset relay_token
actual=$(shasum -a 256 "$tmp/relay" | cut -d ' ' -f 1)
[[ $actual == "$expected" ]] || { echo 'SHA-256 mismatch; nothing installed' >&2; exit 1; }
mkdir -p "$install_dir"
lock=$install_dir/.relay-preview-install.lock
if ! mkdir "$lock" 2>/dev/null; then
  lock=
  echo "Another install is running, or $install_dir/.relay-preview-install.lock is stale; remove it after checking" >&2
  exit 1
fi
target=$install_dir/relay
marker=$install_dir/.relay-preview-sha256
[[ ! -L $target && ! -L $marker ]] || { echo 'Refusing to replace a symlink' >&2; exit 1; }
if [[ -e $target ]]; then
  [[ -f $target ]] || { echo "Refusing to replace $target" >&2; exit 1; }
  current=$(shasum -a 256 "$target" | cut -d ' ' -f 1)
  previous=
  [[ ! -f $marker ]] || previous=$(cat "$marker")
  [[ $current == "$actual" || ( -n $previous && $current == "$previous" ) ]] || { echo "Refusing to replace modified $target" >&2; exit 1; }
fi
if [[ -e $target && $current == "$actual" && $previous == "$actual" ]]; then
  echo "Already installed $tag"
  exit 0
fi
staged=$(mktemp "$install_dir/.relay-install.XXXXXXXX")
marker_staged=$(mktemp "$install_dir/.relay-marker.XXXXXXXX")
cp "$tmp/relay" "$staged"
chmod 755 "$staged"
printf '%s\n' "$actual" > "$marker_staged"
mv -f "$staged" "$target"
staged=
mv -f "$marker_staged" "$marker"
marker_staged=
echo "Installed $tag to $target"
