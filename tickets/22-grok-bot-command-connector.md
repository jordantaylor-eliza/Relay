# Run Relay on Grok Bot's cloud computer

**Status:** in-progress

## What to build

Document installing Relay from private CI artifacts on Grok Bot's Linux
computer and configuring the Command connector with a pinned agent and
separate root.

## Blocked by

08 (done)

## Spec

[Streamable HTTP and Grok Bot connectors](../docs/SPEC.md#streamable-http-after-pass-one)

## Acceptance

- [x] CI produces runnable static Linux CLI artifacts for x86_64 and aarch64.
- [ ] The documented command starts stdio and pins identity through the trusted launcher.
- [x] The README documents private transfer, architecture detection and separate cloud storage, and matches the board.

## Verification

| Acceptance | Layer | Verification |
| --- | --- | --- |
| Build runnable static Linux CLI artifacts for both architectures | — | CI `linux-cli` on `ubuntu-latest` and `ubuntu-24.04-arm`, **Build and smoke-test static Relay CLI** checks ELF linkage and runs `relay --version`. **Upload Linux CLI** must publish both matching artifacts. |
| Launch stdio with the documented pin | Functional | `cargo test -p relay-cli --locked --test functional`, `mcp::stdio_initializes_lists_tools_sends_and_claims`, `mcp::stdio_pin_rejects_conflicting_write_identity`, and `mcp::stdio_pod_list_requires_pin_and_empty_arguments`. Run the README’s stdio `initialize` probe with a fresh root. Check that the absolute binary path, `mcp` argument, and separate environment entries return `grok` from `pod_list`. |
| Document transfer, architecture and separate storage | — | Review the README against Grok Bot's deployment, MCP and computer docs. Compare ticket 22's title, path and status in the README and the board. The hosted architecture and live form require access to the owner's Bot. |
