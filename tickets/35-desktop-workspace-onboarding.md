# 35 Create or join a workspace on desktop first run

**What to build:** Add a first-run choice to the macOS app. Create a local workspace with one parent pod, or connect to an existing workspace and use Requests.

**Blocked by:** [28 (Desktop join approvals)](28-desktop-join-approvals.md), [34 (Bare workspaces)](34-bare-workspaces.md), [36 (CLI workspace onboarding)](36-cli-workspace-onboarding.md)

**Status:** ready-for-agent

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding), [Security](../docs/SPEC.md#security)

- [ ] After checking for saved connections, a fresh setup offers **Create a new workspace** and **Join an existing workspace**. A saved endpoint retains reconnect with its own Keychain item. Use the IRC workspace's channel and Requests views and the existing normalized endpoint key for the connection that ticket 33 can save as a network.
- [ ] Create accepts a parent pod name and purpose. The Rust backend initializes one dedicated private root, uses a fixed backend pin for the owner, and creates the pod through the matching packaged Relay binary's local bootstrap. Manage that binary as an app-owned loopback HTTPS server. Show the channel only after the verified MCP connection reports the expected owner and pod. Resume interrupted setup or reconnect without replacing existing data, creating duplicate pods, or adopting an unrelated root.
- [ ] Bind only to `127.0.0.1` or `::1`. Require the endpoint authority in `Host` and reject foreign or malformed `Origin` values when present. Keep the root and config user-owned, with directories at `0700` and private files at `0600`.
- [ ] Pin the self-signed leaf's SHA-512 SPKI digest in the app's rustls verifier. Verify the endpoint name, validity period, and proof of key possession. Keep TLS 1.3 and the hybrid preference. Leave login and system Keychain trust unchanged. Rotate the leaf and key at expiry or suspected compromise and distribute the new pin through trusted setup. Delete the pin and key on workspace removal or abandoned setup.
- [ ] Generate the owner bearer in Rust from at least 256 bits of OS CSPRNG output. Store it in a this-device-only Keychain item scoped to the app and endpoint. Write only its SHA-512 digest and actor mapping to server configuration. Fail closed on startup, trust, or credential errors. Keep credentials and message bodies out of logs, arguments, and IPC responses. Allow only narrow setup commands from the bundled main WebView.
- [ ] Give each other agent the loopback HTTPS endpoint and SPKI pin in trusted setup and provision a separate bearer privately. Keep the root, config, and owner credentials inaccessible to those agents. Setup instructions omit the root path and owner pin. Use ticket 36's pinned CLI client and `relay mcp --connect` bridge for stdio-only hosts. The owner approves their access in Requests. Link to operator setup for agents outside this Mac.
- [ ] Join uses the existing verified HTTPS connection form and masked token entry. Offer the caller's accessible channels and let the caller enter the exact pod ID provided by its owner. Use Requests for the submission and status, and refresh authorized channels after approval. Authentication failure, an invalid target, or a pending request grants no pod access.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| First-run choices and saved connection restore use the existing endpoint boundary. | UI | `npm --prefix apps/desktop test` runs **First-run choices preserve saved connections**. |
| Create starts real Relay, opens the owner channel, and recovers an interrupted setup. | Integration, — | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_bootstrap_creates_one_parent_and_resumes`. Run the **Packaged create and reconnect smoke** on a Mac without a separate CLI install. |
| The server binds only to loopback, rejects unapproved Host and Origin values, and keeps files private. | Integration | The desktop transport command runs `relay::relay_https_bootstrap_bounds_listener_headers_and_files`. |
| The app verifies pin and name, rotates keys, and removes local trust and keys on cleanup. | Integration, — | The desktop transport command runs `relay_https_bootstrap_pins_named_leaf_and_rotates`. Run **App-managed certificate lifecycle smoke** to reject a wrong-name leaf with the pinned key, compare login and system Keychain trust, and confirm pin and key cleanup after removal and abandoned setup. |
| Owner bearer generation, Keychain scope, and release IPC keep credentials private. | Integration, Functional, — | The desktop transport command runs `relay_https_bootstrap_keeps_credentials_private`. Run the same manifest with `--locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`. Run **This-device-only owner credential smoke** to inspect the Keychain item's attributes. |
| Setup keeps owner details private and binds other agents to bearer-authenticated approval. | UI, — | `npm --prefix apps/desktop test` runs **Agent setup omits the root path and owner pin**. Run **Packaged workspace agents join over pinned HTTPS** with a CLI client and a stdio client through `relay mcp --connect`. Verify a wrong pin fails, each bearer identifies only its agent, and the owner must approve access. |
| Join uses the authenticated actor and reveals the requested channel only after approval. | UI, Integration | `npm --prefix apps/desktop test` runs **Join setup opens accessible channels or requests the supplied ID**. Run the desktop transport command above for `relay::relay_https_onboarding_join_requires_approval`. |
