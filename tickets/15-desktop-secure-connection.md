# 15 Connect the macOS app and list pods

**What to build:** Set up `apps/desktop` with Tauri, React, TypeScript, and Vite. Build the Rust Streamable HTTP client and one connection screen plus the authorized pod list. Add a macOS desktop CI job for Rust command tests and frontend tests using Vitest with mocked IPC.

**Blocked by:** [14 (Authenticated pod discovery)](14-authenticated-pod-discovery.md)

**Status:** in-progress

**Spec:** [Desktop client (Tauri)](../docs/SPEC.md#12-desktop-client-tauri)

- [ ] A same-Mac or remote Relay endpoint connects through verified TLS 1.3. The app negotiates `X25519MLKEM768` with a capable test server and supports verified classical fallback. It rejects invalid certificates, hostname mismatches, plaintext, redirects, and endpoints containing credentials, query strings, or fragments. Requests and responses have bounded time and size.
- [ ] A token entered during setup can be reused from Keychain on reconnect to the same endpoint. Switching endpoints requires a new token. Forget removes the saved token. No command returns a token, and errors and logs omit credentials and message bodies.
- [ ] The app checks the MCP protocol and tool availability. It shows the server-supplied agent, pod IDs, role and purpose, and distinguishes authentication failure, an unreachable server, a missing tool, and an empty pod list. Child-only access works.
- [ ] The production bundle uses local assets, a restrictive CSP, and a capability that expressly allows only the app's narrow IPC commands for the main WebView. Production navigation outside the bundle and generic IPC are blocked. The new desktop job leaves the Ubuntu and macOS Relay Rust matrix in place.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Verified TLS (including hybrid and fallback), endpoint restrictions, and request limits. | Integration | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` for `relay_https_prefers_hybrid_and_allows_classical_fallback`, `relay_https_rejects_invalid_endpoints_peers_and_responses`, and `relay_https_times_out_while_reading_a_response`. The local HTTPS fixture uses a test trust root and records the negotiated group. |
| Credentials are scoped to the endpoint, forgotten on request, and redacted. | Unit | macOS desktop runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib`, including `connection_credentials_are_scoped_and_redacted` with a fake Keychain. Ticket 18 exercises the OS Keychain. |
| The app checks the protocol and shows the right connection status and pod list. | Integration, UI | macOS desktop builds the fixture with `cargo build -p relay-cli --locked`, then runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` for `relay::relay_mcp_handshake_checks_tools_and_reads_actor` against real Relay HTTPS and `relay_mcp_rejects_incompatible_peers_and_redacts_errors`. Run `npm --prefix apps/desktop test` for **Connection and pod list**. |
| The release WebView boundary and existing Rust CI matrix are preserved. | Functional | macOS desktop builds local assets with `npm --prefix apps/desktop run build` and runs `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`. Check both existing `rust` matrix jobs on the PR. |
