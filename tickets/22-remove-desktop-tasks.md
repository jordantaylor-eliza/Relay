# Remove the desktop Tasks view

**Status:** in-progress

## What to build

Remove Tasks and desktop inbox polling while retaining the thread, Activity,
roster, messaging, and agent CLI/MCP claim workflows.

## Blocked by

17

## Spec

[Desktop client](../docs/SPEC.md#12-desktop-client-tauri)

## Acceptance

- [ ] Desktop omits Tasks and no longer reads the inbox; other views and messaging remain usable.
- [ ] CLI and MCP inbox and claims remain available to agents.
- [ ] Current desktop guidance and README match the behavior and ticket board.

## Verification

| Acceptance | Layer | Verification |
| --- | --- | --- |
| Remove Tasks and preserve desktop views | UI, integration | `npm --prefix apps/desktop test`: `opens activity, roster, and settings without discarding the selected draft` and `Send and reply`; `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib --test transport`: `thread_and_roster_follow_the_token_actors_selected_pod`; `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc`: `production_ipc_is_main_webview_only`. |
| Preserve CLI and MCP claims | Functional | `cargo test -p relay-cli --locked --test functional`: `cli_claim_renew_write_and_complete` and `mcp::stdio_initializes_lists_tools_sends_and_claims`; review diff for unchanged core and CLI. |
| Guidance and board match | — | Review desktop distribution smoke and README, and compare README ticket table to board. |
