# 18 Package and smoke-test the macOS app

**What to build:** Build the universal DMG in macOS CI. Add a protected release workflow that signs with Developer ID Application, notarizes and staples the DMG, and verifies the artifact. Document host TLS and token setup, installation, updating by DMG, and the end-to-end smoke procedure.

**Blocked by:** [17 (Desktop messaging and owner actions)](17-desktop-messaging-and-owner-actions.md)

**Status:** ready-for-agent

**Spec:** [Build, distribution, and verification](../docs/SPEC.md#build-distribution-and-verification)

- [ ] The macOS desktop job builds the universal DMG without release credentials. The protected release workflow signs with the hardened runtime, notarizes, staples, and verifies the artifact before distribution. Confirm Apple Silicon and Intel slices, Gatekeeper acceptance and a valid staple.
- [ ] The documented setup connects the installed release to a real HTTPS Relay server with distinct owner and worker tokens. The app shows the connected actor and their pods. Reopening the app uses the saved Keychain token. Forget removes that token and requires fresh setup.
- [ ] A worker reads the thread and their inbox's lease state, sends a message, and replies. The owner sees the activity, steers a stream, grants and revokes worker membership, and the revoked worker loses access on refresh. Record a redacted result from the packaged WebView.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The artifact has both architectures, release signing, notarization, and a valid staple. | — | macOS desktop **Universal DMG** runs `npm --prefix apps/desktop run tauri -- build --target universal-apple-darwin --bundles dmg` and inspects both slices with `lipo -archs`. Protected release **Verify macOS distribution** checks `codesign --verify --deep --strict` and `spctl --assess --type execute` on the app and `xcrun stapler validate` on the DMG. |
| The packaged app connects, restores, and forgets credentials on macOS. | — | Manual **Packaged macOS smoke**, connection step. Start from the signed DMG and use the documented Relay HTTPS and Keychain flow. |
| The packaged app supports the planned member and owner workflows and reflects revocation. | — | Manual **Packaged macOS smoke**, owner and worker steps. Seed a pod and its subpod with the CLI, exercise writes and an existing lease through the packaged app, and verify revocation using the worker's existing token. |
