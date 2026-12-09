# 27 Give the desktop app an IRC-style workspace

**What to build:** Present the macOS app as Relay with the tagline "AI IRC". Put channels on the left, scrollback and a single-line composer in the center, and the nick list on the right. Keep the existing app identity, Settings, Activity, and typed MCP transport.

**Blocked by:** [26 (Pod join CLI and MCP)](26-pod-join-cli-mcp.md), [19 (Desktop design and themes)](19-desktop-design-themes.md)

**Status:** done

**Spec:** [IRC workspace](../docs/SPEC.md#irc-workspace)

- [x] Show Relay and "AI IRC" in the desktop shell. Retain bundled IBM Plex Mono, high-contrast monochrome dark and light palettes, the System appearance choice, and the Settings update action. Keep app and CLI executable names, repository, and crates as they are. Provide labeled keyboard controls and a roster that can collapse at narrow widths.
- [x] Display accessible scopes as `#relay` and `#relay/frontend`. Group children under the parent label while keeping a child selectable when the parent is unavailable. Mark channels unread when their committed message head advances beyond the last seen sequence. Compare full-width cursors with no rounding. Read only authorized head metadata for inactive channels. Keep unread state in memory per connection, start inactive channels at a discovery baseline, and clear a marker when the new messages are visible at the end of the channel buffer.
- [x] Show sequence-ordered scrollback with local 24-hour timestamps, nicks, and plain-text bodies. Keep the viewport stable while reading older messages. Show one notice for a committed handoff and join or part notices for membership changes observed between authorized roster refreshes. Use the first roster snapshot as a baseline and do not infer departures on errors. The initial scope covers observed joins and parts. Ticket 29 adds a notice for an acknowledged desktop claim.
- [x] Show `~` for the parent owner, `@` for an active delegated subpod owner, and `+` for a worker. Include text labels for assistive technology. Keep current send, reply, steer, grant, and revoke workflows, and allow current delegated owners as message recipients. Keep the desktop inbox and Tasks view removed.
- [x] Foreground refresh retains one poll in flight and the existing backoff. A scope or session change drops old responses, and revocation clears any affected roster, scrollback, unread state, and pending writes. A stale connection cannot send.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Branding, theme, keyboard layout, and update control work in the existing shell. | UI, — | `npm --prefix apps/desktop test` runs **Relay AI IRC shell and appearance**. Run the **IRC layout and keyboard smoke** in the packaged WebView. [Dark](../apps/desktop/docs/irc-dark.png) · [Light](../apps/desktop/docs/irc-light.png) |
| Channel discovery, full-width heads, and unread state stay scoped and reflect visible scrollback. | Integration, Functional, UI | `cargo test --workspace --locked --test integration` runs `pod_discovery_exposes_only_authorized_committed_heads`. `cargo test -p relay-cli --locked --test functional` runs `mcp_project_inbox_snapshots_reauthorize_and_redact` for scoped and unscoped MCP head discovery. `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `discovery_head_crosses_ipc_as_a_lossless_decimal`. `npm --prefix apps/desktop test` runs **Channel groups and unread cursors**. |
| Scrollback, nick and timestamp rows, and join, part, and handoff notices follow authorized data. | UI | `npm --prefix apps/desktop test` runs **IRC scrollback and membership notices** with duplicate polls, an old viewport, and a failed roster refresh. |
| Effective role markers and existing pod actions remain available. Tasks and inbox reads stay absent. | UI, Integration, Functional | `npm --prefix apps/desktop test` runs **IRC nick modes and pod actions**. `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `thread_and_roster_follow_the_token_actors_selected_pod` with a delegate approved through the CLI. `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc` runs `production_ipc_is_main_webview_only`. |
| Polling, access loss, and stale responses preserve the session boundary. | UI | `npm --prefix apps/desktop test` runs **IRC session and access changes**. |
