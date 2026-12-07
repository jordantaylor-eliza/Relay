# Relay Rust CLI — rip-and-replace plan

Plan document only. No code, deploys, CI runs, PRs, or issues until Jordan approves.

This is a fresh Rust implementation that replaces the TypeScript tree. It is not a port, and it does not aim for byte-level or test-harness parity with the old code.

**Base:** `main` (`aa2aba9`) plus open PR #79 (`cursor/drop-aws-71a6`, `7008a66`), which removes AWS and keeps the current local bus. Stack this work on #79 after it merges.

## Pass-one scope

A single `relay` binary:

- **Message schema** in serde, using `MessageSchema` in `schema/src/message.ts` and `LeaseSchema`, `InboxEntrySchema`, and `ThreadMetaSchema` in `schema/src/records.ts` as a starting reference, not a frozen wire contract.
- **Local directory storage** with conditional writes: create is If-None-Match `*` only; update is If-Match; no unconditional put; a racing create has one winner.
- **CLI commands:** `send`, `inbox` (one-shot, not `--watch`), `handoff`, `thread`, `claim` / `claim renew` / `claim complete` / `claim write` (fencing epochs), and `reply`.
- **MCP server:** `relay mcp` in that same binary, with tools that mirror those commands. The MCP layer and the CLI share `relay-core` and `relay-storage`. MCP must not reimplement any logic.

**Out of scope:** sync and `inbox --watch`, the viewer, digests, the context pack, pods, lessons, focus, summary, pin, exclude, and `session end`. Those packages go away at cutover and return only if rewritten in Rust later. Streamable HTTP for remote MCP clients is the first work after pass one (see §3).

## 1. Crate layout

Cargo workspace at the repo root. One binary, five crates:

```
crates/
  relay-schema/    # Message, Lease, InboxEntry, ThreadMeta; validation; JSON (de)code
  relay-storage/   # Storage trait, local directory backend, keys, etag, precondition errors
  relay-core/      # send, fanout, thread, inbox, claim/lease
  relay-mcp/       # MCP tool wrappers only; calls relay-core; no business logic
  relay-cli/       # clap front end; bin name: relay (`relay send`, `relay mcp`, …)
```

## 2. Key crates

`serde` / `serde_json` for on-disk JSON; `clap` for flags in the spirit of today’s commands (`--from`, `--to`, `--thread`, `--root`, `--json`, `--ttl`, `--epoch` — exact compatibility not required); `thiserror` / `anyhow` for errors; `uuid` for message ids (no ULID unless we choose it); `time` for ISO-8601 timestamps; `sha2` for content-hash etags (the quoted-hex shape in `core/src/codec.ts` `etagOf` need not be copied); a mkdir lock plus tmp/rename, or equivalent, designed for POSIX and Windows from the start; `tokio` for the MCP server; `assert_cmd` / `insta` / `proptest` for CLI tests, snapshots, and properties.

**`rmcp`** is the official Rust MCP SDK (`modelcontextprotocol/rust-sdk`). Latest on crates.io is **3.12.1**, published 2 Dec 2026 (CT). It implements MCP `2026-07-28` and claims compatibility with `2025-11-25` and earlier. Use `server`, `macros`, and `transport-io` for stdio; add `transport-streamable-http-server` when HTTP lands. Official and current enough to adopt, but 3.x still ships often — pin a version and upgrade on purpose.

`--root` / `RELAY_ROOT` still points at the directory. No `--backend` switch in pass one (local only).

## 3. MCP design

The current TS server is `mcp/src/server.ts` (`createRelayServer` + `serveStdio`, `@modelcontextprotocol/sdk` 1.32.2). Tools: `send`, `inbox`, `thread`, `reply`, `handoff`, `claim` (actions `claim` / `renew` / `complete` / `write`), plus out-of-scope `lesson`, `focus`, `summary`, `pin`, `exclude`, `load_context_pack`, and `end_session`. In-scope tools already call `@relay/core` and return JSON text. Use those names and input shapes as a reference. No need to stay compatible.

Pass-one tools: `send`, `inbox`, `thread`, `reply`, `handoff`, and `claim` (with `renew` / `complete` / `write`). `relay mcp` defaults to **stdio**, which is what local agents such as Cursor and Claude Code spawn.

**HTTP is not in pass one. Add Streamable HTTP (`relay mcp --http`) immediately after, as the next stacked PRs after cutover.** Reason: stdio covers local agents out of the box. A Grok Bot *command* connector can also use stdio if `relay` and `RELAY_ROOT` run on the Bot’s cloud computer (Grok Bot supports stdio there). A Grok Bot *custom connector* reaches MCP over a URL, which needs Streamable HTTP, a bearer token, and a public HTTPS endpoint — a different threat model than a local folder. Do not let that delay the CLI, stdio, or cutover.

When HTTP lands: bind **localhost** by default; require a **bearer token**; do not listen on `0.0.0.0` without an explicit flag; a tunnel (or a later deploy) is required for remote access. A static token is enough; skip OAuth in that first HTTP pass.

**Agent identity.** The TS server trusts tool arguments (`from`, `claimer`, `agent`) with no pin. For stdio, keep those args, and allow `--agent` or `RELAY_AGENT` to pin the caller: if a pin is set, a conflicting `from`/`claimer` is rejected. Writes run as the pinned identity when one is set; reading another agent’s inbox is allowed. For HTTP (after pass one), map each token to one agent id and reject a conflicting `from` — a tunneled server must not let a caller impersonate anyone.

**Fencing epochs** flow through the `claim` tool the same way they do in the CLI: `claim` returns the lease including `epoch`; `renew`, `complete`, and `write` take `epoch` (required on `write`); a stale epoch or wrong holder is a tool error, not a silent overwrite.

## 4. Schema and on-disk format

No backwards-compatibility promise, and no live data to migrate. Use the Zod contract and today’s key layout (`threads/{thread}/log/{seq}.json`, `threads/{thread}/meta.json`, `agents/{agent}/inbox/{messageId}.json`, plus a stream bridge for handoff/status/steer/done) as a starting point.

- Do not preserve exact JSON bytes. The old codec is `JSON.stringify(value)` plus a trailing newline, and etags hash those bytes, which forced field order and empty `to: []` / `refs: []`. Hash canonical content, or accept that a rewrite may change the etag when only form changes — pick one rule and test it in Rust.
- Collapse `claimedBy` / `claimedAt` on `InboxEntry` into the `lease` object. The TS `isActive` fallback to a bare `claimedBy` is leftover overlap.
- Keep the message type union and useful refinements (handoff needs a stream and a recipient; `steer`/`status`/`done` need a stream). Defer record types used only by out-of-scope features (lesson index, focus acks, checkpoints, digests).
- Keep path safety (no `..`, no empty segments). Seq padding and a 1–1440 TTL range can stay as simple defaults.

## 5. Tests: a behaviour checklist, not a harness

Rust gets its own native suite. Do not add a Bun adapter that shells out to the binary, and do not add TS-writes / Rust-reads on-disk tests.

Lift a **behaviour checklist** from the current tests (`conformance/storage.test.ts`, the lease block in `conformance/protocol.test.ts`, in-scope cases in `conformance/cli.test.ts` and `conformance/mcp.test.ts`, and `conformance/soak.test.ts` / `soak-check.ts`) and re-encode it in Rust:

- Conditional writes: conflicting create rejected; original body kept; one winner in a racing create; path traversal rejected; unconditional put impossible; a matching If-None-Match read is not modified.
- Send / inbox / thread / reply / handoff: append an ordered log (first seq is 0; gaps and unretried duplicates fail); fan out to each recipient’s inbox; handoff requires `--to` and `--stream`.
- Claim / lease fencing: first claim is `epoch: 1`; a live foreign lease is rejected; same holder is idempotent; renew extends expiry and does not bump the epoch; complete releases the item; after expiry or release, a takeover bumps the epoch; a write with a stale epoch or the wrong holder is rejected.
- MCP: tool calls go through `relay-core` and hit the same storage and fencing paths (send lands in the thread and inbox; a stale-epoch `claim` write fails). Plus a smoke test that drives `relay mcp` over stdio (initialize, list the pass-one tools, send, claim).
- 20-agent soak, rewritten as a Rust integration test: 20 agents × 2 sends + 20 replies + 10 handoffs (70 messages), no lost writes, plus the claim-fence steps above. Skip the old soak’s context-pack and digest steps.

`schema/examples/*.json` and `invalid/handoff-no-target.json` can be copied into the Rust tests. After cutover they live only in the Rust tree.

## 6. When the TypeScript goes away

**Single cutover PR once the Rust CLI and stdio MCP cover pass one and the native checklist, including the soak and the MCP smoke test, is green.** Reason: deleting the only working `relay` in the first PR would leave the repo with a partial binary for the rest of the stack. During the work the TS tree is read-only reference, not a second supported implementation.

The cutover PR deletes `schema/`, `core/`, `cli/`, `mcp/`, `sync/`, `viewer/`, `conformance/`, and `release/`, plus Bun tooling: root `package.json` workspaces, `bun.lock`, `tsconfig.json`, and the Bun jobs in `.github/workflows/ci.yml` and `release.yml`. README and ROADMAP point at the Rust binary and `relay mcp`. Until that PR, do not add Rust jobs that drive the old Bun suite, and do not extend the TypeScript.

## 7. Stacked PRs (plain GitHub, no merge queue)

Stack onto #79 / `main` after #79 lands. Do not open these until Jordan approves.

| # | Goal | Done when |
| --- | --- | --- |
| 1 | Cargo workspace and a Rust CI job (check / test / clippy). TS stays read-only. | `cargo test` is green in CI. |
| 2 | `relay-schema` with pass-one types, refinements, and example tests. | Valid examples parse; a handoff without a stream or recipient is rejected; unknown fields are rejected. |
| 3 | `relay-storage`: local backend, keys, conditional writes, locking / atomic replace. | Conditional-write checklist covered in Rust, including a racing create and path safety. |
| 4 | `relay-core` append path: send, handoff, reply, thread, inbox fanout, meta, exclusive seq create. | A send writes the log, fans out inbox items, and updates thread meta. First seq is 0. |
| 5 | Claim / lease fencing (`claim`, renew, complete, fenced write). | Lease checklist covered in Rust, with injected clocks. |
| 6 | `relay-cli` single binary for pass-one commands. Out-of-scope verbs exit 1 clearly. | CLI tests cover send, inbox, thread, reply, handoff, and claim. |
| 7 | 20-agent soak as a Rust integration test, plus a checklist gap pass. | 70 messages, no lost writes, one claim winner at epoch 1, takeover at epoch 2, stale-epoch write rejected. |
| 8 | `relay-mcp` + `relay mcp` over stdio. Tools call `relay-core` only. | MCP checklist: tools share storage and fencing with the CLI; stdio smoke test lists tools, sends, and claims. |
| 9 | Cutover: delete the TypeScript packages, Bun tooling, and TS CI / release workflows. | Cargo-only build and test; README describes the Rust CLI and `relay mcp`; no `package.json` workspaces remain. |

After cutover, first follow-up: `relay mcp --http` (localhost, required bearer token, token→agent mapping, tunnel documented). Then a Grok Bot custom connector can reach the bus.

## 8. Risks and mitigations

| Risk | Mitigation |
| --- | --- |
| **Losing behaviour the TS tests covered, unnoticed** | Treat §5 as the checklist. PR 7 is a gap pass; PR 8 covers MCP. An in-scope rule present in the old tests but missing from the Rust suite blocks cutover. |
| **Conditional-write / atomicity and fencing** | Test exclusive create and replace on the CI OS; use a replace-safe rename on Windows. Copy the lease rules, not the TS source: bump on takeover only, never on renew; reject stale epoch and wrong holder; inject `now`. The same core path serves CLI and MCP. |
| **Format, clocks, and ids** | Keep the layout boring (JSON files, content-hash etags, one UTC timestamp format). Thread log by seq, inbox by time then seq. Ids are random UUIDs. Document simplifications in the schema PR. |
| **MCP SDK churn and protocol drift** | Pin `rmcp` (start at 3.12.1); upgrade in its own PR. The stdio smoke test should speak a client profile Cursor / Claude Code actually use. Re-check when HTTP lands for Grok Bot. |
| **HTTP exposure of local storage** | Not in pass one. When it lands: localhost only by default, required token, token mapped to one agent, no public bind without an explicit flag, tunnel required for remote access. |
| **CI time** | One soak in the Rust job (the old test allowed 180s). Keep the MCP stdio smoke short. |
| **Cutover drops the viewer and other TS features** | Intended for pass one. MCP stays, in Rust. Say so in the cutover PR and the README. TS stays read-only until PR 9. |

## Assumptions

- Tests and builds were not run for this plan. The “70 messages, no lost writes” soak shape comes from reading `conformance/soak.test.ts` (20×2 + 20 + 10) and `soak-check.ts`, plus PR #79’s description.
- `rmcp` 3.12.1 and its transport feature names were taken from crates.io and docs.rs on 5 Dec 2026 (CT), not from compiling the crate.
- The simplifications (lease-only claims, no exact JSON byte stability) are proposals, not prototypes.
- Windows locking and rename behaviour were not observed; CI today is `ubuntu-latest` only.
- Billing, landing, and AWS teardown are unrelated and stay untouched. Nothing in this plan deploys or destroys AWS.
