# Relay Rust CLI

Build a single `relay` binary in Rust for shared agent threads, inboxes, and claim leases. Base the implementation stack on this repository's `main`. PR 01 removes the TypeScript and Bun scaffold. The Rust implementation owns its wire format, disk format, and tests. The [owner's original plan](archive/rust-cli-port-plan.md) is preserved in the archive. Section 9 maps its references to the historical scaffold at `ab4918e`.

This is an implementation plan. Begin code changes, implementation PRs, and their CI runs after Jordan approves the plan.

## Pass-one scope

- Define and validate the `Message`, `Lease`, `InboxEntry`, and `ThreadMeta` records with serde.
- Store JSON files in a local directory. Every write is a conditional create or replace.
- Provide `send`, one-shot `inbox`, `handoff`, `thread`, `reply`, and `claim` with `renew`, `complete`, and `write` subcommands.
- Run an MCP server over stdio as `relay mcp`. Its tools and the CLI use the same core operations and local storage.

Backend selection, S3, sync, `inbox --watch`, the viewer, digests, context packs, pods, lessons, focus, summary, pin, exclude, and `session end` are outside pass one. Streamable HTTP is the first follow-up after pass one.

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
| Etags | Content hashes from `sha2`. [The SQLite backend](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/storage/local.ts) illustrates SHA-256 over the stored body. The Rust format can choose its own etag representation. |
| Conditional writes | A directory lock with temporary file and atomic rename, or an equivalent scheme, designed for POSIX and Windows |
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

A Grok Bot command connector can use stdio when the binary and `RELAY_ROOT` are available on the Bot's cloud computer. A Grok Bot custom connector uses a URL. For Relay that means Streamable HTTP, a bearer token, and a reachable HTTPS endpoint. Check the connector against the chosen protocol profile when HTTP lands. [Grok Bot MCP support](https://docs.grok.com/grok-bot/mcp)

## 4. Schema and on-disk format

The Rust schema owns the JSON contract. The scaffold's [Zod schemas](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/schema.ts) cover the basic message fields, identifier validation, and a claim record. Design the Rust message union and records from this spec where the scaffold has no equivalent.

- `Message` carries an ID, thread, sender, recipients, and message content. Preserve the planned message type union and refinements. A handoff requires a stream and at least one recipient. `steer`, `status`, and `done` require a stream. Reject unknown record fields.
- `InboxEntry` represents a recipient's message and has one lease object for claim state. The lease holds the holder, expiry, and fencing epoch. Omit separate `claimedBy` and `claimedAt` fields. `ThreadMeta` records thread metadata. Defer lesson indexes, focus acknowledgements, checkpoints, and digests.
- Use `threads/{thread}/log/{seq}.json`, `threads/{thread}/meta.json`, and `agents/{agent}/inbox/{messageId}.json`. Define the stream bridge for handoff, status, steer, and done. The scaffold's [sequence and ID keys](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/log.ts) and [inbox claim keys](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/inbox.ts) illustrate key construction. There is no reference for the Rust file layout or stream bridge in this repo. Design from this spec.
- Reject unsafe storage paths, including `..` and empty segments. Sequence padding and a TTL range of 1–1440 minutes are proposed defaults. The scaffold expresses the lease duration as `leaseMs`, up to one day.
- Use one UTC timestamp format, order the thread log by sequence, and order the inbox by time then sequence. Assign sequence zero to the first message of each thread.
- Choose and test one etag rule. Hash canonical JSON content to keep the etag stable across formatting-only rewrites, or hash stored bytes so a formatting-only rewrite can change it. The scaffold hashes stored bodies and writes messages with `JSON.stringify`. Rust has no byte-for-byte compatibility or data migration requirement.

## 5. Native Rust behaviour checklist

The `rust` CI job has three required test steps alongside Format, Check, and Clippy.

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
| 01 | TypeScript and Bun removal, Cargo workspace, and Rust CI | The scaffold is removed. The sole CI job passes formatting, workspace check, Clippy, and the five crate smoke tests. |
| 02 | `relay-schema` | Examples parse, invalid message shapes fail, and unknown fields are rejected. |
| 03 | `relay-storage` | Conditional storage checklist passes, including racing create, atomic replace, and path safety. |
| 04 | `relay-core` append and read operations | A send writes seq 0, fans out to each recipient, and updates thread meta. Reply and handoff use the same append path. |
| 05 | Claim and lease fencing | Native tests verify claim, renew, complete, takeover, and fenced writes with injected clocks. |
| 06 | `relay-cli` | The built binary exercises every pass-one command and gives a clear exit-1 error for out-of-scope verbs. |
| 07 | 20-agent soak and checklist review | The native soak verifies all 70 messages and claim fencing. The review checks the non-MCP checklist ahead of PR 08. |
| 08 | `relay-mcp` and stdio | CLI and MCP share storage and fencing. The stdio smoke test initializes, lists tools, sends, and claims. |
| 09 | Pass-one usage and verification | The README's examples work with the Rust binary, and the full pass-one suite passes in CI. |
| 10 | First follow-up, `relay mcp --http` | Loopback is the default, bearer tokens pin write identity, and the HTTPS tunnel setup is documented. |

## 8. Risks and mitigations

| Risk | Mitigation |
| --- | --- |
| Missing in-scope behaviour | Use §5 as the pass-one checklist. Review coverage against the historical tests in PR 07 and check MCP coverage in PR 08. Close in-scope gaps before final verification. |
| Conditional-write atomicity and fencing | Exercise racing creates and atomic replacement on the CI OS. Design for Windows replacement semantics and verify them explicitly. Inject time in lease tests. Increment the epoch on takeover and keep it stable on renew. |
| Format, clocks, and identifiers | Use JSON, content-hash etags, UTC timestamps, random UUIDs, and a documented ordering rule. Record format decisions in the schema and storage PRs. |
| SDK churn and protocol drift | Pin `rmcp`. Use a stdio client profile that Cursor or Claude Code can use and check the Grok Bot profile when HTTP lands. |
| HTTP access to local data | Keep HTTP outside pass one. Require a token with a single write identity, bind locally by default, and document the authenticated HTTPS tunnel. |
| CI time | Run one 20-agent soak and keep the MCP smoke test short. The scaffold has no soak timing baseline. |

## 9. Reference mapping

The source tree used by the original plan is unavailable here. This table maps its references to the historical scaffold in `jordantaylor-eliza/Relay` at `ab4918e`.

| Original reference or behaviour | Scaffold reference and limits |
| --- | --- |
| `schema/src/message.ts` / `MessageSchema` | [`core/src/schema.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/schema.ts) has `sendInput` and `messageSchema`. It has a single `to` and a pod state union. There is no message-kind union, `refs` array, or stream refinement. |
| `schema/src/records.ts` / `LeaseSchema`, `InboxEntrySchema`, `ThreadMetaSchema`, `isActive` | [`core/src/schema.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/schema.ts) has `claimSchema` with holder, token, expiry, and state. [`core/src/inbox.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/inbox.ts) reads messages and claim objects separately. There is no inbox-entry schema, thread-meta schema, `claimedBy` / `claimedAt`, or `isActive` fallback. |
| `core/src/codec.ts` / `etagOf`, trailing newline, and stable JSON shape | [`core/src/storage/local.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/storage/local.ts) hashes stored bodies with SHA-256 and wraps hex in quotes. [`core/src/log.ts`](https://github.com/jordantaylor-eliza/Relay/blob/ab4918e3e179e649bb69bd2ec723b6e013815295/core/src/log.ts) uses plain `JSON.stringify`. There is no shared codec or newline/field-order contract. |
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
- Decide the JSON hash rule, exact path encoding and sequence padding, and the Windows verification target. The current CI runs on Ubuntu. Windows lock and rename behaviour still needs verification.
- Specify root defaults and precedence, identity-pin precedence, how HTTP token mappings are configured, and whether HTTP permits cross-agent inbox reads. Stdio explicitly allows cross-agent inbox reads.
- Confirm the assumption that there is no live SQLite or S3 data to migrate. This plan includes no deployment, billing, landing-page work, or AWS teardown.
- The 70-message workload is specified by the owner's plan. Its source soak is unavailable here. The Rust suite and the pinned SDK still need to be built and exercised. Lease-only claims and the new JSON format are planned changes.
