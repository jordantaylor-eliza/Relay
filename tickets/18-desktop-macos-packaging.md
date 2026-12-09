# 18 Package and smoke-test the macOS app

**What to build:** Build the universal DMG in macOS CI. Add an owner-only manual release workflow on `main` that signs with Developer ID Application, notarizes and staples the DMG, and verifies the artifact. Document release setup, host TLS and token setup, installation, updating by DMG, and the end-to-end smoke procedure.

**Blocked by:** [17 (Desktop messaging and owner actions)](17-desktop-messaging-and-owner-actions.md)

**Status:** done-pending-smoke

**Spec:** [Build, distribution, and verification](../docs/SPEC.md#build-distribution-and-verification)

- [x] The macOS release job runs only on manual dispatch of `main` and fails before reading release secrets unless the original actor and triggering actor are both `jordantaylor-eliza`. Missing secrets fail the job before checkout.
- [ ] The macOS desktop job builds the universal DMG without release credentials. The owner-only release workflow signs with the hardened runtime, notarizes, staples, and verifies the artifact before distribution. Confirm Apple Silicon and Intel slices, Gatekeeper acceptance and a valid staple.
- [ ] The documented setup connects the installed release to a real HTTPS Relay server with distinct owner and worker tokens. The app shows the connected actor and their pods. Reopening the app uses the saved Keychain token. Forget removes that token and requires fresh setup.
- [ ] A worker reads the thread, confirms Tasks is absent, sends a message, and replies. The owner sees the activity, steers a stream, grants and revokes worker membership, and the revoked worker loses access on refresh. Record a redacted result from the packaged WebView.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Only the owner's dispatch or rerun on `main` can reach signing. Signing requires all six environment secrets. | — | Local `actionlint` and **Release scope review** verify manual dispatch, the `main` ref, pinned actions, read-only contents access, and a single job referencing `release`. **Owner gate matrix** runs **Require repository owner** with matching, mismatched, and missing identities. **Release secret preflight** runs **Require release secrets** with all six dummy values, each value missing in turn, and none of the values. Failure output lists only the missing secret names. |
| The artifact has both architectures, release signing, notarization, and a valid staple. | — | macOS desktop **Universal DMG** runs `npm --prefix apps/desktop run tauri -- build --ci --target universal-apple-darwin --bundles dmg --no-sign -- --locked` and checks the mounted app's slices with `lipo -archs`. The local **Signing dry run** runs `bash scripts/sign-desktop-app.sh "$app" - /dev/null` on a disposable universal app and checks hardened runtime on both slices of each executable. It confirms deep verification rejects a missing helper. Owner-dispatched **Sign app and disk image** checks both Developer ID signatures with `codesign --verify --strict --deep --all-architectures` before **Notarize and staple the DMG**. **Verify macOS distribution** checks both executables for both slices and hardened runtime, checks the app with deep verification and `spctl --assess --type execute`, and checks the DMG with `spctl --assess --type open` and `xcrun stapler validate`. |
| The packaged app connects, restores, and forgets credentials on macOS. | — | Manual [**Packaged macOS smoke**](../apps/desktop/distribution.md#packaged-macos-smoke), **Connect and restore** and **Forget**. Use an unsigned build while signing setup is pending and a signed DMG before distribution. |
| The packaged app supports the planned member and owner workflows and reflects revocation. | — | Manual [**Packaged macOS smoke**](../apps/desktop/distribution.md#packaged-macos-smoke), **Worker reads and writes**, **Owner reads and writes**, and **Worker loses access**. Seed the pod and subpod with the CLI. Confirm Tasks is absent, and use the original worker token after revocation. |

### Local signing dry run

On macOS 26.6, `actionlint`, the Release scope review, all nine Owner gate
matrix cases, and all eight Release secret preflight cases passed. A disposable
universal app and its helper passed strict deep verification with ad-hoc
signatures and hardened runtime. Removing the helper failed both verification
and signing. Gatekeeper rejected the ad-hoc fixture as expected.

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

The owner configures the six release secrets and dispatches the workflow from
`main` once Actions can run. Verify both slices, Gatekeeper acceptance, and
the notarization staple, then run **Packaged macOS smoke** on the signed DMG.
