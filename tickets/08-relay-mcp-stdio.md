# 08 Expose the pass-one MCP tools over stdio

**What to build:** Implement `relay-mcp` with `rmcp = "=3.12.1"` and the `server`, `macros`, and `transport-io` features. Run it in the built binary as `relay mcp`. Reuse the core and storage paths for all tools. Exercise a protocol profile used by Cursor or Claude Code.

**Blocked by:** [07 (Run the 20-agent soak and review checklist coverage)](07-twenty-agent-soak.md)

**Status:** done

**Spec:** [Relay Rust CLI](../docs/SPEC.md#3-mcp-design)

- [x] The built server initializes over stdio, lists the six pass-one tools (send, inbox, thread, reply, handoff, and claim), sends, and claims. The claim result includes its epoch.
- [x] A tool send appears in the CLI's thread and inbox. Claim actions share fencing with the CLI. Stale-epoch and wrong-holder writes return tool errors and preserve data.
- [x] In-process MCP tools share storage and reject a stale-epoch write after a core lease takeover.
- [x] `--agent` and `RELAY_AGENT` pin writes to a configured identity. Conflicting sender or claimer arguments fail, and reading another agent's inbox still works.
- [x] Invalid tool arguments leave records intact.

[PR #13](https://github.com/jordantaylor-eliza/Relay/pull/13) verified the original six-tool list and connected Claude Code 2.1.339. Later tickets extended the tool list.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The built server initializes over stdio, lists the six pass-one tools, sends, and claims. The claim result includes its epoch. | Functional | `cargo test -p relay-cli --locked --test functional` runs `mcp::stdio_initializes_lists_tools_sends_and_claims` against the built `relay mcp` process. |
| A tool send appears in the CLI's thread and inbox. Claim actions share fencing with the CLI. Stale-epoch and wrong-holder writes return tool errors and preserve data. | Functional | `cargo test -p relay-cli --locked --test functional` runs `mcp::mcp_and_cli_share_message_and_lease_state` and `mcp::mcp_fenced_write_returns_tool_error`. |
| In-process MCP tools share core message storage and reject a stale-epoch write after a core lease takeover. | Integration | `cargo test --workspace --locked --test integration` runs `mcp_messages_round_trip_through_shared_storage` and `mcp_claim_write_rejects_stale_epoch_from_core_takeover` in `relay-mcp`. |
| `--agent` and `RELAY_AGENT` pin writes to a configured identity. Conflicting sender or claimer arguments fail, and reading another agent's inbox still works. | Functional | `cargo test -p relay-cli --locked --test functional` runs `mcp::stdio_pin_rejects_conflicting_write_identity` and `mcp::stdio_pin_allows_cross_agent_inbox_read`. |
| Invalid identifiers, UUIDs, unexpected arguments, empty handoff recipients, invalid TTLs, and missing or zero fencing epochs yield tool errors and leave records intact. | Integration | `cargo test --workspace --locked --test integration` runs `mcp_validates_arguments_before_writes` in `relay-mcp`. |

## Defaults for owner approval

Tool inputs use CLI field names. A question mark marks an optional field.

| Tool | Arguments |
| --- | --- |
| `send` | `thread`, `body`, `from?`, `to?`, `id?` |
| `inbox` | `recipient?` |
| `thread` | `thread`, `after?` |
| `reply` | `parent` (message UUID), `body`, `from?`, `to?`, `id?` |
| `handoff` | `thread`, `stream`, `to` (nonempty array), `body`, `from?`, `id?` |
| `claim` | `action`, `recipient`, `id` (message UUID), `claimer?`. `claim` and `renew` accept `ttl?` in minutes. `renew`, `complete`, and `write` require a positive `epoch`. `write` also requires `body`. |

- `from` and `claimer` default to the pin when configured and are required otherwise. An omitted inbox `recipient` also defaults to the pin. `to` is an array of agent identifiers. A caller can reuse `id` when retrying a message.
- Tool descriptions explain the operation and its main constraint. Input schemas include the identifier format and the fields required for each claim action.
- Success returns one MCP text block containing the same JSON object or array as the corresponding CLI result. Argument, identity, fencing, and storage failures return `isError: true` with a human-readable message. Argument decoding errors omit the rejected input. Protocol and routing errors use the SDK's JSON-RPC handling.
- The server advertises `relay` and the crate version. The SDK negotiates supported `initialize` revisions with `2025-11-25` as the fallback. The SDK also handles discovery for newer protocol clients.
- Stdout carries MCP frames. Startup and service failures go to stderr with generic messages. Operational logging is disabled.
