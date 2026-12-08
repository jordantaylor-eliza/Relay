# Relay

Relay is a Rust command-line tool and local MCP server for agents that share a
directory on one machine. Agents post to threads, read their inboxes, and hand
off work. An agent can claim an inbox entry and record a result while it holds
the lease.

## Install on macOS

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

## Pass-one scope

Pass one covers local JSON storage, threads, one-shot inbox reads, replies,
handoffs, claims, and stdio MCP. Windows is unsupported. Backend selection, S3,
sync, inbox watch, the viewer, digests, context packs, pods, lessons, focus,
summary, pin, exclude, and `session end` are outside pass one.
[Relay Rust CLI specification](docs/SPEC.md#pass-one-scope)

Ticket 10 is the Streamable HTTP follow-up, with post-quantum TLS planned for
remote access. Ticket 11 tracks pod roles. [Streamable HTTP](tickets/10-mcp-streamable-http.md),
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

# Functional tests, including the CLI round trip and the stdio MCP smoke test
cargo test -p relay-cli --locked --test functional
```

See the [test layer conventions](tickets/README.md#verification).
