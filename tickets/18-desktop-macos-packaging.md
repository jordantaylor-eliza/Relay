# 18 Package and smoke-test the macOS app

**What to build:** Build the universal DMG in macOS CI. Add a protected release workflow that signs with Developer ID Application, notarizes and staples the DMG, and verifies the artifact. Document host TLS and token setup, installation, updating by DMG, and the end-to-end smoke procedure.

**Blocked by:** [17 (Desktop messaging and owner actions)](17-desktop-messaging-and-owner-actions.md)

**Status:** in-progress

**Spec:** [Build, distribution, and verification](../docs/SPEC.md#build-distribution-and-verification)

- [ ] The macOS desktop job builds the universal DMG without release credentials. The protected release workflow signs with the hardened runtime, notarizes, staples, and verifies the artifact before distribution. Confirm Apple Silicon and Intel slices, Gatekeeper acceptance and a valid staple.
- [ ] The documented setup connects the installed release to a real HTTPS Relay server with distinct owner and worker tokens. The app shows the connected actor and their pods. Reopening the app uses the saved Keychain token. Forget removes that token and requires fresh setup.
- [x] A worker reads the thread and their inbox's lease state, sends a message, and replies. The owner sees the activity, steers a stream, grants and revokes worker membership, and the revoked worker loses access on refresh. Record a redacted result from the packaged WebView.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The artifact has both architectures, release signing, notarization, and a valid staple. | — | macOS desktop **Universal DMG** runs `npm --prefix apps/desktop run tauri -- build --ci --target universal-apple-darwin --bundles dmg --no-sign -- --locked` and checks the mounted app for exactly `arm64` and `x86_64` with `lipo -archs`. Protected **macOS release** runs **Sign app and disk image**, **Notarize and staple the DMG**, and **Verify macOS distribution** for `codesign --verify --deep --strict --all-architectures`, `spctl --assess`, and `xcrun stapler validate` before artifact upload. |
| The packaged app connects, restores, and forgets credentials on macOS. | — | Manual [**Packaged macOS smoke**](../apps/desktop/distribution.md#packaged-macos-smoke), **Connect and restore** and **Forget**. Use an unsigned build while signing setup is pending and a signed DMG before distribution. |
| The packaged app supports the planned member and owner workflows and reflects revocation. | — | Manual [**Packaged macOS smoke**](../apps/desktop/distribution.md#packaged-macos-smoke), **Worker reads and writes**, **Owner reads and writes**, and **Worker loses access**. Seed the pod, subpod, and active lease with the CLI. Use the original worker token after revocation. |

### Unsigned packaged smoke result

On December 7, 2026, a local unsigned Universal DMG built at `c4c6d3a`
passed the one-Mac smoke on Apple Silicon running macOS 26.6 (25G72).
The build's source tree matched main at `0c3a7c7`, which supplied the
fixture's `relay` binary. `lipo -archs` reported `x86_64 arm64` on the
app copied from the mounted DMG. The temporary CA passed macOS certificate
verification, and the fixture negotiated TLS 1.3 with `X25519MLKEM768`.
[Main's macOS desktop CI](https://github.com/jordantaylor-eliza/Relay/actions/runs/47986514317)
also built and verified both slices of its unsigned artifact.

| Manual check | Result |
| --- | --- |
| Connect and restore | Pass. The worker saw both the parent and lane with worker roles. After quitting and reopening the same copy, blank-token **Reconnect** restored the worker and both pods. |
| Worker reads and writes | Pass. The lane showed the seeded thread and an active inbox lease with the worker as holder and an expiry. The worker's send and reply appeared in the thread. |
| Forget | Pass. The Keychain item was absent after **Forget connection**. Relaunch showed empty setup, and submitting the endpoint with a blank token required fresh credentials. |
| Owner reads and writes | Pass. The owner saw both worker entries, posted a steer, granted a test observer, and confirmed the worker's lane revocation. The roster showed the observer as active and the worker as revoked. |
| Worker loses access | Pass. The original worker token still opened the parent. After **Refresh**, the lane and its thread, inbox, and write controls were absent. |

Ticket 18 remains in progress pending Developer ID signing, notarization,
Gatekeeper and staple verification, and smoke sign-off on the signed DMG.
