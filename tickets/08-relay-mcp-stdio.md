# 08 Expose the pass-one MCP tools over stdio

**What to build:** Implement `relay-mcp` with `rmcp = "=3.12.1"` and the `server`, `macros`, and `transport-io` features. Run it in the built binary as `relay mcp`. Reuse the core and storage paths for all tools. Exercise a protocol profile used by Cursor or Claude Code.

**Blocked by:** [07 (Run the 20-agent soak and review checklist coverage)](07-twenty-agent-soak.md)

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#3-mcp-design)

- [ ] The built server initializes over stdio, lists exactly send, inbox, thread, reply, handoff, and claim, sends, and claims. The claim result includes its epoch.
- [ ] A tool send appears in the CLI's thread and inbox. Claim actions share fencing with the CLI. Stale-epoch and wrong-holder writes return tool errors and preserve data.
- [ ] `--agent` and `RELAY_AGENT` pin writes to a configured identity. Conflicting sender or claimer arguments fail, and reading another agent's inbox still works.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The built server initializes over stdio, lists exactly send, inbox, thread, reply, handoff, and claim, sends, and claims. The claim result includes its epoch. | Functional | `cargo test -p relay-cli --locked --test functional` runs `stdio_initializes_lists_tools_sends_and_claims` against the built `relay mcp` process. |
| A tool send appears in the CLI's thread and inbox. Claim actions share fencing with the CLI. Stale-epoch and wrong-holder writes return tool errors and preserve data. | Functional | `cargo test -p relay-cli --locked --test functional` runs `mcp_and_cli_share_message_and_lease_state` and `mcp_fenced_write_returns_tool_error`. |
| `--agent` and `RELAY_AGENT` pin writes to a configured identity. Conflicting sender or claimer arguments fail, and reading another agent's inbox still works. | Functional | `cargo test -p relay-cli --locked --test functional` runs `stdio_pin_rejects_conflicting_write_identity` and `stdio_pin_allows_cross_agent_inbox_read`. |
