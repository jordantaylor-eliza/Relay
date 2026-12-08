# 16 Follow pod threads and the connected agent's inbox

**What to build:** Add the thread, inbox, and read-only roster views. Poll the selected pod and authorized pod list as described in the spec. Keep Relay as the source of truth for access and show cached data only in memory.

**Blocked by:** [15 (Desktop connection and pod list)](15-desktop-secure-connection.md)

**Status:** done

**Spec:** [Desktop screens](../docs/SPEC.md#users-and-v1-screens), [UI and refresh](../docs/SPEC.md#ui-and-refresh)

- [x] A member can select a pod or subpod and read its roster, sequence-ordered thread, and stream events. Thread refresh resumes at the exclusive cursor, including sequences larger than JavaScript's safe integer range. Untrusted text renders as text.
- [x] The selected inbox shows only the connected agent's entries, with lease holder, expiry and state, and any last result. Polling updates an existing entry when its lease changes. Rust supplies the pod selector and accepts no inbox recipient override.
- [x] Foreground polling has one refresh in flight, pauses in the background, backs off on failure, and discards stale responses after selection or connection changes. Revocation clears the affected view. Authentication failure and disconnect clear all views.

## Verification

These are historical checks from the completed ticket. [Ticket 22](22-remove-desktop-tasks.md) removes the desktop inbox view and supersedes the inbox-related test names below.

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Selected thread and roster read correctly, with lossless incremental cursors and plain-text rendering. | Unit, Integration, UI | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib --test transport` for `thread_cursor_round_trips_full_u64` and the roster and cursor checks in `inbox_reads_the_token_actors_selected_pod`. `npm --prefix apps/desktop test` runs **Pod thread and roster**. |
| The app shows current lease state in the caller's inbox, without an override. | Unit, Integration, UI | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib --test transport` for `lease_expires_at_its_deadline` and `inbox_reads_the_token_actors_selected_pod` against the real Relay HTTPS server. `npm --prefix apps/desktop test` runs **Inbox lease changes**. |
| Foreground refresh, backoff, disconnect, and revocation update the displayed state. | Integration, Functional, UI | `inbox_reads_the_token_actors_selected_pod` exercises live revocation. `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc` runs `production_ipc_is_main_webview_only` for the read commands. `npm --prefix apps/desktop test` runs **Refresh and access changes**, using a controlled clock and delayed responses. |
