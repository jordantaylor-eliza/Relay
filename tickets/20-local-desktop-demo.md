# 20 Run the desktop app against a local HTTPS demo

**What to build:** Add a macOS launcher that builds Relay, creates an HTTPS fixture with demo pods, and opens the desktop app. Document credential setup and fixture cleanup.

**Blocked by:** [17 (Desktop messaging and owner actions)](17-desktop-messaging-and-owner-actions.md)

**Status:** in-progress

**Spec:** [Desktop client (Tauri)](../docs/SPEC.md#12-desktop-client-tauri)

- [ ] One command from a clean macOS checkout starts a seeded HTTPS server and launches Tauri dev. `--packaged` builds and opens the unsigned app.
- [ ] The owner can approve local certificate trust, copy the owner token without exposing either token in output, and connect as the owner or worker. The token mapping has mode `0600`.
- [ ] A repeat launch reuses the demo state. `stop` stops the fixture listener. `clean` also removes the fixture and its CA trust with macOS authorization.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Clean-checkout launch and seeded pods in both app modes. | — | macOS desktop **Lint the local desktop launcher** runs `/bin/bash -n scripts/dev-desktop.sh` and `shellcheck scripts/dev-desktop.sh`. Manual **Local demo launch** runs both documented launch modes and inspects the pod list and thread; use the CLI to inspect seeded leases if needed. |
| Verified localhost HTTPS, separate identities, and private credentials. | — | Manual **Local demo credentials** checks the macOS trust prompt, mode `0600` on `tokens`, no token in launcher output, an unauthenticated HTTPS `401`, clipboard handoff, and distinct owner and worker roles when connecting. |
| State reuse, stop, and trust cleanup. | — | Manual **Local demo lifecycle** checks state reuse on a repeat launch, no listener after `stop`, and no fixture directory or trusted CA after `clean`. |
