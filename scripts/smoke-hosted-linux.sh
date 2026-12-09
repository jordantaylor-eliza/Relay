#!/usr/bin/env bash
set -euo pipefail

work=$(mktemp -d)
trap 'if [[ -n ${container:-} ]]; then sudo podman rm -f "$container" >/dev/null || true; fi; rm -rf "$work"' EXIT

install -D -m 0755 target/release/relay "$work/image/relay"
cp Dockerfile "$work/image/"
image=$(sudo podman build --quiet --format oci --platform linux/amd64 "$work/image")
test "$(sudo podman image inspect --format '{{.Os}}/{{.Architecture}} {{.User}} {{.ManifestType}}' "$image")" \
  = 'linux/amd64 65532:65532 application/vnd.oci.image.manifest.v1+json'

fixture="$work/fixture"
install -d -m 0755 "$fixture/root"
token=$(openssl rand -hex 32)
digest=$(printf '%s' "$token" | sha512sum)
(umask 077; printf '%s smoke-agent\n' "${digest%% *}" > "$fixture/tokens")
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=127.0.0.1 \
  -addext subjectAltName=IP:127.0.0.1 -keyout "$fixture/key.pem" -out "$fixture/cert.pem" 2>/dev/null
sudo chown 65532:65532 "$fixture/tokens" "$fixture/key.pem"
container=$(sudo podman run -d --read-only --read-only-tmpfs=false --cap-drop=ALL \
  --security-opt=no-new-privileges --publish 127.0.0.1::8443 \
  --volume "$fixture:/fixture:ro" "$image" \
  --root /fixture/root mcp --http --bind 0.0.0.0 --port 8443 \
  --token-file /fixture/tokens --tls-cert /fixture/cert.pem --tls-key /fixture/key.pem)

sudo podman exec "$container" cat /proc/1/status | awk '
  /^Uid:/ { uid = $3 }
  /^Cap(Inh|Prm|Eff|Bnd|Amb):/ && $2 ~ /^0+$/ { empty++ }
  END { exit !(uid == 65532 && empty == 5) }
'
sudo podman exec "$container" test -s /etc/ssl/certs/ca-certificates.crt
if write_error=$(sudo podman exec "$container" touch /tmp/relay-write-probe 2>&1); then
  echo 'Container root filesystem accepted a write' >&2
  exit 1
fi
[[ "$write_error" == *'Read-only file system'* ]]

endpoint="https://$(sudo podman port "$container" 8443/tcp)/mcp"
post() {
  printf 'Authorization: Bearer %s\n' "$token" | curl --disable --fail --silent --show-error \
    --noproxy '*' --cacert "$fixture/cert.pem" --max-time 5 --header @- \
    -H 'Accept: application/json, text/event-stream' -H 'Content-Type: application/json' \
    -H 'MCP-Protocol-Version: 2025-11-25' --data-binary "$1" "$endpoint" "${@:2}"
}

post '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"relay-ci","version":"1"}}}' \
  --retry 5 --retry-connrefused --retry-max-time 15 |
  jq -e '.id == 1 and .result.protocolVersion == "2025-11-25" and .result.serverInfo.name == "relay"'
test "$(post '{"jsonrpc":"2.0","method":"notifications/initialized"}' --write-out '%{http_code}')" = 202
post '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}' |
  jq -e '.id == 2 and any(.result.tools[]; .name == "pod_list")'
