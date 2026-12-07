# 10 Add Streamable HTTP to relay mcp

**What to build:** Add `relay mcp --http` as the first follow-up. Enable `rmcp`'s `transport-streamable-http-server` feature and reuse the stdio tools and core and storage paths. Document how to configure static token-to-agent mappings and connect through an HTTPS tunnel. Test the intended Grok Bot client profile. Deployment and OAuth are outside this ticket.

**Blocked by:** [09 (Document and verify pass-one usage)](09-pass-one-usage-and-verification.md)

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#streamable-http-after-pass-one)

- [ ] HTTP defaults to a loopback listener. Binding to a non-loopback interface, including `0.0.0.0`, requires an explicit option. Stdio remains the default transport.
- [ ] Missing or invalid bearer tokens fail. Each valid token maps to one agent for writes, and conflicting sender or claimer arguments fail before any write.
- [ ] An authenticated Streamable HTTP client initializes, lists the pass-one tools, sends, and claims through the same backend. The README documents the bearer token and HTTPS tunnel setup for a Grok Bot custom connector.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| HTTP defaults to a loopback listener. Binding to a non-loopback interface, including `0.0.0.0`, requires an explicit option. Stdio remains the default transport. | Functional | `cargo test -p relay-cli --locked --test functional` runs `http_defaults_to_loopback`, `http_requires_explicit_non_loopback_bind`, and `stdio_initializes_lists_tools_sends_and_claims`. |
| Missing or invalid bearer tokens fail. Each valid token maps to one agent for writes, and conflicting sender or claimer arguments fail before any write. | Functional | `cargo test -p relay-cli --locked --test functional` runs `http_rejects_missing_or_invalid_token` and `http_token_pins_write_identity_and_rejects_impersonation`. |
| An authenticated Streamable HTTP client initializes, lists the pass-one tools, sends, and claims through the same backend. The README documents the bearer token and HTTPS tunnel setup for a Grok Bot custom connector. | Functional | `cargo test -p relay-cli --locked --test functional` runs `http_initializes_lists_tools_sends_and_claims`. In the implementation PR, check the documented URL and Bearer header against [Grok Bot MCP support](https://docs.grok.com/grok-bot/mcp) and record the client profile exercised by the smoke test. |
