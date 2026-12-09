# 29 Run Relay actions from the IRC input line

**What to build:** Add slash commands to the single-line composer and use the same typed actions as the channel and Requests controls. Use existing MCP operations for handoffs and claims and keep the claim acknowledgment private to the caller.

**Blocked by:** [27 (IRC workspace)](27-desktop-irc-layout.md), [28 (Desktop join approvals)](28-desktop-join-approvals.md)

**Status:** done

**Spec:** [Desktop slash commands](../docs/SPEC.md#desktop-slash-commands)

- [x] Plain input sends through the existing recipient picker or reply mode. `/msg`, `/handoff`, and `/steer` map to the selected pod's existing tools. `/topic` reads the selected pod's purpose. `/help` lists accepted syntax and `//` sends a literal leading slash. Unknown or invalid commands show safe feedback and make no write.
- [x] `/join #POD` opens an accessible channel or requests the exact supplied scope. `/approve`, `/deny`, and `/withdraw` resolve against full request UUIDs in the selected channel. Use the same role selection and scope rules as Requests. Keep `/join` available with no selected channel.
- [x] `/claim UUID` acquires or returns the authenticated actor's live lease on that assignment in the selected pod using Relay's default TTL. Display an acknowledged claim once as a local notice, with its expiry. Use the existing agent CLI or MCP paths for other lease actions. Keep inbox browsing and a Tasks view out of the desktop.
- [x] Keep all commands typed and pod-scoped. Rust uses the connected credential and supplies no caller override. Keep message UUIDs and input fixed for retries and never automatically repeat an uncertain lease acquisition. Preserve safe drafts and feedback, including unknown commands, without logging raw input or relaying stale actions into a new channel or session.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The input line handles conversation, handoff, steering, purpose, and syntax. | UI | `npm --prefix apps/desktop test` runs **IRC input parses and routes Relay commands**. |
| Join and decision commands use the same scope and state as Requests. | UI | `npm --prefix apps/desktop test` runs **IRC join and approval commands use Requests actions** and **An uncertain join reuses its UUID across Requests and IRC input**. |
| Claim acquisition uses only the caller's inbox and produces a private acknowledgment. | Integration, UI | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_desktop_claim_uses_own_inbox` and `relay_https_desktop_claim_handles_redacted_conflict`. `npm --prefix apps/desktop test` runs **IRC claim notices are local and acknowledge once**. |
| Command IPC, session boundaries, and retries preserve identity and writes. | Integration, Functional, UI | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_desktop_handoff_retries_once_in_scope`. Run the same manifest with `--locked --features custom-protocol --test ipc` for `production_ipc_is_main_webview_only`. `npm --prefix apps/desktop test` runs **IRC command drafts and retries stay in their session**. |
