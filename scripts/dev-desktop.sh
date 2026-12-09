#!/bin/bash
set +x
set -euo pipefail
umask 077

die() { printf '%s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Usage: scripts/dev-desktop.sh [--packaged]
       scripts/dev-desktop.sh --demo [--copy-owner-token]
       scripts/dev-desktop.sh {stop|clean}
EOF
}

retired_ca_is_ssl_trusted() (
  local fingerprints settings fingerprint path count index policy result
  fingerprints=$(security find-certificate -a -Z -c 'Relay Desktop Dev CA' \
    "$HOME/Library/Keychains/login.keychain-db" | awk '
      /^SHA-1 hash:/ { fingerprint = $3 }
      /^[[:space:]]+"labl"<blob>="Relay Desktop Dev CA"$/ { print fingerprint }
    ') || return 1
  [[ -n $fingerprints ]] || return 1
  settings=$(mktemp) || return 1
  trap 'rm "$settings"' EXIT
  security trust-settings-export "$settings" || return 1

  # macOS keys exported trust records by certificate SHA-1, including expired certificates.
  while IFS= read -r fingerprint; do
    [[ $fingerprint =~ ^[0-9A-F]{40}$ ]] || continue
    path="trustList.$fingerprint.trustSettings"
    if ! count=$(plutil -extract "$path" raw -expect array "$settings"); then
      # An unrestricted root can have a trust record with no constraints array.
      [[ $(plutil -type "trustList.$fingerprint" "$settings") == dictionary ]] && return 0
      continue
    fi
    [[ $count == 0 ]] && return 0
    for ((index = 0; index < count; index++)); do
      policy=$(plutil -extract "$path.$index.kSecTrustSettingsPolicy" raw "$settings") || policy=
      result=$(plutil -extract "$path.$index.kSecTrustSettingsResult" raw "$settings") || result=1
      # Policy absent means all policies. The SSL OID can be stored as data or a string.
      case "$policy" in ''|KoZIhvdjZAED|1.2.840.113635.100.1.3) ;; *) continue ;; esac
      [[ $result == 1 || $result == 2 ]] && return 0
    done
  done <<< "$fingerprints"
  return 1
)

action=start
packaged=false
demo=false
copy_token=false
case "${1:-}" in
  -h|--help) usage; exit ;;
  stop|clean) action=$1; shift ;;
esac
if [[ $action == start ]]; then
  for flag in "$@"; do
    case "$flag" in
      --packaged) packaged=true ;;
      --demo) demo=true ;;
      --copy-owner-token) copy_token=true ;;
      *) usage >&2; exit 2 ;;
    esac
  done
elif [[ $# -ne 0 ]]; then
  usage >&2
  exit 2
fi
$demo && $packaged && die "--demo is available only in Tauri dev."
$copy_token && ! $demo && die "--copy-owner-token requires --demo."

[[ $(uname -s) == Darwin ]] || die "This launcher requires macOS."
cd "$(dirname "$0")/.."
repo=$(pwd -P)

if [[ $action == start ]]; then
  if retired_ca_is_ssl_trusted >/dev/null 2>&1; then
    printf '%s\n' 'Warning: Relay Desktop Dev CA is still trusted for SSL. In Keychain Access, select the certificate in the login keychain and remove its SSL trust.' >&2
  fi
  for tool in cargo npm; do
    command -v "$tool" >/dev/null || die "Install $tool and add it to PATH."
  done
  npm --prefix apps/desktop ci >&2
  if ! $demo; then
    if $packaged; then
      export CARGO_TARGET_DIR="$repo/apps/desktop/src-tauri/target"
      npm --prefix apps/desktop run tauri -- build --ci --bundles app --no-sign -- --locked >&2
      exec open "$CARGO_TARGET_DIR/release/bundle/macos/Relay.app"
    fi
    exec npm --prefix apps/desktop run tauri -- dev -- --locked >&2
  fi
fi

dev="$repo/.relay-dev"
fixture="$dev/demo"
port=18444
endpoint="https://127.0.0.1:$port/mcp"
binary="$repo/target/debug/relay"
checkout_id=$(printf '%s' "$repo" | shasum -a 256 | cut -d ' ' -f 1)
label="com.jordantaylor-eliza.relay.dev.$checkout_id"
domain="gui/$UID"
service="$domain/$label"

[[ ! -L $dev && ! -L $fixture ]] || die "Expected private directories under $dev."
if [[ $action == stop || $action == clean ]] && [[ ! -d $dev ]]; then
  exit 0
fi
mkdir -p "$dev"
[[ -O $dev ]] || die "Expected a directory owned by the current user at $dev."
chmod 700 "$dev"
lock="$dev/lock"
mkdir "$lock" 2>/dev/null || die "Another launcher command is using $dev."
staging=
release_lock() {
  if [[ -n $staging ]]; then rm -rf "$staging"; fi
  rmdir "$lock"
}
trap release_lock EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

stop_server() {
  if launchctl print "$service" >/dev/null 2>&1; then
    launchctl bootout "$service"
  fi
}

case "$action" in
  stop) stop_server; exit ;;
  clean)
    stop_server
    rm -rf "$dev"
    trap - EXIT
    exit
    ;;
esac

command -v openssl >/dev/null || die "Install OpenSSL and add it to PATH."
CARGO_TARGET_DIR="$repo/target" cargo build --locked -p relay-cli >&2

seed() {
  local pod
  local message_id
  local -a owner=(env RELAY_AGENT=dev-owner "$binary" --root "$staging/root")
  local -a worker=(env RELAY_AGENT=dev-worker "$binary" --root "$staging/root")
  "${owner[@]}" pod create relay --purpose 'Coordinate work across Relay'
  "${owner[@]}" pod create relay/frontend --purpose 'Build the desktop experience'
  "${owner[@]}" pod create relay/backend --purpose 'Maintain the Relay service'
  "${owner[@]}" pod create relay/outcome-a --purpose 'Track the first demo outcome'
  for pod in relay relay/frontend relay/backend relay/outcome-a; do
    "${owner[@]}" --pod "$pod" pod grant dev-worker
  done
  "${owner[@]}" --pod relay send --to dev-worker --body 'Welcome to the Relay demo.'
  "${owner[@]}" --pod relay/outcome-a send --to dev-worker --body 'Collect notes from the demo.'
  for pod in relay/frontend relay/backend; do
    message_id=$(uuidgen | tr '[:upper:]' '[:lower:]')
    "${worker[@]}" --pod "$pod" send --id "$message_id" --to dev-owner \
      --body 'Review this lane for the demo.'
    "${owner[@]}" --pod "$pod" claim --id "$message_id" --ttl 1440
  done
}

if [[ ! -d $fixture ]]; then
  stop_server
  staging=$(mktemp -d "$dev/setup.XXXXXX")
  (
    cd "$staging"
    openssl req -x509 -newkey rsa:2048 -nodes -days 365 \
      -subj '/CN=Relay Desktop Demo CA' \
      -addext 'basicConstraints=critical,CA:TRUE,pathlen:0' \
      -addext 'keyUsage=critical,keyCertSign,cRLSign' \
      -addext 'subjectKeyIdentifier=hash' \
      -keyout ca.key -out ca.pem
    openssl req -new -newkey rsa:2048 -nodes -subj '/CN=127.0.0.1' \
      -keyout server.key -out server.csr
    cat > server.ext <<'EOF'
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=serverAuth
subjectAltName=IP:127.0.0.1
authorityKeyIdentifier=keyid:always
EOF
    openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -set_serial "0x$(openssl rand -hex 16)" \
      -days 365 -extfile server.ext -out server.pem
    rm ca.key server.csr server.ext
    for actor in dev-owner dev-worker; do
      openssl rand -hex 32 | tr -d '\n' > "$actor.token"
      openssl dgst -sha512 -r < "$actor.token" |
        awk -v actor="$actor" '{print $1, actor}' >> tokens
    done
  ) >/dev/null
  seed >/dev/null
  mv "$staging" "$fixture"
  staging=
fi

openssl verify -CAfile "$fixture/ca.pem" -purpose sslserver -verify_ip 127.0.0.1 \
  "$fixture/server.pem" >/dev/null || die "Run clean, then start with --demo to recreate the demo certificates."

if ! launchctl print "$service" >/dev/null 2>&1; then
  # The per-user job keeps Relay running after the launcher terminal closes.
  plist="$dev/server.plist"
  rm -f "$plist"
  : > "$dev/server.log"
  plutil -create xml1 "$plist"
  plutil -insert Label -string "$label" "$plist"
  plutil -insert ProgramArguments -array "$plist"
  index=0
  for argument in /usr/bin/env -u RELAY_AGENT "$binary" --root "$fixture/root" \
    mcp --http --bind 127.0.0.1 --port "$port" --allow-host "127.0.0.1:$port" \
    --token-file "$fixture/tokens" --tls-cert "$fixture/server.pem" --tls-key "$fixture/server.key"; do
    plutil -insert "ProgramArguments.$index" -string "$argument" "$plist"
    index=$((index + 1))
  done
  plutil -insert StandardErrorPath -string "$dev/server.log" "$plist"
  plutil -insert StandardOutPath -string "$dev/server.log" "$plist"
  launchctl bootstrap "$domain" "$plist"
fi
launchctl kickstart "$service"
ready=false
for ((attempt = 0; attempt < 50; attempt++)); do
  if [[ $(curl -q -s --noproxy '*' --max-time 1 --cacert "$fixture/ca.pem" \
    -o /dev/null -w '%{http_code}' "$endpoint") == 401 ]]; then
    ready=true
    break
  fi
  sleep 0.1
done
$ready || die "Local Relay did not start. Check $dev/server.log and run stop before retrying."

printf '%s\n' "$endpoint"
if $copy_token; then
  pbcopy < "$fixture/dev-owner.token"
  printf '%s\n' "Paste the owner token into Relay, then clear the clipboard with pbcopy </dev/null." >&2
else
  printf '%s\n' "Copy the owner token with pbcopy < .relay-dev/demo/dev-owner.token." >&2
fi
release_lock
trap - EXIT
exec npm --prefix apps/desktop run tauri -- dev -- --locked -- --demo-ca "$fixture/ca.pem" >&2
