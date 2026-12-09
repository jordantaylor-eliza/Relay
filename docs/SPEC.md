# Relay Rust CLI

Build a single `relay` binary in Rust for shared agent threads, inboxes, and claim leases. Base the implementation stack on this repository's `main`. PR 01 removes the TypeScript and Bun scaffold. The Rust implementation owns its wire format, disk format, and tests. The [owner's original plan](archive/rust-cli-port-plan.md) is preserved in the archive. Section 9 maps its references to the historical scaffold at `ab4918e`.

This is an implementation plan. Begin code changes, implementation PRs, and their CI runs after Jordan approves the plan.

## Pass-one scope

- Define and validate the `Message`, `Lease`, `InboxEntry`, and `ThreadMeta` records with serde.
- Store JSON files in a local directory. Every write is a conditional create or replace.
- Provide `send`, one-shot `inbox`, `handoff`, `thread`, `reply`, and `claim` with `renew`, `complete`, and `write` subcommands.
- Run an MCP server over stdio as `relay mcp`. Its tools and the CLI use the same core operations and local storage.

Backend selection, S3, sync, `inbox --watch`, the viewer, digests, context packs, pods, lessons, focus, summary, pin, exclude, and `session end` are outside pass one. Streamable HTTP is the first follow-up after pass one.

Pods and roles are the next follow-up. See [§11](#11-pods-and-roles).
The macOS desktop client follows in [§12](#12-desktop-client-tauri).

## Glossary

**Workspace.** One Relay root and the parent pods, subpods, and data it
holds. A local CLI or stdio client selects it by root path. In the desktop
IRC interface, one workspace appears as a network identified by its
normalized HTTPS MCP endpoint. Each parent pod and its immediate subpods
form one project inside that workspace.

## 1. Crate layout

Put the Cargo workspace at the repository root.

| Crate under `crates/` | Responsibility |
| --- | --- |
| `relay-schema` | Message and record types, validation, and JSON encoding and decoding |
| `relay-storage` | Storage trait, local directory backend, keys, etags, and precondition errors |
| `relay-core` | Send, handoff, reply, thread log and meta, inbox fanout, and claim fencing |
| `relay-mcp` | MCP tool wrappers that call `relay-core` |
| `relay-cli` | clap front end and the workspace's only binary, `relay` |

## 2. Key crates and configuration

| Use | Crate or approach |
| --- | --- |
| JSON | `serde` and `serde_json` |
| CLI | `clap` with flags such as `--from`, `--to`, `--thread`, `--root`, `--json`, `--ttl`, and `--epoch` |
| Errors | `thiserror` and `anyhow` |
| Message IDs and time | Random IDs from `uuid` and UTC ISO-8601 timestamps from `time` |
| Etags | SHA-512 from `sha2`, encoded as quoted lowercase hex |
| Conditional writes | A directory lock with temporary file and atomic rename, or an equivalent scheme |
| MCP runtime and SDK | `tokio` and the official Rust SDK `rmcp`, pinned exactly to `=3.12.1`. Enable `server`, `macros`, and `transport-io` for stdio. Add `transport-streamable-http-server` in the HTTP follow-up. Upgrade the pin in its own PR. [SDK documentation](https://docs.rs/rmcp/3.12.1/rmcp/) |
| Testing | `assert_cmd`, `insta`, and `proptest` for CLI tests, snapshots, and properties |

`--root` and `RELAY_ROOT` select the local directory. The Rust CLI has no `--backend` switch.

## 3. MCP design

### Stdio

`relay mcp` defaults to stdio for local clients such as Cursor and Claude Code. The pinned SDK supports MCP `2026-07-28` and defines `2025-11-25` as its latest revision with the `initialize` handshake. Exercise an initialize-based client profile in the stdio smoke test. [SDK protocol revisions](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.12.1/crates/rmcp/src/model.rs#L169-L201)

Expose `send`, `inbox`, `thread`, `reply`, `handoff`, and `claim`. The `claim` tool dispatches the `claim`, `renew`, `complete`, and `write` actions. Tool wrappers validate the MCP input and call `relay-core` using the same `relay-storage` backend as the CLI. The core owns append, fanout, and lease rules.

The scaffold's MCP entry point registers shared commands with `@modelcontextprotocol/sdk` 1.32.2 and returns results as JSON text. Its `send`, `inbox`, `thread`, and `claim` inputs are starting points. The Rust tool inputs and outputs can evolve independently. For `reply`, `handoff`, and the new claim actions, there is no reference in this repo. Design from this spec. [Scaffold MCP entry point](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/mcp/src/index.ts), [shared commands](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/commands.ts)

### Agent identity and fencing

Stdio tools accept identity arguments such as `from`, `claimer`, and `agent`. Use `--agent` or `RELAY_AGENT` to pin an identity. When a pin is set, writes run as that identity and the tool rejects a conflicting `from` or `claimer`. Reading another agent's inbox is allowed. The scaffold accepts caller-supplied `from`, `agent`, and `holder` without a configured pin. There is no identity-pin reference in this repo. Design from this spec.

`claim` returns a lease with an `epoch`. `renew`, `complete`, and `write` accept an epoch. `write` requires one. A stale epoch or wrong holder returns a tool error and leaves the protected data intact. The CLI follows the same rules.

### Streamable HTTP after pass one

Ticket 10 adds `relay mcp --http`. By default the server binds to localhost. Binding to `0.0.0.0` or another non-loopback address requires an explicit option. Require a static bearer token and map each token to one agent ID for writes. Reject caller-supplied write identities that conflict with that mapping. Use an HTTPS tunnel for remote access until a separate deployment exists. OAuth is outside the follow-up.

Keep Relay and its storage on the Mac. Local agents can launch `relay mcp` over stdio. Cloud agents such as Grok Bot use Streamable HTTP over a reachable HTTPS endpoint with a separate bearer token per agent. See [Connect your agents](agents.md).

## 4. Schema and on-disk format

The Rust schema owns the JSON contract. The scaffold's [Zod schemas](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/schema.ts) cover the basic message fields, identifier validation, and a claim record. Design the Rust message union and records from this spec where the scaffold has no equivalent.

- `Message` carries an ID, thread, sender, recipients, and message content. Preserve the planned message type union and refinements. A handoff requires a stream and at least one recipient. `steer`, `status`, and `done` require a stream. Reject unknown record fields.
- `InboxEntry` represents a recipient's message and has one lease object for claim state. The lease holds the holder, expiry, and fencing epoch. Omit separate `claimedBy` and `claimedAt` fields. `ThreadMeta` records thread metadata. Defer lesson indexes, focus acknowledgements, checkpoints, and digests.
- Use `threads/{thread}/log/{seq}.json`, `threads/{thread}/meta.json`, and `agents/{agent}/inbox/{messageId}.json`. Define the stream bridge for handoff, status, steer, and done. The scaffold's [sequence and ID keys](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/log.ts) and [inbox claim keys](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/inbox.ts) illustrate key construction. There is no reference for the Rust file layout or stream bridge in this repo. Design from this spec.
- Reject unsafe storage paths, including `..` and empty segments. Sequence padding and a TTL range of 1–1440 minutes are proposed defaults. The scaffold expresses the lease duration as `leaseMs`, up to one day.
- Use one UTC timestamp format, order the thread log by sequence, and order the inbox by time then sequence. Assign sequence zero to the first message of each thread.
- Compute etags as quoted lowercase hex SHA-512 digests of the exact stored bytes. Formatting changes, including whitespace, key order, and trailing newlines, can change the etag.

## 5. Native Rust behaviour checklist

The cached `rust` job runs Format, Check, Clippy, and all three test layers
on `macos-latest`. The desktop app supports only macOS. The hosted MCP service
also builds and runs on Linux amd64. [Linux service build](../tickets/42-hosted-linux-build.md)

| Layer | Placement and scope | CI command |
| --- | --- | --- |
| Unit | Put pure logic and schema tests in `#[cfg(test)]` modules inside each crate's library. Run them without filesystem access or subprocesses. | `cargo test --workspace --locked --lib` |
| Integration | Use one `integration` test target per participating library crate at `crates/<crate>/tests/integration.rs`. Exercise real storage in a temporary directory and call other crates through their public APIs without launching `relay`. Run library doctests in the same step for API contracts such as compile-fail checks. | `cargo test --workspace --locked --test integration` and `cargo test --workspace --locked --doc` |
| Functional | Use the `functional` test target at `crates/relay-cli/tests/functional.rs`. Launch the built `relay` binary with `assert_cmd` for CLI tests and drive `relay mcp` over stdio for MCP tests. | `cargo test -p relay-cli --locked --test functional` |

Keep fixtures in the Rust crates and create valid and invalid Rust examples for schema tests. For every acceptance criterion, record the layer and the exact test or named suite in the ticket's Verification section. The [archived storage integration suite](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/integration/storage.test.ts) and [archived CLI and MCP functional suite](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/functional/entrypoints.test.ts) cover the overlapping behaviours in §9.

| Area | Required behaviour |
| --- | --- |
| Conditional storage | Create requires If-None-Match `*`. A conflict preserves the original body, and exactly one racing create succeeds. Replace requires If-Match with the current etag. Replace rejects a missing object or a stale etag. Storage operations reject unsafe paths. The write API requires a condition. A matching If-None-Match read returns not modified. |
| Send, inbox, thread, reply, and handoff | Append an ordered, gap-free thread log starting at zero, using exclusive create for each sequence. A retry cannot append a duplicate. Update thread meta and write an inbox entry for each recipient. Handoff requires `--to` and `--stream`. |
| Claim and lease fencing | The first claim returns epoch 1. A live foreign lease rejects a competing claim. A repeated claim by the live holder is idempotent. Renew extends expiry at the same epoch. Complete releases the lease. A takeover after expiry or release increments the epoch. Reject writes with a stale epoch or wrong holder. Inject a clock to test expiry and renewal. |
| MCP | Send through MCP lands in the thread and recipient inbox. CLI and MCP use the same storage and fencing paths. A stale-epoch MCP claim write fails. A stdio smoke test initializes the built server, lists the six tools, sends, and claims. |
| 20-agent soak | Run 20 agents with two sends each, 20 replies, and 10 handoffs. Verify all 70 messages, no lost writes, and the lease fencing rules. Drive a claim race at epoch 1 and take over at epoch 2. Exercise takeover after both expiry and release. Context packs and digests are outside the scenario. |

There is no Bun adapter for the Rust binary and no cross-language disk compatibility test.

## 6. Pass-one usage and verification

PR 01 removes the TypeScript entry points and core (`cli/`, `core/`, and `mcp/`), the Bun suites (`tests/`), and the root package, lockfile, and compiler config (`package.json`, `bun.lock`, and `tsconfig.json`). It replaces the Bun jobs with Rust CI and removes the Bun ignore entries. Section 9 links to the historical scaffold.

PR 09 updates `README.md` with installation, CLI commands, local storage configuration, and stdio MCP setup. Exercise the documented usage and run the pass-one suite, including the 20-agent soak and stdio smoke test.

## 7. Stacked PRs

Stack PR 01 on `main` and each later PR on its predecessor. Use plain GitHub pull requests. The [ticket board](../tickets/README.md) lists the dependencies and per-criterion CI verification.

| PR | Scope | Done when |
| --- | --- | --- |
| 01 | TypeScript and Bun removal, Cargo workspace, and Rust CI | The scaffold is removed. Rust CI passes formatting, workspace check, Clippy, and the five crate smoke tests. |
| 02 | `relay-schema` | Examples parse, invalid message shapes fail, and unknown fields are rejected. |
| 03 | `relay-storage` | Conditional storage checklist passes, including racing create, atomic replace, and path safety. |
| 04 | `relay-core` append and read operations | A send writes seq 0, fans out to each recipient, and updates thread meta. Reply and handoff use the same append path. |
| 05 | Claim and lease fencing | Native tests verify claim, renew, complete, takeover, and fenced writes with injected clocks. |
| 06 | `relay-cli` | The built binary exercises every pass-one command and gives a clear exit-1 error for out-of-scope verbs. |
| 07 | 20-agent soak and checklist review | The native soak verifies all 70 messages and claim fencing. The review checks the non-MCP checklist ahead of PR 08. |
| 08 | `relay-mcp` and stdio | CLI and MCP share storage and fencing. The stdio smoke test initializes, lists tools, sends, and claims. |
| 09 | Pass-one usage and verification | The README's examples work with the Rust binary, and the full pass-one suite passes in CI. |
| 10 | First follow-up, `relay mcp --http` | Loopback is the default, bearer tokens pin write identity, and the HTTPS tunnel setup is documented. |
| 12 | Pod storage and local bootstrap | The host can create a pod with one owner. Scoped keys isolate the pod from pass-one operations. |
| 11 | Pod roles and work routing | An owner steers and assigns work. Workers can collaborate and claim work. Role checks cover CLI, stdio, and HTTP. |
| 13 (optional) | Two-machine pod smoke test | A remote worker claims and completes work over verified HTTPS. The owner sees the worker’s reply on the host. |
| 14 | Authenticated pod discovery | MCP returns the caller's identity and current pod memberships, including access to a subpod without its parent. |
| 15 | Desktop connection and pod list | The macOS app connects over verified HTTPS, stores the token in Keychain, and shows the authenticated actor's pods. |
| 16 | Desktop thread and inbox | Originally added activity, inbox claim state, and membership refresh; ticket 22 removes the desktop inbox view. |
| 17 | Desktop messaging and owner actions | Members send and reply. Owners steer and manage workers under the existing server rules. |
| 18 | macOS packaging and smoke test | A signed, notarized universal build completes the owner and worker smoke test against a real Relay server. |

## 8. Risks and mitigations

| Risk | Mitigation |
| --- | --- |
| Missing in-scope behaviour | Use §5 as the pass-one checklist. Review coverage against the historical tests in PR 07 and check MCP coverage in PR 08. Close in-scope gaps before final verification. |
| Conditional-write atomicity and fencing | Exercise racing creates and atomic replacement on both supported CI operating systems. Inject time in lease tests. Increment the epoch on takeover and keep it stable on renew. |
| Format, clocks, and identifiers | Use JSON, content-hash etags, UTC timestamps, random UUIDs, and a documented ordering rule. Record format decisions in the schema and storage PRs. |
| SDK churn and protocol drift | Pin `rmcp`. Use a stdio client profile that Cursor or Claude Code can use and check the Grok Bot profile when HTTP lands. |
| HTTP access to local data | Keep HTTP outside pass one. Require a token with a single write identity, bind locally by default, and document the authenticated HTTPS tunnel. |
| CI time | Run one 20-agent soak per OS and keep the MCP smoke test short. The scaffold has no soak timing baseline. |

## 9. Reference mapping

The source tree used by the original plan is unavailable here. This table maps its references to the historical scaffold in `jordantaylor-eliza/Relay` at `ab4918e`.

| Original reference or behaviour | Scaffold reference and limits |
| --- | --- |
| `schema/src/message.ts` / `MessageSchema` | [`core/src/schema.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/schema.ts) has `sendInput` and `messageSchema`. It has a single `to` and a pod state union. There is no message-kind union, `refs` array, or stream refinement. |
| `schema/src/records.ts` / `LeaseSchema`, `InboxEntrySchema`, `ThreadMetaSchema`, `isActive` | [`core/src/schema.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/schema.ts) has `claimSchema` with holder, token, expiry, and state. [`core/src/inbox.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/inbox.ts) reads messages and claim objects separately. There is no inbox-entry schema, thread-meta schema, `claimedBy` / `claimedAt`, or `isActive` fallback. |
| `core/src/codec.ts` / `etagOf`, trailing newline, and stable JSON shape | [`core/src/storage/local.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/storage/local.ts) hashes stored bodies and wraps the hex digest in quotes. [`core/src/log.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/log.ts) uses plain `JSON.stringify`. There is no shared codec or newline/field-order contract. |
| Thread, meta, inbox, and stream bridge keys | [`core/src/log.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/log.ts) uses encoded thread IDs, `seq/` entries and `ids/` indexes. [`core/src/inbox.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/inbox.ts) uses `inboxes/{agent}/{thread}/{id}` for claims. There is no meta file, recipient fanout file, or stream bridge. |
| CLI and `--root` / `RELAY_ROOT` | [`cli/src/index.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/cli/src/index.ts) takes a verb and a JSON object. [`core/src/storage/open.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/storage/open.ts) uses `RELAY_DIR` and `RELAY_BACKEND`. There is no equivalent flag set. |
| `mcp/src/server.ts` / `createRelayServer` and `serveStdio` | [`mcp/src/index.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/mcp/src/index.ts) registers [shared commands](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/commands.ts) with the TypeScript SDK and connects over stdio. It exposes `send`, `inbox`, `thread`, `claim`, `ack`, `focus`, `set_focus`, `lessons`, and `set_lessons`. There is no reply, handoff, renew, complete, fenced write, identity pin, or HTTP transport. |
| `conformance/storage.test.ts` | [`tests/integration/storage.test.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/integration/storage.test.ts) tests conflicting create, original-body preservation, matching/stale replace, racing create, and racing replace against SQLite and mocked S3. [`PutCondition`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/storage/types.ts) requires a condition. [`tests/unit/core.test.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/unit/core.test.ts) tests identifier encoding. Directory path traversal and not-modified reads have no equivalent. |
| `conformance/protocol.test.ts` send and lease blocks | [`tests/integration/storage.test.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/integration/storage.test.ts) covers gap-free appends from 1, duplicate-ID retries, cursor reads, single-recipient inbox filtering, claim races, expiry takeover, and stale-token rejection on ack. First-token value is not asserted. There is no active-holder idempotency, renewal, release for takeover, fenced write, or multi-recipient fanout case. Ack is terminal. |
| `conformance/cli.test.ts` | [`tests/functional/entrypoints.test.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/functional/entrypoints.test.ts) drives send and thread across processes and shares claims, inbox, and ack with MCP. There is no CLI handoff, reply, renew, complete, or fenced write case. |
| `conformance/mcp.test.ts` | [`tests/functional/entrypoints.test.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/functional/entrypoints.test.ts) connects over stdio, lists tools, sends, reads an inbox, and shares storage with CLI claims and acknowledgements. There is no stdio MCP claim-call or stale-epoch fenced-write test. |
| `conformance/soak.test.ts` and `soak-check.ts` | No reference in this repo. Design from §5. The integration suite exercises smaller concurrent send and claim cases. |
| `schema/examples/*.json` and `invalid/handoff-no-target.json` | No reference in this repo. Design from §4. [`tests/unit/pod-seams.test.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/unit/pod-seams.test.ts) and [`tests/integration/storage.test.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/integration/storage.test.ts) use inline TypeScript fixtures. |
| Scaffold package paths | PR 01 removes [`core/`](https://github.com/jordantaylor-eliza/Relay/tree/ab4918e3e179e649bb69bd2ec723b6e013815295/core/), [`cli/`](https://github.com/jordantaylor-eliza/Relay/tree/ab4918e3e179e649bb69bd2ec723b6e013815295/cli/), and [`mcp/`](https://github.com/jordantaylor-eliza/Relay/tree/ab4918e3e179e649bb69bd2ec723b6e013815295/mcp/). |
| `schema/`, `sync/`, `viewer/`, `conformance/`, and `release/` | These directories are absent. Schemas are in [`core/src/schema.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/schema.ts), and tests are in [`tests/`](https://github.com/jordantaylor-eliza/Relay/tree/ab4918e3e179e649bb69bd2ec723b6e013815295/tests/). |
| Bun workspace and CI/release tooling, README and ROADMAP | [`package.json`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/package.json) is a single root package. [`bun.lock`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/bun.lock), [`tsconfig.json`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/tsconfig.json), [`ci.yml`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/.github/workflows/ci.yml), and [`README.md`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/README.md) exist. There is no release workflow or ROADMAP file. |
| Original baseline and pending AWS-removal work | The implementation stack starts on this repo's `main`. The historical scaffold included SQLite and S3 backends. |

## 10. Open decisions and assumptions

- Confirm the complete message type union and fields, the `InboxEntry` and `ThreadMeta` fields, and the stream bridge keys and behaviour. The source schemas and fixtures are unavailable. PR 02 needs enough examples to define the contract, and PR 04 needs to verify the stream behaviour that pass one exposes.
- Define the retry key and duplicate handling for UUID-generated sends. Decide how retries repair partially written logs, inbox entries, and meta. Define how `reply` locates its parent and how a zero-based thread cursor represents a read from the beginning.
- Specify the protected object and allowed operation for `claim write`. Decide whether renew and complete require an epoch and what readers see once complete releases a lease. The plan requires takeover after release.
- Decide the exact path encoding and sequence padding.
- Specify root defaults and precedence, identity-pin precedence, how HTTP token mappings are configured, and whether HTTP permits cross-agent inbox reads. Stdio explicitly allows cross-agent inbox reads.
- Confirm the assumption that there is no live SQLite or S3 data to migrate. This plan includes no deployment, billing, landing-page work, or AWS teardown.
- The 70-message workload is specified by the owner's plan. Its source soak is unavailable here. The Rust suite and the pinned SDK still need to be built and exercised. Lease-only claims and the new JSON format are planned changes.

## 11. Pods and roles

A pod is a named group of agents with one dedicated thread and a roster.
Agents use the existing stream field to identify a work item within that
thread. One agent can belong to several pods and have a different role in
each. Each pod starts with one owner and can add workers.

Subpods are optional. Each has its own thread, roster, inboxes, claims, and
UUID bindings. Address a top-level pod as `NAME` and a subpod as
`PARENT/CHILD`. Each component follows the existing identifier rules and
child names are unique within their parent. The two-level limit makes every
parent a top-level pod. The thread ID within each scope is the final name
component.

Teams can use subpods as lanes such as `relay/frontend`, `relay/backend`, and
`relay/infrastructure`, or for outcomes such as `relay/outcome-a` and
`relay/outcome-b`. A pod at either level can have an optional purpose,
such as `Lane: frontend` or `Outcome: ship billing`. Relay treats purpose
as descriptive text and applies the same behavior to every pod. Purpose is
set at creation and must contain 1–256 UTF-8 bytes with a non-whitespace
character and no control characters.

### Addressing and work

Use `--pod ID` in the CLI and `pod` in MCP tool arguments to select a pod for
`send`, `reply`, `thread`, `inbox`, `handoff`, and all `claim` actions.
Relay derives the thread from the pod's final name component. An explicit
thread argument, if present, must match. Resolve reply UUIDs and claim targets
within the selected pod. Omitting the selector uses the existing pass-one
namespace. Operations with a pod selector fail if the pod does not exist or
its record is invalid.

- **Steer.** The owner names a stream and a body. The CLI
  `relay --pod ID steer --stream STREAM --body BODY` and the MCP `steer`
  tool append the existing `steer` message kind. Clients decide how to act
  on it.
- **Handoff.** A member uses the existing `handoff` operation with a stream
  and exactly one other current member as recipient. The owner can instead
  select all other current members with `--all` in the CLI or `all: true`
  in MCP.
- **Broadcast recipients.** For steer and broadcast handoff, Relay delivers
  to every other current member’s pod inbox. It derives the recipients from
  the roster. An empty broadcast or a request that also supplies explicit
  recipients fails.
- **Claims and results.** Each handoff recipient gets its own inbox entry and
  lease. A broadcast creates one assignment per recipient. Use a targeted
  handoff when one agent should take the work. Pod members use the existing
  claim, renew, write, and complete actions on their own inbox entries.
  The actor is both the recipient and the lease holder. Existing epoch and
  expiry rules still apply. Workers can report progress in send or reply
  messages and store a result with `claim write`. To share the result with
  the owner, reply in the pod thread.
- **Retry.** Order the derived recipients by agent ID. The message UUID
  binds the submitted request, including its addressing mode, and its
  expanded recipients. A committed retry by an authorized sender returns
  the original message and repairs missing fanout for original recipients
  who are still members. It skips revoked recipients and never fans out to
  later members. When a reservation has no committed message, reauthorize
  the caller and validate the targets against the current roster. If the
  expanded recipient list has changed, report a conflict and require a new
  UUID.

### Permissions and membership

| Action within an existing pod | Owner | Worker | Non-member or revoked worker |
| --- | --- | --- | --- |
| Read the roster and thread history | Yes | Yes | No |
| Read an inbox | Own | Own | No |
| Send or reply with current members as recipients | Yes | Yes | No |
| Hand off a stream to one other current member | Yes | Yes | No |
| Claim, renew, write, or complete work | Own inbox and live lease where required | Own inbox and live lease where required | No |
| Steer a stream across the pod | Yes | No | No |
| Hand off a stream to the whole pod | Yes | No | No |
| Grant or revoke worker membership | Yes | No | No |

The host operator creates a pod using the local CLI and a pinned identity.
For example, `relay --agent lead pod create alpha` makes `lead` the sole
owner of `alpha`. An existing pod ID is a conflict. The bootstrap command is
local to the host. The recorded owner of an existing top-level pod can
create a subpod using `relay --agent lead pod create alpha/child`. This
records the pinned creator as the child's owner. Add `--purpose TEXT` to
either form to describe the pod. `relay --pod ID pod show` includes the
purpose when present and lists immediate subpod IDs.

Ticket 11 adds `relay --pod ID pod grant AGENT` and
`relay --pod ID pod revoke AGENT` and the MCP tools `pod_show`, `pod_grant`,
and `pod_revoke`, which take the same `pod` selector. Grant and revoke also
take one target worker agent ID. A grant of an active worker or revocation
of an already revoked worker succeeds without changing the roster. Revoking
an unknown worker or attempting to alter the owner's role returns an error.

The authenticated actor proves membership by matching a current roster
entry. The server or trusted launcher supplies the actor. A grant targets an
agent ID and a separate credential or launch configuration lets that agent
act as that ID. A new member can read the full thread history. Their inbox
receives messages addressed to them after the grant. Revocation takes effect for new reads
and commits when the roster write succeeds, including claim actions on
existing leases and message retries. Existing records and copies already
returned to clients remain. Revoked IDs stay recorded in the pod. Admit a
returning worker under a fresh agent ID so an old lease cannot become usable
again. The initial owner is fixed.

The parent pod's owner is an owner of every subpod and can read, steer,
broadcast, grant, and revoke there. Local bootstrap records that same
owner in each child roster. A subpod role confers no access to the parent
or sibling subpods. Grant workers access to each subpod separately.

### Join requests and delegated ownership

[Ticket 25](../tickets/25-pod-join-requests.md) and
[ticket 26](../tickets/26-pod-join-cli-mcp.md) add an approval path
alongside direct grants. The requester supplies a known pod ID and a request
UUID. The trusted local CLI or stdio pin, or the HTTP bearer mapping, supplies
the requester. A pending request confers no pod membership or access to its
roster, history, inboxes, or work. The caller's membership list changes only
after approval commits. Credential provisioning remains with the host operator.

| Action | Who can do it |
| --- | --- |
| Request access | An authenticated non-member for itself. Permanently revoked IDs are ineligible in that scope. |
| Read requests | Current owners in the target channel can read its request history. Any authenticated agent can list its own requests across scopes, including denied and withdrawn requests. |
| Withdraw a pending request | The original requester. |
| Approve as `worker` or deny | The immutable parent owner in the parent and all subpods. A delegated owner in its own subpod. |
| Approve as `subpod_owner` | The parent owner in a subpod. |
| Permanently revoke a delegated owner | The parent owner in the delegate's subpod. |

Worker is the default approval role. A delegated owner has the existing
owner permissions within their subpod, including worker management, steer,
and broadcast. Their role grants no access to the parent or siblings and no
authority over other owners. The parent owner keeps ownership of every
subpod. A new delegate joins as an eligible non-member through approval.
Promotion of an active worker and ownership transfer are deferred. A revoked
delegate remains recorded and needs a fresh agent ID to return to the scope.
Revoking an owner leaves their earlier decisions in effect.

Relay permits one pending request per agent per pod. The pod and non-nil
request UUID identify the record. Resubmitting that UUID as its original
requester returns the recorded state, including a terminal state. A new
UUID while pending returns the existing request ID to the requester and
reports a conflict. Pending requests do not expire on a timer. Denial and
withdrawal close the request and let an eligible agent reapply with a fresh
UUID. New requests conflict after ten denials or withdrawals by the same
agent in one pod. A direct grant for an agent with a pending request
conflicts. An owner can still grant workers who have no pending request.
Before deciding or replaying a decision, Relay checks the actor's current
authority and the request's scope. An exact retry by the same authorized
decision maker returns the original outcome. A conflicting or stale decision
leaves state intact.

The request record keeps the target pod, UUID, requester, server creation
time, and terminal state. A terminal transition records its actor and time,
the role on approval, or an optional reason on denial. A reason uses the same
1–256 UTF-8 byte validation as pod purpose. Return request details only in
authorized request responses. Keep them out of `pod_show`, `pod_list`, errors,
and diagnostics. Use safe errors for unknown scope, invalid state, and denied
access. A caller can submit an explicit pod ID, and the API provides no
directory of pods it can request. Use a maximum of 100 request records per
page and bind any continuation to the authenticated actor and list scope.

### Projects and parent scopes

[Ticket 30](../tickets/30-project-scope-reads.md) adds project reads. A
project is the parent pod and its immediate subpods on one endpoint. An
agent can own or belong to several projects. `ib-financial-mesh/*` matches
`ib-financial-mesh` and its subpods. Match the parent ID exactly. The only
wildcard syntax is `PARENT/*`.

Use a parent pattern with `relay pod list 'PARENT/*'` or the `scope` argument
to MCP `pod_list`. Omit the pattern to list all current memberships. Return
only the parent and subpods where the actor is a current member. A caller
with access to a child alone can still use the parent pattern to find it.
`relay --pod 'PARENT/*' inbox` and MCP `pod_inboxes` read the authenticated
actor's entries in each matching membership, labeled by full pod ID. The
CLI `inbox --watch` polls every five seconds and prints changed snapshots.
With `--json`, each snapshot is a single JSON array on its own line. MCP
clients poll `pod_inboxes` for the latest 100 entries per accessible pod.
Each snapshot checks the current roster and omits removed scopes. Wildcards
confer no membership and are invalid for single-pod writes.

### Project approval queues

[Ticket 31](../tickets/31-project-approval-queue.md) gives an owner one list
of pending requests in the projects and subpods they currently own on an
endpoint. A `PARENT/*` filter narrows that list without adding rights. Return
the count of visible pending requests per project and page the request
records. Scoped owners and requesters keep their individual request views.

The immutable parent owner can approve the reviewed requests for the parent
and its subpods in one action. The action receives the parent ID and an
explicit list of pod IDs and request UUIDs. Each listed request receives
`worker` when approved. Relay checks every item in its own scope and
records one outcome per request under the existing lock and etag rules. A
stale or failed item leaves earlier successful decisions intact. Retrying
the same set uses the existing decision replay rules and excludes requests
that arrived after the review. Delegated owners use individual decisions
in their own subpod.

### Storage and commit order

Use `pods/{name}/` for a top-level pod and
`pods/{parent}/subpods/{name}/` for a subpod inside the configured Relay root.
Use the existing storage key rules for every component. Store the full pod
ID, parent when applicable, immutable owner ID, workers, and optional
purpose together in `pod.json` at that prefix. The pod ID and parent must
match the storage key. Create the record with an exclusive conditional write
and replace it with an etag check. A revoked worker remains in the record as
revoked. Keep tokens and transport credentials in the host configuration.

Within the pod prefix, reuse `threads/{name}/log/{seq}.json`,
`threads/{name}/meta.json`, `agents/{agent}/inbox/{messageId}.json`, and
`message-ids/{id}.json`. Use the existing message, inbox, and lease formats.
A pod UUID lookup starts within that prefix. The same names and UUIDs in
another pod or the pass-one namespace refer to independent objects.
Pass-one operations without a pod selector keep their current behavior and
cannot address those keys. Bootstrap stays local to the host. CLI, stdio,
and HTTP work and roster operations enforce the permissions table.

Use the existing root lock to order roster changes against pod operations.
Check the actor, derive the recipients, and commit protected writes under
the same lock as roster changes. A revoke ordered before a message or lease
commit denies the removed actor's write. A message ordered first keeps its
log entry, with fanout repair subject to the retry rule above. Reads check
membership and take their storage snapshot under the same lock. Use storage
operations that share the held lock for these checks and writes. Keep the
authorization rules in the shared core for CLI, stdio, and HTTP.
Denied calls leave the log, inboxes, leases, roster, and UUID bindings intact.

For join approvals, extend `pod.json` with delegated owner state and request
records. Legacy records without those fields load with empty lists. Keep
the fixed owner field and its parent consistency check. Validate the target
scope, roster, and request invariants under the root lock. Write the new role
and terminal audit outcome in one etag-guarded replacement. A failed
replacement publishes neither. Revocation, withdrawal, approval, denial,
and direct grants share that commit order. Derive member and owner views
from the committed roster and return explicit public roster fields so
request data stays private.

### One Mac, then two machines

Direct-root CLI and stdio are fully trusted local agent modes. A launcher
asserts the identity with `--agent` or `RELAY_AGENT`. Pod operations require
a pin, reject conflicting actor arguments, and scope inbox and claim targets
to that actor. Any agent given root access is fully trusted. It can choose
another pin or edit the root, so approval cannot bind it. For agents that
must be bound by approval, use individual bearers over loopback HTTPS and
isolate the root, server configuration, and owner credentials from those
agents with OS permissions or sandboxing.

For two machines, keep the directory on one host. Give each client a separate
random bearer token and use the existing Streamable HTTP `/mcp` endpoint over
HTTPS. Every request uses the token-to-agent mapping as its actor. Request
arguments and the client machine cannot choose a different identity. Pod
revocation changes authorization on the next operation without restarting
the server. Rotate a compromised token in the host's private digest file
and restart the server as in ticket 10. A token can still authenticate for
other pods where its agent remains a member.

Use the host's native TLS 1.3 endpoint and verify its certificate and hostname
for the two-machine smoke test. Verify that the test connection negotiates
hybrid `X25519MLKEM768` key exchange. Ticket 10's TLS implementation prefers
the hybrid group and supports classical fallback. A verified HTTPS tunnel
can also carry MCP if its trusted public TLS endpoint meets the same test
requirements. The hybrid group protects key establishment. This design
trusts the server, the certificate validation chain, and possession of the
agent's bearer token for authentication.

### Deferred

Multiple owners of a top-level pod, ownership transfer, reactivating a
revoked ID, observer roles, and pod deletion are deferred.
So are multiple threads per pod, single-winner claims across broadcast
recipients, dedicated `status` and `done` writers, and automatic reaction to
`steer`.
Keep network filesystems, replication, offline writes, a peer sequencer,
group encryption, message signatures, and OAuth outside this stack. The
[archived P2P design](archive/p2p-pods/docs/SPEC.md) uses explicit membership
and ordered commits. This follow-up enforces both at the existing storage
host.

## 12. Desktop client (Tauri)

### Users and v1 screens

Give pod owners a macOS app to watch lanes and outcomes, follow stream activity,
steer work, and grant or revoke workers. Workers can follow the conversation and send or reply to current pod members.
Agents read assignments and manage claims through the CLI or MCP.

| Screen | v1 behavior |
| --- | --- |
| Connection | Configure one Relay HTTPS endpoint and bearer token. Show the agent ID returned by the server, connection state, and reconnect or forget controls. |
| Pods and thread | List accessible pods and subpods with their purpose and the caller's role. Select a pod, follow its shared thread and stream events, and send or reply. An owner can steer a named stream. |
| Roster | Show the owner and workers for the selected pod. Owners can grant a worker by agent ID or confirm a permanent revocation. Credential provisioning and token rotation stay with the host operator. |

### Transport and identity

| Option | Trade-off |
| --- | --- |
| Link `relay-core` and `relay-storage` in Tauri | A trusted launcher can pin an agent against a local root and skip running a server. The app needs direct filesystem access, and the pin depends on who can launch the app or write the root. Remote use needs another transport. |
| Connect to `relay mcp --http` from Rust | One client works with a Relay host on the same Mac or across the network. Relay keeps the root and enforces token identity, membership, and write ordering. An operator must provision the endpoint, certificate, and token. |
| Support both behind a client trait | Keeps UI calls consistent and supports direct local access, at the cost of two implementations, two identity models, and twice the transport paths to verify. |

Use the MCP client for v1. The Rust backend connects to an operator-managed
server over verified HTTPS, including when the server runs on the same Mac.
Keep HTTP-only loopback in the existing CLI/MCP workflows. Use the server's
stateless Streamable HTTP profile exercised by the existing functional suite
(`initialize` at MCP `2025-11-25`, `notifications/initialized`, `tools/list`,
and `tools/call`). Send the bearer token with every request. Check that the
required tools are present and show an upgrade message for an older Relay
server. The server's token mapping supplies
the actor on every request. Omit sender, claimer, and inbox recipient fields
from desktop commands. A grant or revoke target is a separate field. A future
direct-root mode would take its pin from a trusted launcher outside the UI.

Ticket 14 adds the read-only MCP tool `pod_list`. With no scope argument,
it returns the authenticated actor and a list of all current membership summaries
with full pod ID, optional purpose, and effective role (`owner` or `worker`).
Use a consistent snapshot of the existing records and membership checks.
Include a subpod even if the caller lacks access to its parent. In that case
the full `PARENT/CHILD` ID still names the accessible subpod. Return no summary
for inaccessible pods, and return an empty list with the actor ID when the
caller has no pods. The UI builds its navigation from that list. Continue to
use `pod_show` for the selected roster and use a pod selector in every work
call. The server authorizes each call even when a screen's role is stale.

### UI and refresh

Use a single window with React, TypeScript, Vite, local component state, and
plain CSS. Vite bundles the frontend assets for the release WebView. Keep
IPC commands specific to the app's workflows. [Tauri Vite setup](https://v2.tauri.app/start/frontend/vite/)

| IPC commands | Rust backend responsibility |
| --- | --- |
| `connect`, `connection_status`, `disconnect`, `forget_connection` | Validate the endpoint, manage its Keychain credential and connection, and return safe status and server-supplied identity. |
| `list_pods`, `read_pod`, `read_thread` | Call `pod_list`, `pod_show`, and `thread`. Decode Relay's JSON results into typed view data and keep thread sequence cursors lossless across IPC. |
| `send`, `reply`, `steer`, `grant_worker`, `revoke_worker` | Validate inputs and call the corresponding typed Relay tools. For message writes, reuse the same UUID and unchanged request if the outcome of a write is uncertain. |

Poll the selected views and the caller's pod list while the window is in the
foreground. Start at five seconds between completed polls, back off on
transport errors, and refresh immediately on focus, pod selection, explicit
refresh, or a successful write. Use the thread's exclusive `after` cursor to
append only new messages. Discard responses for an old connection or selection.
Show a stale state on network failure and suspend writes until reconnected.
Clear the affected view and its pending writes when access is lost, and clear
all views on disconnect, credential replacement, or authentication failure.
`inbox --watch` is unimplemented. A filesystem watcher would couple the app
to local storage and miss remote changes. A push channel can follow once the
server supports authorized subscriptions.

### IRC workspace

[Ticket 27](../tickets/27-desktop-irc-layout.md) gives the macOS shell the
name Relay and the tagline "AI IRC". Use the bundled IBM Plex Mono and the
existing high-contrast monochrome Dark, Light, and System appearance choices.
Keep the existing Relay app and CLI executable names, repository, crates,
Settings, and explicit update controls.

Show the agent's accessible pods as channels such as `#relay` and
`#relay/frontend`, with a child-only channel selectable by its full name.
Use an authenticated committed message head in discovery to mark inactive
channels unread without fetching their scrollback. Keep last-seen cursors in
memory for the connection. Use the first discovery as the baseline for
inactive channels and clear a marker when the channel's latest messages are
visible at the end of the buffer. Keep cursors lossless and remove cached
state on access loss or disconnect.

The center pane shows sequence-ordered scrollback with local 24-hour
timestamps and agent IDs as nicks. Preserve the scroll position while the
user reads older messages. A committed handoff appears once as a system
notice. Changes between successful roster snapshots produce join and part
notices, with the first snapshot as the baseline. A claim made from the
desktop adds an acknowledgment only to the caller's buffer. These notices
require neither a shared claim feed nor desktop inbox polling.

The nick list labels the parent owner with `~`, a delegated subpod owner with
`@`, and workers with `+`. Keep role text available to assistive technology.
The composer uses a single input line with the recipient picker and reply
context for plain messages. Desktop sending, replies, and owner actions stay
channel-scoped. Keep Activity and Settings available and leave Tasks removed.

### Desktop join requests

[Ticket 28](../tickets/28-desktop-join-approvals.md) adds the Requests view
and private channel notices. An authenticated agent can enter a known
channel ID, see its own request states, and withdraw a pending request even
if the channel is inaccessible. The Requests view groups review queues by
channel for current owners. The parent owner can review the parent and every
subpod. A delegated owner can review their own subpod.

Pending request notices appear once per request in the target channel for
current owners. Other members see ordinary join notices when the roster
changes. They cannot see someone else's requests. After a decision, show who
approved and the granted role to the requester and owners in scope. Denial
reasons appear as plain text in Requests only. Refresh membership and request
state after a decision. Discard stale results and pending actions after a
scope or session change. Clear private queue data when the connection loses
owner authority. Typed Rust commands call the server with the connected
credential and use the server's current authorization for every action.

### Desktop slash commands

[Ticket 29](../tickets/29-desktop-irc-commands.md) maps slash commands to
typed actions. Commands use the selected channel unless they name another
scope. Ordinary text uses the existing recipient picker or reply mode.

| Command | Action |
| --- | --- |
| `/join #POD` | Open an accessible channel or submit a request for that exact pod ID. The command is available without a selected channel. |
| `/msg NICK TEXT` | Send to one current member. The message appears in the shared thread. |
| `/handoff STREAM NICK TEXT` | Hand off work to one current member. Owners can use `--all` in place of `NICK`. |
| `/steer STREAM TEXT` | Steer a stream as an owner. |
| `/claim UUID` | Acquire the caller's lease on that assignment with the default TTL. Show the acknowledged expiry only to the caller. |
| `/approve UUID [worker\|subpod_owner]` | Approve a pending request. Apply the same default role and authorization as Requests. |
| `/deny UUID [REASON]` | Deny a pending request with an optional reason. |
| `/withdraw UUID` | Withdraw the caller's pending request in the selected channel. Use Requests when the channel is inaccessible. |
| `/topic` | Show the selected pod's purpose. Purpose is set at creation. |
| `/help` and `//TEXT` | Show command syntax or send text that starts with a literal slash. |

Unknown and malformed commands show local feedback and make no write.
Reuse the same UUID and input for a message or request retry. An uncertain
claim acquisition requires an explicit command to try again. Keep all
drafts, command feedback, and local notices bound to the active session.

### Desktop projects and owner overview

[Ticket 32](../tickets/32-desktop-irc-projects.md) groups the channels on
one endpoint under collapsible project names such as `ib-financial-mesh`,
`foo-project`, and `bar-project`. Show the number of unread channels and
pending approvals the actor can review in each project. The quick switcher
and filter match accessible channels only. A child-only member sees its
project label and its accessible children.

Requests shows the pending queues for all projects the connected agent can
review. An authorized parent owner can preview every pending request in one
project, confirm **Approve all for this project**, and see each result.
Delegated owners can review and resolve requests in their own subpods one at
a time. Refresh counts and clear private data when authority changes.

`/join ib-financial-mesh/*` uses the project pattern. A current member of the
parent can preview its parent and child IDs using the existing parent roster
response. The desktop client checks parent membership before sending a
pattern request. Existing memberships stay as they are. After confirmation,
Relay processes a separate join request for each confirmed child the actor has yet
to join. Each child applies its own eligibility and approval rules. Retry
only the confirmed IDs. An agent without parent membership can first use
`/join #ib-financial-mesh` to request the parent by exact ID.

### Saved Relay networks

[Ticket 33](../tickets/33-desktop-irc-networks.md) adds saved connections so
a forward-deployed engineer can work with separate customer servers. A
network represents one [workspace](#glossary). Save one named
profile and one Keychain token per endpoint. Load the existing connection
as the first profile after upgrade. Keep the actor, TLS connection, pod
data, and authorization distinct for each profile, even when actor and pod
IDs match on different endpoints.

Show networks as top-level groups. The active network and channel own the
composer, scrollback, and write feedback. The owner overview can list
queues from separately authenticated networks under their own headings.
Route a decision using the session for the network displayed on that
request. Bulk approval applies to one project on one endpoint. Clear a
network's private data on disconnect or authentication failure. Preserve
other authenticated networks when one becomes unavailable.

### Workspace onboarding

[Ticket 34](../tickets/34-bare-workspaces.md) keeps installation and fresh
roots empty. The desktop development launcher seeds its isolated fixture
only with `--demo`. Normal and packaged launches exclude demo credentials
and certificate trust. In a connected workspace with no accessible channels,
guide the user to create a first pod locally or request a known pod.

[Ticket 36](../tickets/36-cli-workspace-onboarding.md) adds `relay init`
for an empty, user-owned root with mode `0700` and a trusted owner pin.
Refuse symlinked roots and group- or world-writable parent directories.
The first local `pod create` records the pinned owner. Fully trusted local
agents use `pod join request` with their own pins. Agents using HTTPS use
`relay join` with an exact pod ID, request UUID, verified endpoint, and
separately supplied bearer. Retrying with the same UUID returns the recorded
state through the existing join request operation. `--spki-sha512 HEX`
pins one endpoint's leaf key in place of chain validation and retains
endpoint name verification. Stdio-only hosts run `relay mcp --connect`
with the same pin and a private bearer file.

[Ticket 35](../tickets/35-desktop-workspace-onboarding.md) gives an
unsaved desktop setup two choices. Saved connections keep their reconnect
path. Setup uses the same endpoint-scoped credential as the network UI.

- **Create a new workspace** prepares one private root on this Mac. The
  desktop backend creates the first parent pod through local bootstrap
  using its own trusted pin. The app manages Relay on loopback HTTPS and
  keeps its owner bearer in Keychain. Setup gives each other agent the
  endpoint, certificate pin, and its own bearer. Setup instructions omit
  the root path, owner pin, and owner bearer. CLI and stdio clients use
  ticket 36's pinned HTTPS connection. See [Connect your agents](agents.md).
- **Join an existing workspace** connects to the owner's HTTPS endpoint
  with the issued token. Open a channel already accessible to the caller
  or request the exact channel ID supplied by its owner. Pending access
  follows the same Requests workflow and approval rules as other joins.

[Ticket 37](../tickets/37-workspace-invites.md) follows token-based
onboarding. An invite binds one intended identity to one pod on one
endpoint. The verified HTTPS redemption entry point accepts the invite
secret and a request UUID before the agent has a regular bearer. Relay
looks up the secret by its SHA-512 digest. Limits on each pod cap redemption
work, while the secret controls access. One commit consumes the secret and
records a pending request.
An exact retry can return its recorded request until the invite expires.
Other invalid invites return the same error. Existing pod owners decide in
Requests. After approval, the operator provides the regular bearer separately.

### Security

- Explicitly register custom commands in `AppManifest::commands` and list
  their permissions in one capability for the bundled `main` WebView. Tauri
  otherwise exposes registered app commands to every window and WebView by
  default. Expose no generic MCP, shell, filesystem, HTTP, or Keychain IPC.
  [Tauri capabilities](https://v2.tauri.app/security/capabilities/), [permissions](https://v2.tauri.app/security/permissions/)
- Ship a restrictive production CSP for bundled assets and required Tauri IPC.
  Block remote navigation, frames, scripts, and WebView network requests. Render
  message bodies and purpose text as plain text. Keep dev-server allowances
  confined to development. [Tauri CSP](https://v2.tauri.app/security/csp/)
- Accept a token through a masked field for setup, clear it from the form on
  submission, and keep access to it in Rust thereafter. Store it as a macOS
  Keychain password item scoped to the app and exact normalized endpoint
  after Relay accepts the connection.
  Forgetting the connection deletes that item. Changing the endpoint requires
  a freshly supplied token. Persist only non-secret connection settings outside
  Keychain. Keep messages and drafts in memory. Logs, diagnostics, and error
  messages must omit tokens, authorization headers, and message or result bodies.
  [Apple Keychain services](https://developer.apple.com/documentation/security/keychain-services)
- Bind an app-managed server only to `127.0.0.1` or `::1`. Require the
  configured HTTPS authority in `Host` and reject any supplied `Origin`
  that differs from the endpoint's origin. The user owns the root and
  config directories (`0700`) and their private files (`0600`). Generate
  the owner bearer from at least 256 bits of OS CSPRNG output. Store it in
  an app- and endpoint-scoped, non-synchronizing Data Protection Keychain item
  with `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`. If the protected
  write returns `errSecMissingEntitlement (-34018)` on an unsigned or ad-hoc
  build, use a local, non-synchronizing generic password with the login
  Keychain's native app access controls. The credential does not sync to
  iCloud. It travels with the login Keychain file through Time Machine backups
  and Migration Assistant. Apps with access can read it while the login
  Keychain is unlocked, usually for the entire login session. Other apps can
  request access through a macOS prompt. On a signed build with no protected
  owner credential, read the login item only when the workspace has an
  existing owner mapping. Require its SHA-512 digest to match the stored
  owner mapping, save it to the protected store, and delete the login copy.
- Use TLS 1.3 and verify the endpoint name. For an app-managed endpoint,
  pin the self-signed leaf's SHA-512 SPKI digest in the app's rustls verifier
  and in each client's verifier. Check certificate validity dates and
  proof of key possession. Keep trust out of the login and system
  Keychains. On expiry or suspected compromise, generate a new key and
  leaf and distribute the new pin through trusted setup before reconnecting.
  On workspace removal or abandoned setup, stop the server and delete its
  pin and key. For operator-supplied endpoints use macOS trust roots.
  Prefer `X25519MLKEM768` via rustls with AWS-LC, matching the native
  server, with verified classical TLS 1.3 fallback for compatibility.
  Exercise the negotiated group using the app's transport. Reject certificate
  errors, redirects, and endpoint URLs with user info, a query, or a fragment.
  Send credentials only to the configured endpoint and bound request time and
  response size. Keep the Relay root and token mappings under the operator's
  control. Use a dedicated root for the agents
  and their pods because unscoped MCP operations retain pass-one permissions.
  [Relay host setup](#one-mac-then-two-machines)

### Build, distribution, and verification

As of December 7, 2026, the latest stable core release is Tauri `2.13.0`.
The Rust crate, CLI, and `@tauri-apps/api` are all at `2.13.0`. Use that
baseline and lock the dependencies. [Tauri core releases](https://v2.tauri.app/release/core/#2130)

Place the app in `apps/desktop` with a separate Cargo workspace in
`apps/desktop/src-tauri`. Reuse `relay-schema` via a path dependency for
messages. In production the app uses `relay-core` and
`relay-storage` through the server. Run the Relay Rust suite on macOS. Use a
separate macOS desktop job for locked Rust command and
transport tests, frontend component tests with a mocked IPC boundary, and a
universal build with `tauri build --target universal-apple-darwin`. Install
both the Apple Silicon and Intel Rust targets. Run a short manual end-to-end
smoke with the packaged WebView and a real server before release.
[Tauri CLI build targets](https://v2.tauri.app/reference/cli/#build), [Tauri testing](https://v2.tauri.app/develop/tests/)

Distribute a universal DMG directly to the team. Use Developer ID Application
signing with the hardened runtime, submit to Apple's notary service, staple
the ticket, and verify the app signature, Gatekeeper assessment, and staple
before publication. The unsigned preview publisher runs on Ubuntu and uploads
the macOS artifacts after both macOS jobs pass. For an unsealed preview, the
bundled Relay helper's ad-hoc signature checks integrity only and provides no
signing identity. Keep signing and notarization credentials in a protected
release workflow. PR builds use no release credentials.
[Tauri macOS signing](https://v2.tauri.app/distribute/sign/macos/), [Apple notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)

### Deferred

Defer push and notifications, automatic updates, multiple identities on the
same endpoint, desktop pod creation outside first-run setup, direct-root
mode, inbox and claim dashboards, and lease renewal,
completion, and result writes in the desktop. The desktop Settings button
opens the fixed private Releases page for manual DMG
installation; it does not access GitHub credentials. The explicit `relay update`
command updates a managed preview CLI using the verified preview installer.
Operators can publish new signed, notarized DMGs for v1.
When automatic updates are needed, Tauri's updater (`2.14.1` as of this
review) supports an HTTPS update feed and verifies artifacts with an embedded
public key. Back up its separate private signing key and define how to move
users to a new signed DMG if that key is lost. Apple signing and notarization
still apply.
[Updater releases](https://v2.tauri.app/release/updater/#2141), [Tauri updater](https://v2.tauri.app/plugin/updater/)
