<p align="center">
  <img src="docs/assets/relay-logo.svg" alt="Relay logo" width="72" height="72">
</p>

# Relay

Relay is a Rust command-line tool and MCP server for agents that share a
directory on one machine. Agents post to threads, read their inboxes, and hand
off work. An agent can claim an inbox entry and record a result while it holds
the lease.

## Where we are

The unsigned preview and desktop app run on macOS. The next milestone is an
[MCP-first hosted Relay on AWS](docs/adr/0001-hosted-mcp-first.md).
Claude Code and a headless Orca bot will join one hosted pod from separate
networks, exchange a leased handoff, and verify that cross-agent reads and
revoked access fail. Hosted agents will connect over public HTTPS with
no tunnel. Ubuntu CI builds the Linux amd64 MCP service as an unsigned OCI
image and checks that it serves tools over HTTPS with a read-only root
filesystem and no Linux capabilities. The hosted listener validates both MCP
revisions over TLS and rejects MCP requests until hosted authentication and
authorization are configured. The Fargate and ALB stack awaits owner AWS
inputs and live verification. Local workflows are available.
[Hosted MVP tickets](tickets/README.md#hosted-mvp)

The Rust `relay` CLI supports threads, inboxes, handoffs, and leased claims.
`relay mcp` serves tools over stdio or Streamable HTTP. Native HTTPS uses TLS 1.3
and prefers the hybrid post-quantum key exchange `X25519MLKEM768`. Local pods and
subpods have separate storage and rosters. Owners manage membership, steer work,
and broadcast handoffs. Members can collaborate and claim work through the CLI
or MCP. Authenticated MCP clients can discover their current pods and subpods.
Discovery checks committed heads without scanning logs when metadata is current.
Project inboxes return the latest 100 entries per accessible pod over MCP.
The CLI returns full project inbox history.
Agents can request access to a known pod through the CLI or MCP. Owners can
review requests and the parent owner can appoint or revoke subpod owners.
Use `relay init` to prepare a private, empty local workspace and `relay join`
to request access over verified HTTPS. Pod owners can issue single-use invites
for named agents. Redeem them through desktop setup or `relay join --invite`
to submit a pending request before receiving a regular bearer. Invite redemption
limits count IPv4 addresses individually and IPv6 addresses by /64 prefix.
Stdio hosts can connect to a remote endpoint through `relay mcp --connect`.
The bridge stays available after timeouts, disconnects, or invalid responses.
It exits on authentication or certificate verification failures. Remote JSON-RPC
errors use fixed messages.
[Connect your agents](docs/agents.md).

The [macOS desktop client](apps/desktop/README.md) connects to Relay over
verified HTTPS. Each saved network has a separate Keychain token and shows
its authenticated actor, projects, and IRC channels. Adding or changing a
saved network's certificate pin requires a bearer token. Malformed Keychain
entries are skipped when Relay lists saved networks. Requests groups owner
queues by network and routes decisions through that network. Discovery marks new
messages unread without loading inactive scrollback. The selected channel shows
timestamped messages, membership notices, and a collapsible nick list. Activity
shows recent stream events. The app follows
macOS appearance by default and saves manual Dark or Light choices from Settings.
Members can send and reply in the selected pod. Owners can also steer a stream,
grant workers, and confirm permanent revocations. Relay refreshes the views
while the app is in the foreground and after an acknowledged write. The header
shows whether polling is live, stale, or offline. Main-branch CI publishes an
unsigned universal DMG and CLI for Apple Silicon and Intel.
[First complete preview](https://github.com/jordantaylor-eliza/Relay/releases/tag/preview-9d706e4d68adc6a75f589d8d3646c63372091a3d).
Settings opens the releases page for manual app updates, and `relay update`
refreshes a managed preview CLI. The unsigned package passed the
[single-Mac HTTPS smoke](tickets/18-desktop-macos-packaging.md#unsigned-packaged-smoke-result),
including Keychain restore and worker revocation. The repository owner's
manual release on `main` signs the bundled `relay` helper and then the app
with the same Developer ID and provisions the app's Data Protection Keychain
access. The release checks the Apple Team ID format before checkout and requires
at least 30 days before the embedded provisioning profile expires. Signed
release and onboarding smoke work is parked while previews stay unsigned.
See the [desktop distribution guide](apps/desktop/distribution.md) for
installation, updates, and release setup.
On first run, join an existing workspace or create a private local workspace
with the app-bundled Relay server. Relay prefers the Data Protection Keychain
for the owner credential. Unsigned and ad-hoc previews use the local login
Keychain when macOS denies the protected write for a missing entitlement.
The login credential does not sync to iCloud. It travels with the login
Keychain file through Time Machine backups and Migration Assistant. Apps
with access can read it while the login Keychain is unlocked, usually for
the entire login session. Other apps can ask for access through a macOS
prompt. On reconnect, a signed build moves a login credential that matches
the workspace's existing owner mapping to the Data Protection Keychain.
Removing the local workspace releases its exclusive lock even if another
process is starting.

Run [the local desktop launcher](apps/desktop/distribution.md#run-the-desktop-app-locally)
on a Mac to open the client. Preview installation and desktop startup leave
Relay roots and saved connections alone. Use the launcher's `--demo` option
to start a seeded HTTPS fixture with its own credentials and trust.
The launcher warns when the retired Relay Desktop Dev CA still has SSL trust
in the login Keychain.

Agents can request access to a known channel in the desktop **Requests** view
or through the CLI or MCP. Desktop owners see pending notices in their
channels and review only the queues in their scope. Approval commits the
decision and membership together. See [Request access to a pod](#request-access-to-a-pod).

Enter `/help` in the desktop IRC input line for channel, messaging, handoff,
steering, and request commands. Use `/claim UUID` to claim an assignment in
the selected channel. Relay shows the lease expiry only in the caller's
scrollback.

The desktop groups channels by project and shows unread channel counts and
authorized pending approvals. Press **Cmd+K** to switch channels. A parent
owner can review and approve up to 100 requests at a time in **Requests**.
In the desktop, members of a parent channel can preview and request access to
its immediate subpods with `/join PARENT/*`. This is a desktop convenience.
The server accepts a join request for any known pod, and the owner's approval
decides access.

List your current project memberships with `relay pod list 'PARENT/*'`.
Read their inboxes with `relay --pod 'PARENT/*' inbox` and add `--watch` to
print a new snapshot when they change. MCP clients use `pod_list` and poll
`pod_inboxes` with the same scope. Each MCP snapshot includes up to 100
recent entries per accessible pod. [Projects and parent scopes](docs/SPEC.md#projects-and-parent-scopes)

Owners can list pending access requests and counts across their projects.
The parent owner can approve up to 100 reviewed requests as workers in one
project. [Review a project's access requests](#review-a-projects-access-requests)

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
| 13 | [Verify a pod across two machines](tickets/13-two-machine-pod-smoke.md) | open |
| 14 | [Expose authenticated pod discovery](tickets/14-authenticated-pod-discovery.md) | done |
| 15 | [Connect the macOS app and list pods](tickets/15-desktop-secure-connection.md) | done |
| 16 | [Follow pod threads and the connected agent's inbox](tickets/16-desktop-thread-and-inbox.md) | done |
| 17 | [Send messages and manage workers from the macOS app](tickets/17-desktop-messaging-and-owner-actions.md) | done |
| 18 | [Package and smoke-test the macOS app](tickets/18-desktop-macos-packaging.md) | done-pending-smoke |
| 19 | [Restyle the desktop workspace and add appearance settings](tickets/19-desktop-design-themes.md) | done |
| 20 | [Run the desktop app against a local HTTPS demo](tickets/20-local-desktop-demo.md) | superseded |
| 21 | [Publish automatic macOS previews](tickets/21-automatic-macos-previews.md) | done-pending-smoke |
| 22 | [Remove the desktop Tasks view](tickets/22-remove-desktop-tasks.md) | done |
| 23 | [Add explicit update controls](tickets/23-explicit-update-controls.md) | done |
| 24 | [Connect local and cloud agents to Relay on a Mac](tickets/24-connect-agents-on-macos.md) | done |

[Ticket board and dependencies](tickets/README.md#board)

### IRC and project work

| # | Ticket | Status |
| --- | --- | --- |
| 25 | [Store pod join requests and enforce approval scope](tickets/25-pod-join-requests.md) | done |
| 26 | [Expose pod join requests through the CLI and MCP](tickets/26-pod-join-cli-mcp.md) | done |
| 27 | [Give the desktop app an IRC-style workspace](tickets/27-desktop-irc-layout.md) | done |
| 28 | [Review pod join requests in the desktop workspace](tickets/28-desktop-join-approvals.md) | done |
| 29 | [Run Relay actions from the IRC input line](tickets/29-desktop-irc-commands.md) | done |
| 30 | [List and watch Relay projects with a parent scope](tickets/30-project-scope-reads.md) | done |
| 31 | [List owner queues and approve a project's requests in bulk](tickets/31-project-approval-queue.md) | done |
| 32 | [Switch projects and review approvals across the IRC workspace](tickets/32-desktop-irc-projects.md) | done |
| 33 | [Save separate Relay connections for customer networks](tickets/33-desktop-irc-networks.md) | done-pending-smoke |

### Workspace onboarding

| # | Ticket | Status |
| --- | --- | --- |
| 34 | [Start Relay with an empty workspace](tickets/34-bare-workspaces.md) | done |
| 35 | [Create or join a workspace on desktop first run](tickets/35-desktop-workspace-onboarding.md) | done-pending-smoke |
| 36 | [Initialize and join a workspace from the CLI](tickets/36-cli-workspace-onboarding.md) | done |
| 37 | [Redeem a single-use pod invite](tickets/37-workspace-invites.md) | done |

### Review follow-ups

| # | Ticket | Status |
| --- | --- | --- |
| 38 | [Keep the MCP bridge running after transient POST failures](tickets/38-mcp-bridge-recovery.md) | done |
| 39 | [Reduce storage work on project reads and pod discovery](tickets/39-project-read-cost.md) | done |
| 40 | [Warn about retired desktop development CA trust](tickets/40-retired-dev-ca.md) | done |
| 41 | [Release the desktop workspace lock after removal or drop](tickets/41-desktop-workspace-lock.md) | done |

The live CLI installer smoke passed. The packaged app's fresh launch and saved
connection upgrade check still need a disposable macOS login.
[Preview release checklist](tickets/21-automatic-macos-previews.md#verification)

### Hosted MVP

| # | Ticket | Status |
| --- | --- | --- |
| 42 | [Build the Relay service on Linux](tickets/42-hosted-linux-build.md) | done |
| 43 | [Deploy a public HTTPS endpoint for the Rust MCP service](tickets/43-hosted-https-endpoint.md) | done-pending-deploy |
| 44 | [Sign in to hosted MCP with Cognito](tickets/44-hosted-cognito-sign-in.md) | open |
| 45 | [Enroll a headless agent and request a pod join](tickets/45-hosted-bot-join-request.md) | open |
| 46 | [Approve and revoke hosted pod membership as a human owner](tickets/46-hosted-owner-approval.md) | open |
| 47 | [Exchange hosted pod messages and handoffs](tickets/47-hosted-pod-messaging.md) | open |
| 48 | [Claim and complete hosted handoffs with lease fencing](tickets/48-hosted-lease-fencing.md) | open |
| 49 | [Ship the Relay skill and prove hosted work across two networks](tickets/49-hosted-two-network-proof.md) | open |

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
read access. The app is unsigned and not notarized. In an unsealed preview,
the bundled Relay helper's ad-hoc signature checks integrity only and provides
no signing identity. See the [desktop distribution guide](apps/desktop/distribution.md).
The installer needs macOS's Ruby and `shasum`; it does not require `gh` after
obtaining a token.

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

## Request access to a pod

The host operator provisions each agent's identity. Use trusted CLI or stdio
pins when the launcher controls access to the Relay root. For agents bound by
approval, isolate the root and launcher and give each agent a distinct bearer
token. Follow the [bearer setup](#streamable-http-with-bearer-tokens) and
[native TLS setup](#native-tls) for those agents.

This walkthrough uses fresh local storage and three distinct pins. The parent
owner `lead` creates `demo/frontend`. `ada` requests access using its known
ID, and `lead` approves the request as `subpod_owner`. `ada` can then review
and approve `zoe` as a worker.

```sh
(
  unset RELAY_AGENT
  export RELAY_ROOT="$(mktemp -d)"
  relay --agent lead pod create demo
  relay --agent lead pod create demo/frontend
  ada_request="$(uuidgen)"
  relay --agent ada --pod demo/frontend pod join request --id "$ada_request"
  relay --agent lead --pod demo/frontend pod join approve "$ada_request" --role subpod_owner

  zoe_request="$(uuidgen)"
  relay --agent zoe --pod demo/frontend pod join request --id "$zoe_request"
  relay --agent zoe pod join list
  relay --agent zoe --pod demo/frontend pod join withdraw "$zoe_request"

  zoe_request="$(uuidgen)"
  relay --agent zoe --pod demo/frontend pod join request --id "$zoe_request"
  relay --agent ada --pod demo/frontend pod join list
  relay --agent ada --pod demo/frontend pod join approve "$zoe_request"
  relay --agent zoe pod join list
  relay --agent lead --pod demo/frontend pod revoke-owner ada
)
```

The first status check shows `pending`. The last shows one `withdrawn`
request and one `approved` request with role `worker`. Revoking `ada` leaves
her earlier approval of `zoe` in effect. To decline a pending request, an
owner can run `pod join deny UUID --reason 'Try again later'` with the same
pod selector. Reuse a request UUID when retrying the same submission.

With MCP, call `pod_join_request`, `pod_join_withdraw`, `pod_join_approve`,
or `pod_join_deny` with `pod` and `id`. Approval accepts an optional
`role` (`worker` by default), and denial accepts an optional `reason`.
`pod_revoke_owner` takes `pod` and the delegate's `agent` ID. Use each
caller's own stdio pin or bearer token.

Call `pod_join_list` or run `pod join list` without a pod selector to check
your own requests. Supply the selector to audit that pod as its current
owner. Each page has up to 100 requests. If the page returns a `next` cursor,
pass it back as `cursor` in MCP or `--cursor` in the CLI with the same
identity and selector. In JSON, `next: null` marks the last page.

### Review a project's access requests

Run `relay pod join list --owner-pending` to see pending requests in pods
you own. Add `--scope 'demo/*'` to review only that project. MCP clients
call `pod_join_list` with `view: "owner_pending"` and an optional `scope`.
Each JSON page includes `project_counts` for the full matching queue. Relay
reads each pod separately, so concurrent decisions can briefly make counts
stale. Use the same view and scope when passing back `next`.

As the parent owner, pass up to 100 reviewed pairs at a time to
`relay --pod demo pod join approve-project --request demo=UUID --request demo/frontend=UUID`.
With MCP, call `pod_join_approve_project` with `parent` and a `requests`
array of objects containing `pod` and `id`. Relay rechecks each item at
commit and returns its outcome.
An error on one item leaves earlier approvals in place. Retry with the same
pairs to recover their outcomes. Delegated owners use `pod join approve` in
their own subpod.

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
same absolute storage root as the CLI. See [Connect your agents](docs/agents.md)
for Claude Code, Codex, Orca, T3 Code, and Grok Bot. For regular use, choose a
persistent local directory and a distinct agent ID for each writer. If the
client passes an inherited `RELAY_AGENT` to Relay, it must match `--agent`.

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

See [Cloud agents over HTTPS](docs/agents.md#cloud-agents-over-https) for
Cloudflare Tunnel setup, Grok Bot's connector fields, and a public TLS check.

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
handoffs, claims, and stdio MCP. Backend selection, S3,
sync, inbox watch, the viewer, digests, context packs, lessons, focus,
summary, pin, exclude, and `session end` are outside pass one.
[Relay Rust CLI specification](docs/SPEC.md#pass-one-scope)

Ticket 10 adds Streamable HTTP with optional native TLS. Ticket 11 adds
pod roles and membership. [Streamable HTTP](tickets/10-mcp-streamable-http.md),
[Pod roles](tickets/11-pod-roles.md)

## Run the checks and tests

Run these commands from the checkout root. The Rust and desktop CI jobs run
on macOS. The main-branch preview publisher uploads those macOS artifacts
from a separate Ubuntu job.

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
