#!/bin/bash
set +x
set -euo pipefail
umask 077

die() { printf '%s\n' "$*" >&2; exit 1; }

usage() {
  cat <<'EOF'
Usage: scripts/dev-desktop.sh [--packaged] [--copy-owner-token]
       scripts/dev-desktop.sh {copy-owner-token|stop|clean}
EOF
}

action=start
packaged=false
copy_token=false
case "${1:-}" in
  -h|--help) usage; exit ;;
  copy-owner-token|stop|clean) action=$1; shift ;;
esac
if [[ $action == start ]]; then
  for flag in "$@"; do
    case "$flag" in
      --packaged) packaged=true ;;
      --copy-owner-token) copy_token=true ;;
      *) usage >&2; exit 2 ;;
    esac
  done
elif [[ $# -ne 0 ]]; then
  usage >&2
  exit 2
fi

[[ $(uname -s) == Darwin ]] || die "This launcher requires macOS."
cd "$(dirname "$0")/.."
repo=$(pwd -P)
dev="$repo/.relay-dev"
fixture="$dev/fixture"
keychain="$HOME/Library/Keychains/login.keychain-db"
port=18443
endpoint="https://localhost:$port/mcp"
binary="$repo/target/debug/relay"
checkout_id=$(printf '%s' "$repo" | shasum -a 256 | cut -d ' ' -f 1)
label="com.jordantaylor-eliza.relay.dev.$checkout_id"
domain="gui/$UID"
service="$domain/$label"

[[ ! -L $dev ]] || die "Expected a private directory at $dev."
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

copy_owner_token() {
  [[ -f $fixture/dev-owner.token ]] || die "Start the desktop fixture first."
  pbcopy < "$fixture/dev-owner.token"
  printf '%s\n' "Paste the owner token into Relay, then clear the clipboard with pbcopy </dev/null." >&2
}

case "$action" in
  copy-owner-token) copy_owner_token; exit ;;
  stop) stop_server; exit ;;
  clean)
    stop_server
    if [[ -f $fixture/ca.pem ]]; then
      fingerprint=$(openssl x509 -in "$fixture/ca.pem" -noout -fingerprint -sha256 |
        cut -d= -f2 | tr -d :)
      certificates=$(security find-certificate -a -Z "$keychain")
      if [[ $certificates == *"SHA-256 hash: $fingerprint"* ]]; then
        printf '%s\n' "Approve the macOS prompt to remove trust for the Relay dev CA." >&2
        security delete-certificate -t -Z "$fingerprint" "$keychain" >&2
      fi
    fi
    rm -rf "$dev"
    trap - EXIT
    exit
    ;;
esac

for tool in cargo npm openssl; do
  command -v "$tool" >/dev/null || die "Install $tool and add it to PATH."
done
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
  staging=$(mktemp -d "$dev/setup.XXXXXX")
  (
    cd "$staging"
    openssl req -x509 -newkey rsa:2048 -nodes -days 365 \
      -subj '/CN=Relay Desktop Dev CA' \
      -addext 'basicConstraints=critical,CA:TRUE,pathlen:0' \
      -addext 'keyUsage=critical,keyCertSign,cRLSign' \
      -addext 'subjectKeyIdentifier=hash' \
      -keyout ca.key -out ca.pem
    openssl req -new -newkey rsa:2048 -nodes -subj '/CN=localhost' \
      -keyout server.key -out server.csr
    cat > server.ext <<'EOF'
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=serverAuth
subjectAltName=DNS:localhost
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

openssl verify -CAfile "$fixture/ca.pem" -purpose sslserver \
  "$fixture/server.pem" >/dev/null || die "Run clean, then start again to recreate the dev certificates."
if ! security verify-cert -p ssl -n localhost -L -q -c "$fixture/server.pem" >/dev/null 2>&1; then
  printf '%s\n' "Approve the macOS prompt to trust the Relay dev CA for localhost HTTPS." >&2
  security add-trusted-cert -r trustRoot -p ssl -s localhost -k "$keychain" "$fixture/ca.pem" >&2
  security verify-cert -p ssl -n localhost -L -q -c "$fixture/server.pem" >/dev/null 2>&1 ||
    die "macOS has not accepted the Relay dev CA."
fi

if ! launchctl print "$service" >/dev/null 2>&1; then
  # The per-user job keeps Relay running after the launcher terminal closes.
  plist="$dev/server.plist"
  : > "$dev/server.log"
  plutil -create xml1 "$plist"
  plutil -insert Label -string "$label" "$plist"
  plutil -insert ProgramArguments -array "$plist"
  index=0
  for argument in /usr/bin/env -u RELAY_AGENT "$binary" --root "$fixture/root" \
    mcp --http --bind 127.0.0.1 --port "$port" --allow-host "localhost:$port" \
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
    --resolve "localhost:$port:127.0.0.1" -o /dev/null -w '%{http_code}' "$endpoint") == 401 ]]; then
    ready=true
    break
  fi
  sleep 0.1
done
$ready || die "Local Relay did not start. Check $dev/server.log and run stop before retrying."

announce_connection() {
  printf '%s\n' "$endpoint"
  if $copy_token; then
    copy_owner_token
  else
    printf '%s\n' "Use scripts/dev-desktop.sh copy-owner-token to copy the owner token." >&2
  fi
}

npm --prefix apps/desktop ci >&2
if $packaged; then
  export CARGO_TARGET_DIR="$repo/apps/desktop/src-tauri/target"
  npm --prefix apps/desktop run tauri -- build --ci --bundles app --no-sign -- --locked >&2
  announce_connection
  open "$CARGO_TARGET_DIR/release/bundle/macos/Relay.app"
else
  announce_connection
  release_lock
  trap - EXIT
  exec npm --prefix apps/desktop run tauri -- dev -- --locked >&2
fi
