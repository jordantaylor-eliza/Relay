# 34 Start Relay with an empty workspace

**What to build:** Keep the preview install, fresh roots, and desktop startup free of demo data. Make the existing seeded development fixture opt-in.

**Blocked by:** [15 (Desktop secure connection)](15-desktop-secure-connection.md)

**Status:** done

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding)

- [x] The preview installer and first launch install or start the client without provisioning a root or importing a fixture. A fresh Relay root has no pods, messages, or roster entries. Existing roots and saved connections survive installation and upgrade.
- [x] Only `scripts/dev-desktop.sh --demo` starts and seeds the checkout-local HTTPS fixture. Keep its known tokens and certificate trust inside explicit demo sessions. Normal and packaged launches ignore retained demo credentials and never trust its certificate. Preserve stop and clean for the fixture and update the launcher instructions.
- [x] A disconnected user can see how to set up their own Relay host or connect to an existing one. An authenticated user with no accessible pods sees how to create a first parent pod on their own host or ask the owner for the exact pod ID. An empty membership list stays distinct from a connection error and reveals no inaccessible pods.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Installation and launch leave new roots empty and preserve existing data. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `fresh_relay_root_has_no_pods_or_messages`. **Verify preview installer** runs `scripts/test-install-preview.sh`. Run the **Fresh preview install and upgrade smoke** in the packaged app with an isolated home and the preview installer. |
| Normal and packaged launches exclude demo data, tokens, and certificate trust. | Unit, — | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib` runs `ordinary_tls_denies_trusted_demo_issuers`. Add `--features tauri/custom-protocol` to run `packaged_app_ignores_demo_ca_argument` with the bundler's production feature. Run **Lint the local desktop launcher** and the **Desktop launcher with and without --demo smoke**. Retain a demo fixture across launches and verify both ordinary modes reject its token and certificate. |
| Empty states show next steps and distinguish errors from empty membership. | UI | `npm --prefix apps/desktop test` runs **Setup and empty membership show the next action**. |
