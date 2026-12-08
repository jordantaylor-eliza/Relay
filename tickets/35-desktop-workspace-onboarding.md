# 35 Create or join a workspace on desktop first run

**What to build:** Add a first-run choice to the macOS app. Create a local workspace with one parent pod, or connect to an existing workspace and use Requests.

**Blocked by:** [28 (Desktop join approvals)](28-desktop-join-approvals.md), [34 (Bare workspaces)](34-bare-workspaces.md), [36 (CLI workspace onboarding)](36-cli-workspace-onboarding.md)

**Status:** ready-for-agent

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding), [Security](../docs/SPEC.md#security)

- [ ] After checking for saved connections, a fresh setup offers **Create a new workspace** and **Join an existing workspace**. A saved endpoint retains reconnect with its own Keychain item. Use the IRC workspace's channel and Requests views and the existing normalized endpoint key for the connection that ticket 33 can save as a network.
- [ ] Create accepts a parent pod name and purpose. The Rust backend initializes one dedicated private root, uses a fixed backend pin for the owner, and creates the pod through the matching packaged Relay binary's local bootstrap. Manage that binary as an app-owned loopback HTTPS server. Show the channel only after the verified MCP connection reports the expected owner and pod. Resume interrupted setup or reconnect without replacing existing data, creating duplicate pods, or adopting an unrelated root.
- [ ] Generate the owner bearer in Rust. Keep the raw token in the app's endpoint-scoped Keychain item and write only its SHA-512 digest and actor mapping to the private server configuration. Scope local certificate trust to the app-managed loopback endpoint and verify hostname and chain. Keep TLS 1.3 and the hybrid preference on both paths. A failed startup, trust check, or credential step fails closed with a safe retry. Keep credentials and message bodies out of logs, command arguments, and IPC responses. Allow only narrow setup commands from the bundled main WebView.
- [ ] After creation, show per-agent CLI and stdio instructions with the actual executable and root paths and a distinct pin per trusted launcher. Explain how the pod owner approves those agents in Requests. Include the existing operator instructions for agents that need a reachable HTTPS endpoint and individual bearer tokens.
- [ ] Join uses the existing verified HTTPS connection form and masked token entry. Offer the caller's accessible channels and let the caller enter the exact pod ID provided by its owner. Use Requests for the submission and status, and refresh authorized channels after approval. Authentication failure, an invalid target, or a pending request grants no pod access.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| First-run choices and saved connection restore use the existing endpoint boundary. | UI | `npm --prefix apps/desktop test` runs **First-run choices preserve saved connections**. |
| Create starts real Relay, opens the owner channel, and recovers an interrupted setup. | Integration, — | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_bootstrap_creates_one_parent_and_resumes`. Run the **Packaged create and reconnect smoke** on a Mac without a separate CLI install. |
| Local trust, credentials, and release IPC fail closed at their boundaries. | Integration, Functional | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay_https_bootstrap_limits_local_trust_and_keeps_credentials_private`. Run the same manifest with `--locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`. |
| The owner can bring a separately pinned agent into the first pod using the setup instructions. | — | Run the **Packaged workspace and pinned agent join smoke** with one new stdio client and an owner decision in Requests. |
| Join uses the authenticated actor and reveals the requested channel only after approval. | UI, Integration | `npm --prefix apps/desktop test` runs **Join setup opens accessible channels or requests the supplied ID**. Run the desktop transport command above for `relay::relay_https_onboarding_join_requires_approval`. |
