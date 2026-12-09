# 40 Warn about retired desktop development CA trust

**What to build:** Help macOS developers remove SSL trust left behind by an older Relay desktop launcher.

**Blocked by:** [34 (Bare workspaces)](34-bare-workspaces.md)

**Status:** ready-for-agent

**Spec:** [Desktop client (Tauri)](../docs/SPEC.md#12-desktop-client-tauri)

- [ ] On ordinary and `--demo` starts, have `scripts/dev-desktop.sh` check the login Keychain for a still SSL-trusted retired `Relay Desktop Dev CA`. Print a warning on stderr directing the operator to select the certificate in Keychain Access and remove its SSL trust. Start normally in all cases and leave the trust settings alone.

If a later change extends `WithoutDemo`'s issuer deny-list, compare SHA-512
digests of the issuing CAs' DER-encoded SPKIs using the verified chain. Verify
that a trusted CA with the same name and a different key still works.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Both launch modes warn only while the retired CA is SSL-trusted, without changing Keychain trust or weakening ordinary TLS. | Unit, — | The macOS desktop job runs **Lint the local desktop launcher** and `ordinary_tls_denies_trusted_demo_issuers` via `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib`. Run **Retired Dev CA launcher smoke** in a disposable macOS account with the CA trusted, present but untrusted, and absent. Verify the warning, successful starts, and unchanged trust settings in both modes. |
