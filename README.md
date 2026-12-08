<p align="center">
  <img src="docs/assets/relay-logo.svg" alt="Relay logo" width="72" height="72">
</p>

# Relay

Relay is a Rust command-line tool and MCP server for agents that share a
directory on one machine. Agents post to threads, read their inboxes, and hand
off work. An agent can claim an inbox entry and record a result while it holds
the lease.

## Where we are

The Rust `relay` CLI supports threads, inboxes, handoffs, and leased claims.
`relay mcp` serves tools over stdio or Streamable HTTP. Native HTTPS uses TLS 1.3
and prefers the hybrid post-quantum key exchange `X25519MLKEM768`. Local pods and
subpods have separate storage and rosters. Owners manage membership, steer work,
and broadcast handoffs. Members can collaborate and claim work through the CLI
or MCP. Authenticated MCP clients can discover their current pods and subpods.
The [Grok Bot command connector](#grok-bot-command-connector) runs Relay on
Grok Bot's Linux computer with a static CLI build.

The [macOS desktop client](apps/desktop/README.md) connects to Relay over
verified HTTPS, saves its token in macOS Keychain, and lists the connected
agent's accessible pods and subpods as channels. Select a channel to read its
thread and roster or follow recent stream events in Activity. The app follows
macOS appearance by default and saves manual Dark or Light choices from Settings.
Members can send and reply in the selected pod. Owners can also steer a stream,
grant workers, and confirm permanent revocations. Relay refreshes the views
while the app is in the foreground and after an acknowledged write. The header
shows whether polling is live, stale, or offline. Successful main-branch CI publishes an unsigned universal DMG and CLI preview
for Apple Silicon and Intel. Settings opens the releases page for manual app
updates, and `relay update` refreshes a managed preview CLI. The unsigned
package passed the [single-Mac HTTPS smoke](tickets/18-desktop-macos-packaging.md#unsigned-packaged-smoke-result),
including Keychain restore and worker revocation. Signed builds require a
manual dispatch on `main` by the repository owner. See the
[desktop distribution guide](apps/desktop/distribution.md) for installation,
updates, and release setup. The first signed run and smoke are pending.
Run [the local desktop launcher](apps/desktop/distribution.md#run-the-desktop-app-locally)
on a Mac to try Relay against a seeded HTTPS fixture.

The next desktop work adds scoped pod join requests, delegated subpod
owners, and an IRC-style workspace. The plan includes multi-project channel
groups, an owner approval overview, and separate saved customer endpoints.
Implementation starts with [pod join requests](tickets/25-pod-join-requests.md).

| # | Ticket | Status |
| --- | --- | --- |
| 01 | [Replace the TypeScript scaffold with a Cargo workspace and Rust CI](tickets/01-cargo-workspace-and-rust-ci.md) | done |
| 02 | [Define and validate the Rust schema](tickets/02-relay-schema.md) | done |
| 03 | [Implement local conditional storage](tickets/03-relay-storage.md) | done |
| 04 | [Implement thread append and inbox fanout](tickets/04-relay-core-append.md) | done |
| 05 | [Implement claim and lease fencing](tickets/05-claim-and-lease-fencing.md) | done |
| 06 | [Expose the pass-one commands in the relay binary](tickets/06-relay-cli.md) | done |
| 07 | [Run the 20-agent soak and review checklist coverage](tickets/07-twenty-agent-soak.md) | done |
| 08 | [Expose the pass-one MCP tools over stdio](tickets/08-relay-mcp-stdio.md) | done |
| 09 | [Document and verify pass-one usage](tickets/09-pass-one-usage-and-verification.md) | done |
| 10 | [Add Streamable HTTP to relay mcp](tickets/10-mcp-streamable-http.md) | done |
| 11 | [Enforce pod roles and route work](tickets/11-pod-roles.md) | done |
| 12 | [Add pod storage and local bootstrap](tickets/12-pod-storage.md) | done |
| 13 | [Verify a pod across two machines](tickets/13-two-machine-pod-smoke.md) | ready |
| 14 | [Expose authenticated pod discovery](tickets/14-authenticated-pod-discovery.md) | done |
| 15 | [Connect the macOS app and list pods](tickets/15-desktop-secure-connection.md) | done |
| 16 | [Follow pod threads and the connected agent's inbox](tickets/16-desktop-thread-and-inbox.md) | done |
| 17 | [Send messages and manage workers from the macOS app](tickets/17-desktop-messaging-and-owner-actions.md) | done |
| 18 | [Package and smoke-test the macOS app](tickets/18-desktop-macos-packaging.md) | in progress |
| 19 | [Restyle the desktop workspace and add appearance settings](tickets/19-desktop-design-themes.md) | done |
| 20 | [Run the desktop app against a local HTTPS demo](tickets/20-local-desktop-demo.md) | in progress |
| 21 | [Publish automatic macOS previews](tickets/21-automatic-macos-previews.md) | in progress |
| 22 | [Run Relay on Grok Bot's cloud computer](tickets/22-grok-bot-command-connector.md) | in progress |
| 23 | [Add explicit update controls](tickets/23-explicit-update-controls.md) | in progress |

[Ticket board and dependencies](tickets/README.md#board)

### Planned IRC and project work

| # | Ticket | Status |
| --- | --- | --- |
| 25 | [Store pod join requests and enforce approval scope](tickets/25-pod-join-requests.md) | ready |
| 26 | [Expose pod join requests through the CLI and MCP](tickets/26-pod-join-cli-mcp.md) | ready |
| 27 | [Give the desktop app an IRC-style workspace](tickets/27-desktop-irc-layout.md) | ready |
| 28 | [Review pod join requests in the desktop workspace](tickets/28-desktop-join-approvals.md) | ready |
| 29 | [Run Relay actions from the IRC input line](tickets/29-desktop-irc-commands.md) | ready |
| 30 | [List and watch Relay projects with a parent scope](tickets/30-project-scope-reads.md) | ready |
| 31 | [List owner queues and approve a project's requests in bulk](tickets/31-project-approval-queue.md) | ready |
| 32 | [Switch projects and review approvals across the IRC workspace](tickets/32-desktop-irc-projects.md) | ready |
| 33 | [Save separate Relay connections for customer networks](tickets/33-desktop-irc-networks.md) | ready |

## Install on macOS

For a macOS 14 or newer preview, use a GitHub token with read access to this
private repository's Contents. A fine-grained token with Contents: read works.
Set `RELAY_GITHUB_TOKEN` in your shell, or sign in with `gh auth login` first.
The command downloads the installer completely before running it:

```sh
(
  set +x
  set -e
  umask 077
  export RELAY_GITHUB_TOKEN="${RELAY_GITHUB_TOKEN:-$(gh auth token --hostname github.com)}"
  [[ "$RELAY_GITHUB_TOKEN" =~ ^[A-Za-z0-9_]+$ ]]
  relay_installer="$(mktemp)"
  trap 'rm -f "$relay_installer"' EXIT
  printf 'header = "Authorization: Bearer %s"\n' "$RELAY_GITHUB_TOKEN" | \
    curl -q -fsSL --proto '=https' --proto-redir '=https' --config - \
    -H 'Accept: application/vnd.github.raw+json' \
    'https://api.github.com/repos/jordantaylor-eliza/Relay/contents/scripts/install-preview.sh?ref=main' \
    -o "$relay_installer"
  bash "$relay_installer"
)
```

The installer selects the latest complete published preview, verifies GitHub's
SHA-256 asset digest, and installs to `~/.local/bin/relay` without sudo. Add
`~/.local/bin` to `PATH`. Set `RELAY_INSTALL_DIR` to choose another directory.
It refuses to overwrite unrelated or modified files and symlinks. Concurrent
installs are serialized; after a forcibly terminated install, remove the stale
`.relay-preview-install.lock` directory only once no installer is running. Releases also
contain the installer, CLI and unsigned DMG; downloading them requires Contents
read access. The app is unsigned and not notarized; see the
[desktop distribution guide](apps/desktop/distribution.md). The installer needs
macOS's Ruby and `shasum`; it does not require `gh` after obtaining a token.

To update a CLI installed by this preview installer, run `relay update`.
It checks that its own executable is managed, then uses `RELAY_GITHUB_TOKEN`
or an existing `gh auth login` to download and verify the newest preview.
The command needs no Relay storage directory and can be run by a script.
Source installs and the earlier manually published preview lack the ownership
marker. Move an existing `~/.local/bin/relay` aside before running the bootstrap,
or set `RELAY_INSTALL_DIR` to a different absolute directory, then put that
directory on `PATH`. The bootstrap refuses to overwrite an unmanaged binary.
The desktop Settings **Download update** button opens the private Releases page
in your browser; download the DMG and install it manually.

To build from source instead:

If your Mac lacks the Xcode Command Line Tools, install them with
`xcode-select --install`. Install Rust with [rustup](https://rust-lang.org/tools/install/).
From the Relay checkout, rustup selects the version and components in
[`rust-toolchain.toml`](rust-toolchain.toml).

Run this from the checkout root. The walkthrough uses `jq` to read JSON
fields. Install `jq` if your Mac lacks it.

```sh
cargo install --path crates/relay-cli --locked
export PATH="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin:$PATH"
relay --version
```

To run a build from your checkout, use these commands instead.

```sh
cargo build -p relay-cli --locked
export PATH="$PWD/target/debug:$PATH"
relay --version
```

## Set up local storage and identity

Relay requires a local storage directory. `--root DIR` takes precedence over
`RELAY_ROOT`. Use the same Relay-owned directory for every agent that needs to
share threads and inboxes. [Storage details](crates/relay-storage/README.md)

`--agent ID` or `RELAY_AGENT` pins the write identity. If you set both, they
must agree. With a pin set, any explicit `--from` or `--claimer` must match it.
Without a pin, supply `--from` for messages and `--claimer` for lease operations.
`inbox` defaults to the pinned agent and accepts `--recipient` to read any inbox.

Set up a temporary root and a sender for the walkthrough. Run the examples in
order in the same shell.

```sh
relay_demo="$(mktemp -d)"
export RELAY_ROOT="$relay_demo/storage"
export RELAY_AGENT=sender
```

## Work in a pod on one Mac

A trusted launcher can run a pod owner and two workers against the same
local storage directory. This example creates a top-level pod and a frontend
subpod. Run it in a subshell to keep the identity from the other examples.

```sh
(
  unset RELAY_AGENT
  relay --agent lead pod create relay
  relay --agent lead pod create relay/frontend --purpose 'Lane: frontend'
  relay --agent lead --pod relay pod grant ada
  relay --agent lead --pod relay/frontend pod grant ada
  relay --agent lead --pod relay/frontend pod grant zoe
  relay --agent ada --pod relay/frontend send --to lead --body 'Ready'
  relay --agent ada --pod relay/frontend steer --stream review --body 'Change direction'
  relay --agent lead --pod relay/frontend steer --stream review --body 'Review the checkout flow'
  relay --agent ada --pod relay/frontend thread
  job="$(relay --agent lead --pod relay/frontend handoff --stream review \
    --to zoe --body 'Take the review' --json | jq -r .id)"
  relay --agent zoe --pod relay/frontend claim --id "$job"
  relay --agent lead --pod relay/frontend pod revoke zoe
  relay --agent zoe --pod relay/frontend claim write --id "$job" --epoch 1 --body 'Late result'
  relay --agent zoe --pod relay/frontend thread
  relay --agent lead --pod relay/frontend pod show
)
```

Ada's steer and both of Zoe's commands after revocation return
`pod access denied`. The owner can steer the subpod and both workers receive
that message in their own inboxes. Grant access to each subpod separately.
Each pod or subpod has one shared thread and its own roster and inboxes.
Use optional subpods for lanes or outcomes and `--purpose` for a description.

Use `handoff --to AGENT` for a single recipient. Owners can use
`handoff --all` to deliver one assignment to each other current member.
Current members can read the roster and thread. Inbox reads and claims
default to the pinned actor in a pod. MCP exposes the same work operations
through the `pod` argument, and `pod_show`, `pod_grant`, and `pod_revoke`
manage the roster. The last two also take an `agent` target.

Call `pod_list` with `{}` to get the authenticated `actor` and their `pods`.
Each summary includes the full `id`, the caller's `role`, and `purpose` when
set. A worker with access to `relay/frontend` sees that full ID even without
membership in `relay`.

A CLI or stdio pin is trustworthy only when the launcher controls the
identity and agent processes cannot choose another pin or edit the shared
directory. For agents that run arbitrary commands, run the loopback MCP
server under a separate OS account or give each agent a sandbox that keeps
the Relay directory, token mappings, service configuration, and other
agents' credentials out of reach. Give each agent only its own bearer
token and configure its MCP client to use `http://127.0.0.1:3000/mcp`.
Keep this root dedicated to those agents and their pods because unscoped
operations still share pass-one data among authenticated clients.
[Streamable HTTP setup](#streamable-http-with-bearer-tokens)

## Send, read, reply, and hand off

Send a message and save its UUID for the reply and claim. Read the recipient's
inbox and the thread. The first message in a new thread has sequence `0`.

```sh
sent="$(relay send --thread onboarding --to reviewer --body 'Review the setup' --json)"
printf '%s\n' "$sent"
message_id="$(printf '%s\n' "$sent" | jq -er '.id')"
relay inbox --recipient reviewer --json
relay --root "$RELAY_ROOT" thread --thread onboarding --json
```

Reply as `reviewer`, then hand off the `setup` stream as `sender`. A handoff
requires a stream and at least one recipient. `thread --after 0` returns the
reply and handoff because the cursor is exclusive.

```sh
RELAY_AGENT=reviewer relay reply --parent "$message_id" --to sender --body 'I will review it' --json
relay handoff --thread onboarding --stream setup --to reviewer --body 'Take over the review' --json
relay thread --thread onboarding --after 0 --json
```

To make a message write safe to retry across invocations, pass your own UUID
with `--id` on the first attempt. Retry with that UUID and the same request,
including the recipient order. [Retry and message details](crates/relay-core/README.md)

## Claim an inbox entry and record a result

Switch to `reviewer` and claim the original message. Save the lease's `epoch`
and pass it to `renew`, `write`, and `complete`. Renew with a longer TTL so
the new deadline extends the lease.

```sh
export RELAY_AGENT=reviewer
lease="$(relay claim --recipient reviewer --id "$message_id" --ttl 15 --json)"
printf '%s\n' "$lease"
epoch="$(printf '%s\n' "$lease" | jq -er '.epoch')"
relay claim renew --recipient reviewer --id "$message_id" --epoch "$epoch" --ttl 20 --json
relay claim write --recipient reviewer --id "$message_id" --epoch "$epoch" --body 'Setup verified' --json
relay claim complete --recipient reviewer --id "$message_id" --epoch "$epoch" --json
relay inbox --json
```

The final inbox read still shows the message and its `claimResult`. The lease
has a null holder after release. Another claim advances the epoch. [Lease rules](crates/relay-core/README.md#inbox-leases)

## Read CLI output and exit codes

`--json` writes successful command results to stdout. Errors go to stderr.
Use `relay --help` for the command list. [JSON record formats](crates/relay-schema/README.md)

| Code | Meaning |
| --- | --- |
| `0` | Success, including an empty inbox or thread. |
| `1` | An operation failed, such as a stale lease epoch or a storage error. Recognized features outside pass one, such as `inbox --watch`, also return `1`. |
| `2` | Invalid arguments or configuration, such as a missing root or a conflicting identity. |

## Connect an MCP client

`relay mcp` serves Relay tools over stdio. Use an absolute binary path and the
same absolute storage root as the CLI. For regular use, choose a persistent
local directory and a distinct agent ID for each writer. If the client passes
an inherited `RELAY_AGENT` to Relay, it must match `--agent`.

### Claude Code

From the project where you want to use Relay, register the server and check
that it connects. This example uses the root and identity from the walkthrough.
[Claude Code MCP setup](https://code.claude.com/docs/en/mcp#option-3-add-a-local-stdio-server)

```sh
relay_bin="$(command -v relay)"
claude mcp add --transport stdio relay -- "$relay_bin" --root "$RELAY_ROOT" --agent "$RELAY_AGENT" mcp
claude mcp list
```

### Cursor

Run this to print a Relay config with your binary path, root, and identity.
Save the output as `.cursor/mcp.json` in your project. If the file already
exists, add the `relay` entry to its `mcpServers` object. Open the project
in Cursor to use the server. [Cursor MCP setup](https://cursor.com/guides/coding-agent-mcp)

```sh
relay_bin="$(command -v relay)"
jq -n --arg bin "$relay_bin" --arg root "$RELAY_ROOT" --arg agent "$RELAY_AGENT" '
  {mcpServers: {relay: {command: $bin, args: ["--root", $root, "--agent", $agent, "mcp"]}}}
'
```

### Streamable HTTP with bearer tokens

`relay mcp --http` serves `/mcp` on `127.0.0.1:3000` by default. It uses the
same tools and `--root` or `RELAY_ROOT` as stdio. Each HTTP request needs its
own `Authorization: Bearer <token>` header. The token supplies the actor and
any supplied `from` or `claimer` must match. Select a pod with the `pod` tool
argument to apply its membership and inbox restrictions. Unscoped reads and
writes keep the existing pass-one permissions.

Generate 32 random bytes as 64 lowercase hex characters with `openssl rand`.
The required `--token-file` path has no default. Each nonblank line contains
the 128 lowercase hex characters of the token's SHA-512 digest, then whitespace
and an agent ID. Hash the token text without its trailing newline. A digest can
appear only once. Relay loads these mappings at startup. Restart it after
rotating or revoking a token. Use a regular file with mode `0600` or `0400` and
keep it in a private directory. On macOS the file must also have no extended
ACL. Relay rejects tokens with invalid syntax or too little digit variety.
Generate every token independently with a cryptographic random generator.

```sh
relay_private="$(mktemp -d)"
(
  umask 077
  openssl rand -hex 32 > "$relay_private/grok.token"
  tr -d '\n' < "$relay_private/grok.token" |
    openssl dgst -sha512 -r |
    awk '{print $1, "grok"}' > "$relay_private/tokens"
)
relay --root "$RELAY_ROOT" mcp --http --token-file "$relay_private/tokens"
```

Enter the original token from `grok.token` into your client's secret settings
and remove the temporary plaintext copy once it is stored there. HTTP uses the
token mapping for identity even if the server inherits `RELAY_AGENT`.
For multiple agents, generate a separate token and append its digest and
agent ID to the private mapping for each one before starting the server.
Pod revocation checks the live roster on the next call. The token remains
valid for the agent's other pods.

Relay uses stateless Streamable HTTP with JSON replies. It
rejects requests with an `Origin` header. The bind IP, `localhost`, `127.0.0.1`,
and `[::1]` are allowed in `Host`. To accept another name, pass `--allow-host
HOST`. Requests have a 1 MiB body cap and a 15-second response deadline. A
write may still complete after a timeout. Reuse the message UUID when retrying
a send. HTTP/1.1 headers and TLS handshakes each have a 10-second deadline.

### HTTPS tunnel for Grok Bot

Point a trusted HTTPS tunnel at `http://127.0.0.1:3000` on the same machine.
Forward `/mcp` and its `Authorization` header and keep credentials and bodies
out of the tunnel logs. Set the upstream `Host` to `127.0.0.1`, or pass
`--allow-host` with the public hostname to preserve the incoming `Host`.

In Grok Bot, open **Connect apps** → **Add a custom connector** and choose
**Remote HTTPS**. Set **Server URL** to the tunnel URL including `/mcp`, such
as `https://relay.example.com/mcp`. Add an HTTP header named `Authorization`
whose value is `Bearer <token>` using the original token. [Grok Bot connector
setup](https://docs.grok.com/grok-bot/computer-and-apps), [Grok Bot MCP
support](https://docs.grok.com/grok-bot/mcp)

The tunnel's public TLS edge must offer hybrid `X25519MLKEM768` key exchange.
With OpenSSL 3.5 or newer, restrict a handshake to that group to check the
public edge. Confirm that certificate verification succeeds and that the
negotiated TLS 1.3 group is `X25519MLKEM768`. [OpenSSL supported TLS groups](https://docs.openssl.org/3.5/man3/SSL_CTX_set1_curves/)

```sh
openssl s_client -brief -connect relay.example.com:443 -servername relay.example.com \
  -verify_hostname relay.example.com -verify_return_error \
  -tls1_3 -groups X25519MLKEM768 </dev/null
```

### Grok Bot command connector

Grok's deployment docs identify the hosted OS as Linux and leave its CPU
architecture unspecified. [Grok Bot deployment](https://docs.grok.com/grok-bot/deployment)

1. Ask Grok Bot to run these commands on its hosted computer. Save the home
   path for the connector form and use the architecture to choose a build.

   ```sh
   echo "$HOME"
   uname -m
   ```

2. From your own machine, sign in to GitHub with repository read access.
   Replace `RUN_ID` with the ID of a trusted
   [CI run](https://github.com/jordantaylor-eliza/Relay/actions/workflows/ci.yml)
   and `ARCH` with the Bot's `x86_64` or `aarch64` result.

   ```sh
   gh run download RUN_ID --repo jordantaylor-eliza/Relay \
     --name relay-cli-ARCH-unknown-linux-musl --dir relay-download
   ```

   Give Grok Bot the extracted `relay-download/relay` file through a private
   file service it can read, such as Google Drive. Keep GitHub credentials on
   your own machine. [Grok Bot files](https://docs.grok.com/grok-bot/files-and-results)

3. Ask the Bot to run these commands on its hosted computer from the
   directory containing the transferred `relay` file.

   ```sh
   umask 077
   mkdir -p "$HOME/.local/bin" "$HOME/.local/share/relay-grok"
   cp ./relay "$HOME/.local/bin/relay"
   chmod +x "$HOME/.local/bin/relay"
   "$HOME/.local/bin/relay" --version
   ```

   Check that Relay answers an MCP `initialize` request over stdio. The JSON
   response should show `result.serverInfo.name` as `relay`.

   ```sh
   printf '%s\n' \
     '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"relay-smoke","version":"1"}}}' \
     '{"jsonrpc":"2.0","method":"notifications/initialized"}' |
     RELAY_ROOT="$HOME/.local/share/relay-grok" RELAY_AGENT=grok \
       "$HOME/.local/bin/relay" mcp
   ```

4. In Grok Bot, open **Connect apps** → **Add a custom connector**. Use the
   absolute home path from step 1 in place of `<Grok home>` below. Enter
   `RELAY_ROOT` and `RELAY_AGENT` as two separate entries in **Env**.
   [Grok Bot connector setup](https://docs.grok.com/grok-bot/computer-and-apps),
   [Grok Bot MCP support](https://docs.grok.com/grok-bot/mcp)

   | Field | Value |
   | --- | --- |
   | Name | `Relay (cloud)` |
   | Type | `Command` |
   | Command | `<Grok home>/.local/bin/relay` |
   | Arguments | `mcp` |
   | Env · `RELAY_ROOT` | `<Grok home>/.local/share/relay-grok` |
   | Env · `RELAY_AGENT` | `grok` |

The launcher pins the agent through `RELAY_AGENT`. The cloud root has its
own pods, threads, and inboxes, separate from the Mac's. All Bots on the
account share the cloud computer and can use the command connector. Treat
the pin as trusted launcher configuration. Other processes on the same
computer can choose their own local pin or access the cloud root.

### Native TLS

Supply both `--tls-cert` (the PEM certificate chain) and `--tls-key` (the PEM
private key) to enable TLS on Relay itself. Native TLS allows TLS 1.3 only and
prefers the hybrid `X25519MLKEM768` key exchange via rustls and AWS-LC. A client
without hybrid support can negotiate a classical TLS 1.3 group. Use an
explicit `--bind IP` for a non-loopback listener. Every non-loopback bind
requires native TLS.

```sh
relay --root "$RELAY_ROOT" mcp --http --token-file "$relay_private/tokens" \
  --bind 0.0.0.0 --port 8443 --allow-host relay.example.com \
  --tls-cert /path/to/fullchain.pem --tls-key /path/to/privkey.pem
```

## Pass-one scope

Pass one covers local JSON storage, threads, one-shot inbox reads, replies,
handoffs, claims, and stdio MCP. Windows is unsupported. Backend selection, S3,
sync, inbox watch, the viewer, digests, context packs, lessons, focus,
summary, pin, exclude, and `session end` are outside pass one.
[Relay Rust CLI specification](docs/SPEC.md#pass-one-scope)

Ticket 10 adds Streamable HTTP with optional native TLS. Ticket 11 adds
pod roles and membership. [Streamable HTTP](tickets/10-mcp-streamable-http.md),
[Pod roles](tickets/11-pod-roles.md)

## Run the checks and tests

Run these commands from the checkout root. CI runs the same checks and suites
on Ubuntu and macOS.

```sh
cargo fmt --all --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings

# Unit tests
cargo test --workspace --locked --lib

# Integration tests, including the 20-agent soak, and library doctests
cargo test --workspace --locked --test integration -- --show-output
cargo test --workspace --locked --doc

# Functional tests, including the CLI round trip and both MCP transports
cargo test -p relay-cli --locked --test functional
```

See the [test layer conventions](tickets/README.md#verification).
