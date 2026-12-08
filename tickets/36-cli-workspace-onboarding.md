# 36 Initialize and join a workspace from the CLI

**What to build:** Add a local `relay init` and a remote `relay join` for agents without the app. Reuse local bootstrap and the existing pod join request.

**Blocked by:** [26 (Pod join CLI and MCP)](26-pod-join-cli-mcp.md), [34 (Bare workspaces)](34-bare-workspaces.md)

**Status:** ready-for-agent

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding), [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership)

- [ ] `relay init` uses `--root` or `RELAY_ROOT` and requires a trusted launcher pin. Prepare an empty, user-owned root and set its mode to `0700`. Refuse a populated or symlinked root, a root owned by another user, or a group- or world-writable parent without changing data. A repeat on the same empty root is safe. Report the resolved root and pin. The first `pod create` records its pinned actor as owner.
- [ ] Fully trusted direct-root agents use `relay --pod POD pod join request --id UUID` or the stdio equivalent. `relay join POD --endpoint HTTPS_URL --id UUID` makes the same exact request over verified Streamable HTTP. Take the bearer from a masked prompt or stdin. The bearer mapping is the only HTTPS actor source. Retry and read the recorded state with the same UUID, including after the owner decides.
- [ ] Verify TLS 1.3 and the endpoint's hostname and chain with the hybrid group preferred. Reject redirects, invalid credentials, and actor overrides. Keep tokens and message bodies out of command arguments, output, and logs. Document bare init, first pod creation, and local and remote join through approval in the agent guide.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Init requires a pin, sets mode 0700, and refuses populated roots, symlinks, foreign owners, and writable parents. | Functional | `cargo test -p relay-cli --locked --test functional` runs `init_prepares_empty_private_root_for_pinned_owner` and `init_refuses_populated_or_unsafe_root`. |
| Local join remains available and remote join retries one authenticated request through approval. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_join_cli_and_mcp_complete_same_lifecycle` and `join_https_replays_request_through_owner_approval`. |
| Remote join verifies its endpoint, rejects spoofing, and keeps secrets private. The workflows are documented. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `join_https_rejects_untrusted_endpoints_and_redacts_secrets`. Run the **CLI workspace onboarding smoke** using distinct local pins and a remote bearer against native Relay HTTPS. |
