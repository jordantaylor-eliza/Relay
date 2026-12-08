# 28 Review pod join requests in the desktop workspace

**What to build:** Add private join request notices to channel scrollback and a Requests view to the IRC workspace. Connect the request, withdrawal, approval, and denial controls to typed Rust IPC over the existing verified MCP session.

**Blocked by:** [26 (Pod join CLI and MCP)](26-pod-join-cli-mcp.md), [27 (IRC workspace)](27-desktop-irc-layout.md)

**Status:** ready-for-agent

**Spec:** [Desktop join requests](../docs/SPEC.md#desktop-join-requests)

- [ ] A connected agent can request access by entering a full channel ID in Requests. Its own list shows pending and terminal requests. The requester can withdraw a pending request even if its channel is inaccessible. Successful approval makes the channel available after authorized membership refresh.
- [ ] A pending request appears once as a notice in the target channel for its current owners. Requests groups the records by full channel ID so parent owners can review the parent and each child. Delegated owners see records for their own child. Other members and outsiders do not see request notices or records for another requester. A former owner loses access to the scoped queue on refresh.
- [ ] Only owners in scope see approval and denial controls for pending requests. Present Worker as the default and offer Subpod owner only to the parent owner in a child. Deny can take a reason. Show who approved and the granted role to authorized viewers of the resolved request. Render the reason as plain text in Requests and omit it from channel notices.
- [ ] Use the authenticated session and narrow IPC for reads and writes. Show conflicts or lost authorization and refresh the request. Acknowledged decisions refresh roster and request state. An uncertain retry reuses the same request ID and inputs. Ignore delayed responses and discard pending actions after a session or scope change. Clear owner-only data on role loss, and keep credentials and bodies out of diagnostics.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Requesters can submit, see their own status, withdraw, and enter an approved channel. | UI | `npm --prefix apps/desktop test` runs **My requests and channel access**. |
| Request notices and request lists reach only the authorized owner and requester views. | Integration, UI | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_projects_join_requests_by_scope`. `npm --prefix apps/desktop test` runs **Private notices and owner queues**. |
| Scoped owners make the permitted decisions and see attribution. | UI, — | `npm --prefix apps/desktop test` runs **Join approvals show scoped controls and decision actor**. Run the packaged **Parent and delegated owner approval smoke** against real Relay HTTPS. |
| The release boundary, stale responses, retries, and safe errors are covered. | Integration, Functional, UI | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_rechecks_owner_for_join_decisions`. Run the same manifest with `--locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`. `npm --prefix apps/desktop test` runs **Join decisions handle retries and access changes**. |
