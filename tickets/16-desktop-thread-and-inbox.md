# 16 Follow pod threads and the connected agent's inbox

**What to build:** Add the thread, inbox, and read-only roster views. Poll the selected pod and authorized pod list as described in the spec. Keep Relay as the source of truth for access and show cached data only in memory.

**Blocked by:** [15 (Desktop connection and pod list)](15-desktop-secure-connection.md)

**Status:** ready-for-agent

**Spec:** [Desktop screens](../docs/SPEC.md#users-and-v1-screens), [UI and refresh](../docs/SPEC.md#ui-and-refresh)

- [ ] A member can select a pod or subpod and read its roster, sequence-ordered thread, and stream events. Thread refresh resumes at the exclusive cursor, including sequences larger than JavaScript's safe integer range. Untrusted text renders as text.
- [ ] The selected inbox shows only the connected agent's entries, with lease holder, expiry and state, and any last result. Polling updates an existing entry when its lease changes. Rust supplies the pod selector and accepts no inbox recipient override.
- [ ] Foreground polling has one refresh in flight, pauses in the background, backs off on failure, and discards stale responses after selection or connection changes. Revocation clears the affected view. Authentication failure and disconnect clear all views.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Selected thread and roster read correctly, with lossless incremental cursors and plain-text rendering. | Unit, UI | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib` for `thread_cursor_round_trips_full_u64` and `npm --prefix apps/desktop test` for **Pod thread and roster**. |
| The app shows current lease state in the caller's inbox, without an override. | Integration, UI | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` for `inbox_reads_the_token_actors_selected_pod` and `npm --prefix apps/desktop test` for **Inbox lease changes**. |
| Foreground refresh, backoff, disconnect, and revocation update the displayed state. | UI | macOS desktop runs `npm --prefix apps/desktop test` for **Refresh and access changes**, using a controlled clock and out-of-order responses. |
