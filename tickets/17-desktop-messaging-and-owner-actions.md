# 17 Send messages and manage workers from the macOS app

**What to build:** Add send, reply, steer, grant, and revoke using the existing pod-scoped MCP tools. Use the authenticated role to show available actions. Relay authorizes each request, including requests from a stale view.

**Blocked by:** [16 (Desktop thread and inbox)](16-desktop-thread-and-inbox.md)

**Status:** in-progress

**Spec:** [Desktop screens](../docs/SPEC.md#users-and-v1-screens), [UI and refresh](../docs/SPEC.md#ui-and-refresh)

- [ ] Members can send to current members and reply to a message in the selected pod. Reply keeps the parent UUID. On an uncertain write outcome, retry uses the same message UUID and unchanged input. Acknowledged writes refresh the view.
- [ ] Owners can steer a named stream, grant a worker by agent ID, and revoke a worker after confirmation. Workers see member actions. A stale or forged owner action is still denied by Relay. Steer recipients come from Relay's roster.
- [ ] Errors appear without message bodies or credentials. A transient write failure retains the draft in the selected view. A scope or credential change discards the pending request so it cannot be replayed in a different pod or as another actor.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Send and reply commit in the correct pod. An uncertain retry preserves UUID, request, and a single committed message. | Integration, UI | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` for `message_retry_reuses_uuid_and_preserves_reply_parent` and `npm --prefix apps/desktop test` for **Send and reply**. |
| Owner actions work. Workers and stale requests cannot gain owner privileges. Only the bundled main WebView can invoke writes. | Integration, UI, Functional | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` for `relay_enforces_owner_actions_after_roster_change` and `npm --prefix apps/desktop test` for **Steer and worker management**. Release IPC runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`. |
| Recovery preserves the appropriate draft, safely reports errors, and invalidates pending writes on scope changes. | Unit, UI | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib` for `message_errors_omit_sensitive_content` and `stale_write_cannot_use_replacement_credentials`, and `npm --prefix apps/desktop test` for **Draft recovery and scope changes**. |
