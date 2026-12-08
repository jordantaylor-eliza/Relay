# 34 Start Relay with an empty workspace

**What to build:** Keep the preview install, fresh roots, and desktop startup free of demo data. Make the existing seeded development fixture opt-in.

**Blocked by:** [15 (Desktop secure connection)](15-desktop-secure-connection.md)

**Status:** ready-for-agent

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding)

- [ ] The preview installer and first launch install or start the client without provisioning a root or importing a fixture. A fresh Relay root has no pods, messages, or roster entries. Existing roots and saved connections survive installation and upgrade.
- [ ] `scripts/dev-desktop.sh` launches the app without a fixture by default, including with `--packaged`. Only `--demo` starts and seeds the checkout-local HTTPS fixture. A prior demo stays separate from a normal launch. Preserve stop and clean for the fixture and update the launcher instructions.
- [ ] A disconnected user can see how to set up their own Relay host or connect to an existing one. An authenticated user with no accessible pods sees how to create a first parent pod on their own host or ask the owner for the exact pod ID. An empty membership list stays distinct from a connection error and reveals no inaccessible pods.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Installation and launch leave new roots empty and preserve existing data. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `fresh_relay_root_has_no_pods_or_messages`. Run the **Fresh preview install and upgrade smoke** in the packaged app with an isolated home and the preview installer. |
| The normal launcher and explicit demo use separate startup paths. | — | Run the desktop **Lint the local desktop launcher** step and the **Desktop launcher with and without --demo smoke**, with both a fresh checkout and a retained demo fixture. |
| Empty states show next steps and distinguish errors from empty membership. | UI | `npm --prefix apps/desktop test` runs **Setup and empty membership show the next action**. |
