#!/bin/bash
set -euo pipefail

: "${RELAY_GITHUB_TOKEN:?Set RELAY_GITHUB_TOKEN to a GitHub token with Contents read access}"
[[ $RELAY_GITHUB_TOKEN =~ ^[A-Za-z0-9_]+$ ]] || { echo 'Invalid token format' >&2; exit 1; }
[[ $(uname -s) == Darwin ]] || { echo 'macOS is required' >&2; exit 1; }
command -v ruby >/dev/null || { echo 'Ruby is required' >&2; exit 1; }
install_dir=${RELAY_INSTALL_DIR:-"$HOME/.local/bin"}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
umask 077
# curl reads the credential from a private config file, not its arguments.
printf 'header = "Authorization: Bearer %s"\n' "$RELAY_GITHUB_TOKEN" > "$tmp/auth"
api=https://api.github.com/repos/jordantaylor-eliza/Relay
curl -q -fsSL --proto '=https' --proto-redir '=https' --config "$tmp/auth" -H 'Accept: application/vnd.github+json' "$api/releases?per_page=100" > "$tmp/releases"
ruby -rjson -e '
  releases = JSON.parse(File.read(ARGV[0]))
  release = releases.select { |r| !r["draft"] && r["prerelease"] && r["tag_name"].start_with?("preview-") }.sort_by { |r| r["published_at"] || "" }.reverse.find { |r|
    names = r["assets"].select { |a| a["state"] == "uploaded" }.map { |a| a["name"] }
    names.include?("relay-macos-universal") && names.include?("relay-macos-universal.dmg")
  }
  abort "No complete preview release found" unless release
  asset = release["assets"].find { |a| a["name"] == "relay-macos-universal" && a["state"] == "uploaded" }
  abort "Preview has no SHA-256 digest" unless asset["digest"].to_s.match?(/\Asha256:[0-9a-f]{64}\z/) && asset["id"].is_a?(Integer)
  puts asset["id"], asset["digest"].delete_prefix("sha256:"), release["tag_name"]
' "$tmp/releases" > "$tmp/selection"
asset_id=$(sed -n '1p' "$tmp/selection")
expected=$(sed -n '2p' "$tmp/selection")
tag=$(sed -n '3p' "$tmp/selection")
curl -q -fsSL --proto '=https' --proto-redir '=https' --config "$tmp/auth" -H 'Accept: application/octet-stream' "$api/releases/assets/$asset_id" -o "$tmp/relay"
actual=$(shasum -a 256 "$tmp/relay" | cut -d ' ' -f 1)
[[ $actual == "$expected" ]] || { echo 'SHA-256 mismatch; nothing installed' >&2; exit 1; }
mkdir -p "$install_dir"
target=$install_dir/relay
marker=$install_dir/.relay-preview-sha256
[[ ! -L $target && ! -L $marker ]] || { echo 'Refusing to replace a symlink' >&2; exit 1; }
if [[ -e $target ]]; then
  [[ -f $target && -f $marker ]] || { echo "Refusing to replace $target" >&2; exit 1; }
  previous=$(cat "$marker")
  [[ $(shasum -a 256 "$target" | cut -d ' ' -f 1) == "$previous" ]] || { echo "Refusing to replace modified $target" >&2; exit 1; }
fi
staged=$(mktemp "$install_dir/.relay-install.XXXXXXXX")
cp "$tmp/relay" "$staged"
chmod 755 "$staged"
mv -f "$staged" "$target"
printf '%s\n' "$actual" > "$marker"
echo "Installed $tag to $target"
