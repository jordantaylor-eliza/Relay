# Publish automatic macOS previews

**Status:** open

[PR #31](https://github.com/jordantaylor-eliza/Relay/pull/31) merged the publisher
and verified the installer with fixtures and an authenticated download. Restore
macOS Actions billing and rerun main CI to publish the first complete preview.
The [only published preview](https://github.com/jordantaylor-eliza/Relay/releases/tag/v0.1.0-preview.1)
uses the earlier asset names. Run and record the live install and upgrade smoke
below once previews with the current names are available.

## What to build

Publish an unsigned macOS preview after main CI and offer authenticated,
checksum-verified installation of the universal CLI for repository readers.

## Blocked by

18 (unsigned DMG build available; signing remains separate)

## Spec

[Desktop build and distribution](../docs/SPEC.md#build-distribution-and-verification)

## Acceptance

- [ ] Successful main CI publishes a complete commit-specific unsigned DMG, universal CLI and installer; PRs never publish.
- [x] The installer uses private repository read access, pins a complete preview, verifies its binary, and protects existing files.
- [x] The README explains installation and matches the board.
- [ ] When a complete preview ships with `relay-macos-universal`, `relay-macos-universal.dmg`, and `install-preview.sh`, rerun the [ticket 34](34-bare-workspaces.md) live installer smoke and record the release tags and result.

## Verification

| Acceptance | Layer | Verification |
| --- | --- | --- |
| Publish complete main previews only | — | CI `desktop` builds and checks both CLI slices, smokes the native slice, and validates DMG; review `publish-preview` gate and draft publication. First main CI release is pending. |
| Authenticated, verified installer | — | CI `desktop`: `bash scripts/test-install-preview.sh`, `bash -n scripts/install-preview.sh`, `shellcheck scripts/install-preview.sh`; manual private GitHub API download check. |
| README and board agree | — | Review `README.md` install instructions and compare its ticket table with `tickets/README.md`. |
| A published preview with the current asset names passes the live installer smoke. | — | Run [**Fresh preview install and upgrade smoke**](../apps/desktop/distribution.md#fresh-preview-install-and-upgrade-smoke) in a disposable macOS home. Confirm the installer selects the intended release, launches empty on a fresh install, and preserves saved connections and workspace data on upgrade from a prior preview. |
