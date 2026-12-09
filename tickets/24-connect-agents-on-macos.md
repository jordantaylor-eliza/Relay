# Connect local and cloud agents to Relay on a Mac

**Status:** done

[PR #35](https://github.com/jordantaylor-eliza/Relay/pull/35) recorded the two-agent
stdio smoke, client and cloud configuration reviews, and passing local macOS IPC
and build checks.

## What to build

Document local CLI and MCP stdio clients sharing a Relay root on one Mac.
Document a Cloudflare HTTPS endpoint for cloud clients with separate bearer
identities. Use the existing macOS installation, run the Rust suite on macOS,
and remove cloud command distribution and Linux artifact jobs.

## Blocked by

08, 10, 11 (done)

## Spec

[Stdio and Streamable HTTP](../docs/SPEC.md#3-mcp-design)

## Acceptance

- [x] Local agents can use the same root with distinct pinned identities.
- [x] The Mac setup documents the current Claude Code, Codex, Orca and T3 Code configuration formats.
- [x] The cloud setup documents loopback HTTP, the Host header, a separate token per agent and the Grok Bot HTTPS form.
- [x] Rust and desktop checks run on macOS only. The Linux artifact jobs are removed and the Ubuntu job publishes previews.
- [x] The desktop build and IPC allowlist match the removal of the Tasks view.

## Verification

| Acceptance | Layer | Verification |
| --- | --- | --- |
| Shared root with distinct local identities | Functional | `cargo test -p relay-cli --locked --test functional`, `pods::pod_three_local_agents_share_one_root`, `mcp::stdio_pod_list_requires_pin_and_empty_arguments`, and `mcp::stdio_pin_rejects_conflicting_write_identity`. Manual **Two stdio agents, one Mac root** initializes both clients, lists tools, and checks distinct actors see the same pod. |
| Current local client formats | — | Manual **Client configuration check** uses installed Claude Code and Codex to read back the documented registrations. Check Orca's MCP settings and T3 Code's Tools form against their published docs and field definitions. |
| Loopback HTTP and cloud form | — | Manual **Cloud configuration review** checks the documented bind and token file against Relay, origin Host rewriting against Cloudflare, and the Remote HTTPS fields against Grok Bot's documentation. |
| macOS verification and preview publishing | — | `actionlint .github/workflows/ci.yml`; inspect the workflow for the macOS `rust` and `desktop` jobs and the main-only Ubuntu `publish-preview` job. Check the README summary and ticket board against the workflow. |
| Desktop IPC after Tasks removal | Functional | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc`, `production_ipc_is_main_webview_only` checks that `read_inbox` is unavailable to the desktop. |
