# Publish automatic macOS previews

**Status:** done-pending-smoke

**Issue:** [#77](https://github.com/jordantaylor-eliza/Relay/issues/77)

Main CI published `preview-9d706e4d68adc6a75f589d8d3646c63372091a3d`, the first
complete preview with the current asset names. The live CLI installer smoke
passed. The packaged app's fresh launch and saved connection upgrade check
still need a disposable macOS login.
[Main CI rerun](https://github.com/jordantaylor-eliza/Relay/actions/runs/48210503946/attempts/2)
[Published preview](https://github.com/jordantaylor-eliza/Relay/releases/tag/preview-9d706e4d68adc6a75f589d8d3646c63372091a3d)

## What to build

Publish an unsigned macOS preview after main CI and offer authenticated,
checksum-verified installation of the universal CLI for repository readers.

## Blocked by

18 (unsigned DMG build available; signing remains separate)

## Spec

[Desktop build and distribution](../docs/SPEC.md#build-distribution-and-verification)

## Acceptance

- [x] Successful main CI publishes a complete commit-specific unsigned DMG, universal CLI and installer; PRs never publish.
- [x] The installer uses private repository read access, pins a complete preview, verifies its binary, and protects existing files.
- [x] The README explains installation and matches the board.
- [ ] When a complete preview ships with `relay-macos-universal`, `relay-macos-universal.dmg`, and `install-preview.sh`, rerun the [ticket 34](34-bare-workspaces.md) live installer smoke and record the release tags and result.

## Verification

| Acceptance | Layer | Verification |
| --- | --- | --- |
| Publish complete main previews only | — | CI **Universal DMG**, **Build universal CLI**, and **Publish complete unsigned preview** passed. The `publish-preview` gate requires a push to `main` after both macOS jobs pass. Checked the published tag against the CI commit and matched GitHub's SHA-256 digests for `relay-macos-universal.dmg`, `relay-macos-universal`, and `install-preview.sh`. The mounted app and CLI both contain `arm64` and `x86_64`. [Desktop job](https://github.com/jordantaylor-eliza/Relay/actions/runs/48210503946/job/148019292534) [Publish job](https://github.com/jordantaylor-eliza/Relay/actions/runs/48210503946/job/148025715519) |
| Authenticated, verified installer | Functional, — | CI **Verify preview installer** passed `bash scripts/test-install-preview.sh`, `bash -n scripts/install-preview.sh`, and `shellcheck scripts/install-preview.sh scripts/test-install-preview.sh`. The live installer downloaded and verified the pinned CLI with private GitHub access. [Desktop job](https://github.com/jordantaylor-eliza/Relay/actions/runs/48210503946/job/148019292534) |
| README and board agree | — | Review `README.md` install instructions and compare its ticket table with `tickets/README.md`. |
| A published preview with the current asset names passes the live installer smoke. | Functional, — | CI **Functional tests** passed `fresh_relay_root_has_no_pods_or_messages`. On macOS 26.6 (arm64), the published `install-preview.sh` printed `Installed` for the preview above and `Already installed` on repeat. A fresh root had no pods or inbox entries. The installer refused to replace the unmanaged `v0.1.0-preview.1` CLI. After moving it aside, the new CLI read the existing pod and message and the root matched byte for byte after installation. Removed the temporary home and prefixes. Packaged first launch and saved connection upgrade remain pending. [Rust job](https://github.com/jordantaylor-eliza/Relay/actions/runs/48210503946/job/148019292649) [Fresh preview install and upgrade smoke](../apps/desktop/distribution.md#fresh-preview-install-and-upgrade-smoke) |
