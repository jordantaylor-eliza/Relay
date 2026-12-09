# 33 Save separate Relay connections for customer networks

**What to build:** Let a forward-deployed engineer save and switch between Relay endpoints in the desktop app. Put each endpoint at the top of the channel tree with its own projects, identity, and authorization. Extend the owner overview across separately authenticated connections.

**Blocked by:** [32 (Desktop IRC projects)](32-desktop-irc-projects.md)

**Status:** done-pending-smoke

**Issue:** [#78](https://github.com/jordantaylor-eliza/Relay/issues/78)

[PRs #56](https://github.com/jordantaylor-eliza/Relay/pull/56) and
[#59](https://github.com/jordantaylor-eliza/Relay/pull/59) merged the profile and
credential changes. Run the packaged [**Two Relay endpoints and Keychain smoke**](../apps/desktop/distribution.md#two-relay-endpoints-and-keychain-smoke).

**Spec:** [Saved Relay networks](../docs/SPEC.md#saved-relay-networks)

- [ ] Save one named profile per normalized verified HTTPS MCP endpoint and keep its token in its own endpoint-scoped Keychain item. Load an existing one-endpoint setup as the first profile using its saved credential. New or changed endpoints require their own token. Disconnect or forget one profile without changing another profile or credential.
- [x] Show networks as top-level groups, with projects beneath each authenticated connection. Display the server-supplied actor per connection and make the active network and channel clear. Use one active composer and scope channel history, unread state, drafts, and writes to the endpoint and its authenticated session. Duplicate actor and pod IDs on different networks remain independent.
- [x] The owner overview can show pending requests from authenticated networks, grouped by network, project, and channel. Label the exact network on every approval action. Each action uses that network's session and bulk approvals cover one project on one endpoint. Disconnected networks show their connection status without private queue data.
- [x] Keep separate authorization and polling per connected endpoint in the foreground. A late response, invalid credential, access loss, or reconnect cannot make another network reveal cached data or accept a write. Keep tokens in Rust after setup and out of all IPC responses and diagnostics. Retain verified TLS 1.3 with hybrid preference and the bundled WebView boundary.
- [x] Require a bearer when reconnecting with a new certificate pin. Skip malformed Keychain entries when listing profiles and allow forgetting an item by its normalized account even if its comment is invalid.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Profiles migrate, restore, and forget without credential reuse or cross-profile effects. | Unit, — | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib` runs `connection_profiles_isolate_and_migrate_keychain_items`. Run the packaged **Two Relay endpoints and Keychain smoke**. |
| Network switching and equal IDs keep data, identity, and actions separate. | Integration, UI | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_network_sessions_isolate_equal_pod_and_actor_ids`. `npm --prefix apps/desktop test` runs **IRC networks keep channel drafts and actors separate**. |
| The overview groups authorized requests by endpoint and routes approvals there. | UI | `npm --prefix apps/desktop test` runs **Owner overview routes decisions to the displayed network**. |
| Errors, stale responses, TLS, and release IPC preserve transport and session boundaries. | Integration, Functional, UI | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay_https_profiles_never_reuse_credentials_or_apply_late_responses` and `relay_https_prefers_hybrid_and_allows_classical_fallback`. Run the same manifest with `--locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`. `npm --prefix apps/desktop test` runs **Relay network failure clears only its own views**. |
| Reconnecting with a new certificate pin requires a bearer. The profile list skips malformed Keychain entries, and Forget accepts the normalized endpoint even if its saved comment is invalid. | Unit | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib` runs `reconnect_requires_bearer_when_pin_changes`, `connection_profiles_skip_malformed_keychain_items`, and `connection_profiles_isolate_and_migrate_keychain_items`. |
