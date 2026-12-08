# Publish automatic macOS previews

**Status:** in-progress

## What to build

Publish an unsigned macOS preview after main CI and offer authenticated,
checksum-verified installation of the universal CLI for repository readers.

## Blocked by

18 (unsigned DMG build available; signing remains separate)

## Spec

[Desktop build and distribution](../docs/SPEC.md#build-distribution-and-verification)

## Acceptance

- [ ] Successful main CI publishes a complete commit-specific unsigned DMG, universal CLI and installer; PRs never publish.
- [ ] The installer uses private repository read access, pins a complete preview, verifies its binary, and protects existing files.
- [ ] The README explains installation and matches the board.

## Verification

| Acceptance | Layer | Verification |
| --- | --- | --- |
| Publish complete main previews only | — | CI `desktop` builds and checks both CLI slices, smokes the native slice, and validates DMG; review `publish-preview` gate and draft publication. First main CI release is pending. |
| Authenticated, verified installer | — | CI `desktop`: `bash scripts/test-install-preview.sh`, `bash -n scripts/install-preview.sh`, `shellcheck scripts/install-preview.sh`; manual private GitHub API download check. |
| README and board agree | — | Review `README.md` install instructions and compare its ticket table with `tickets/README.md`. |
