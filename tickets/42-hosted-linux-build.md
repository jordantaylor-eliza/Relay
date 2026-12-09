# 42 Build the Relay service on Linux

**What to build:** Build and run the existing Rust MCP binary on Linux for the Fargate pilot.

**Blocked by:** None

**Status:** ready-for-agent

**Issue:** [#67](https://github.com/jordantaylor-eliza/Relay/issues/67)

**Size:** S

**Spec:** [Hosted architecture](../docs/adr/0001-hosted-mcp-first.md), [MCP design](../docs/SPEC.md#3-mcp-design)

- [ ] Add a credential-free Ubuntu CI job that builds the pinned, locked `linux/amd64` release binary and runs the existing Streamable HTTP functional group on Linux.
- [ ] Build an unsigned `linux/amd64` OCI image with the release binary, CA roots and a non-root user. Run with a read-only root filesystem and drop all Linux capabilities. Start it in CI against a temporary fixture and list its tools over Streamable HTTP.
- [ ] Keep the current macOS Rust and desktop checks and unsigned macOS preview path working.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Locked release build and Streamable HTTP pass on Linux. | Functional | **Hosted Linux** runs `cargo build --release --locked -p relay-cli` and `cargo test -p relay-cli --locked --test functional http::`. Confirm the filter runs the HTTP suite. |
| The unsigned image serves MCP with a non-root UID, read-only root and no Linux capabilities. | — | **Hosted Linux container smoke** checks the configured and effective UID, confirms root writes fail and the capability masks are empty, and lists MCP tools with the fixture credential. |
| The macOS workflows remain usable. | — | The existing **rust** and **desktop** jobs pass on macOS. Review the unsigned preview publish gate. |
