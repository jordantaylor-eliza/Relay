# 19 Restyle the desktop workspace and add appearance settings

**What to build:** Give Relay a monochrome workspace with grouped pod navigation, a thread and composer, and a local appearance setting.

**Blocked by:** [17 (Desktop messaging and owner actions)](17-desktop-messaging-and-owner-actions.md)

**Status:** in-progress

**Spec:** [Desktop screens](../docs/SPEC.md#users-and-v1-screens), [UI and refresh](../docs/SPEC.md#ui-and-refresh)

- [ ] System, Dark, and Light modes use high-contrast monochrome palettes. The app follows macOS by default, persists manual choices locally, and loads its bundled monospace font.
- [ ] A collapsible sidebar shows the endpoint, selectable parent pods and subpods, and the authenticated actor and selected role. Activity, Tasks, Roster, and Settings remain reachable.
- [ ] The selected thread shows message authors, times, date dividers, and a composer. Live, stale, and offline states follow polling. Existing send, reply, steer, membership, and credential workflows remain available.
- [x] Dark and light screenshots show the running frontend with synthetic pod data and are included in the PR and desktop docs.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Appearance follows system changes and preserves the local preference. Both palettes and the bundled font load. | UI, Functional | `npm --prefix apps/desktop test` runs **Desktop appearance › follows system changes, applies overrides, and restores the saved mode on reload**. The macOS desktop job runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`, including the same-origin font rule. The **Vite appearance capture** also checks bundled fonts and both palettes with axe. |
| Sidebar groups authorized channels and reaches the scoped views, identity, and settings. | UI | `npm --prefix apps/desktop test` runs **Desktop workspace navigation › groups authorized lanes, keeps parent threads selectable, and displays the selected role** and **opens activity, tasks, roster, and settings without discarding the selected draft**. |
| Thread and composer present polling health and preserve member, owner, and credential workflows. | UI, Integration, Functional | `npm --prefix apps/desktop test` runs **Desktop workspace navigation › reports live polling, stale cached views, and an offline pod until refresh succeeds** and **uses Enter to submit and leaves Shift+Enter and IME composition to the textarea**. It also runs **Pod thread and roster**, **Inbox lease changes**, **Refresh and access changes**, **Send and reply**, **Steer and worker management**, **Draft recovery and scope changes**, and **Connection and pod list**. Desktop HTTPS and bundled IPC remain covered by the macOS **Rust command, transport, and release IPC tests** step. |
| Desktop docs and PR show both main-screen appearances. | — | Manual **Vite appearance capture** opens the production bundle with mocked Tauri IPC, selects the same synthetic channel in Dark and Light, and inspects both PNGs. [Dark](../apps/desktop/docs/thread-dark.png) · [Light](../apps/desktop/docs/thread-light.png) |
