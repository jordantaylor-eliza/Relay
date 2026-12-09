# 36 Initialize and join a workspace from the CLI

**What to build:** Add local `relay init`, HTTPS `relay join`, and a stdio bridge to Relay's stateless Streamable HTTP endpoint. Reuse local bootstrap, the join request operation, and one CLI HTTPS verifier.

**Blocked by:** [26 (Pod join CLI and MCP)](26-pod-join-cli-mcp.md), [34 (Bare workspaces)](34-bare-workspaces.md)

**Status:** done

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding), [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership)

- [x] `relay init` uses `--root` or `RELAY_ROOT` and requires a trusted launcher pin. Prepare an empty, user-owned root and set its mode to `0700`. Refuse a populated or symlinked root, a root owned by another user, or a group- or world-writable parent without changing data. A repeat on the same empty root is safe. Report the resolved root and pin. The first `pod create` records its pinned actor as owner.
- [x] Fully trusted direct-root agents use `relay --pod POD pod join request --id UUID` or the stdio equivalent. `relay join POD --endpoint HTTPS_URL --id UUID` makes the same exact request over verified Streamable HTTP. Take the bearer from a masked prompt or stdin. The bearer mapping is the only HTTPS actor source. Retry and read the recorded state with the same UUID, including after the owner decides.
- [x] Verify TLS 1.3 and the endpoint name, prefer the hybrid group, and use macOS chain validation when no pin is configured. Reject redirects, invalid credentials, and actor overrides. Keep tokens and message bodies out of command arguments, diagnostic output, and logs. Document bare init, first pod creation, and local and remote join through approval in the agent guide.
- [x] The CLI HTTPS client and `relay join` accept `--spki-sha512 HEX` for an exact configured endpoint. The leaf's SHA-512 SPKI pin replaces chain validation only for that endpoint. Still verify its name or IP, certificate dates, and key possession. Fail closed on mismatches without falling back to macOS trust. There is no skip-verification option.
- [x] `relay mcp --connect HTTPS_URL --spki-sha512 HEX --bearer-file PATH` forwards MCP initialization and calls from stdio to one Relay endpoint with the same verifier. Bridge mode needs no local root or actor pin. The endpoint derives the actor from the bearer.
- [x] In bridge mode read the bearer from a user-owned regular file at mode `0600`. Reject symlinks and unsafe files. Accept no bearer in arguments or environment variables, and reserve stdin for MCP.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Init requires a pin, sets mode 0700, and refuses populated roots, symlinks, foreign owners, and writable parents. | Functional | `cargo test -p relay-cli --locked --test functional` runs `init_prepares_empty_private_root_for_pinned_owner` and `init_refuses_populated_or_unsafe_root`. |
| Local join remains available and remote join retries one authenticated request through approval. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_join_cli_and_mcp_complete_same_lifecycle` and `join_https_replays_request_through_owner_approval`. |
| Remote join verifies its endpoint, rejects spoofing, and keeps secrets private. The workflows are documented. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `join_https_rejects_untrusted_endpoints_and_redacts_secrets`. Run the **CLI workspace onboarding smoke** using distinct local pins and a remote bearer against native Relay HTTPS. |
| Join and bridge fail closed on a wrong pin or a wrong endpoint name. | Functional | The functional command runs `join_https_rejects_wrong_pin_and_name` and `mcp_bridge_rejects_wrong_pin_and_name`. Include a macOS-trusted leaf with the wrong pin and a pin match with the wrong name. |
| Join and bridge reject malformed SPKI pins as usage errors. | Functional | The functional command runs `https_clients_reject_malformed_spki_pins` with 64-, 127-, and 130-character pins supplied by flag and by file to each command. |
| The stdio bridge initializes and forwards an authenticated call to pinned HTTPS. | Functional | The functional command runs `mcp_bridge_round_trips_stdio_to_pinned_https` and checks the server-supplied actor. |
| Bridge mode enforces bearer file permissions and refuses bearer input through arguments or environment variables. | Functional | The functional command runs `mcp_bridge_rejects_unsafe_bearer_files_and_inline_bearers`. |
