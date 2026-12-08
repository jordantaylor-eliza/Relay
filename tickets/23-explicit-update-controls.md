# Add explicit update controls

**Status:** in-progress

## What to build

Open the private Releases page from desktop Settings and allow scripts to run
an explicit update of the managed macOS preview CLI.

## Blocked by

21

## Spec

[Desktop client](../docs/SPEC.md#12-desktop-client-tauri)

## Acceptance

- [ ] Desktop Settings opens the fixed Releases page while connected or disconnected and reports failures.
- [ ] `relay update` works without Relay storage, refuses unmanaged installations, and uses the embedded verified preview installer.
- [ ] Current user guidance and the ticket board describe the update paths.

## Verification

| Acceptance | Layer | Verification |
| --- | --- | --- |
| Desktop release page | UI, functional | `npm --prefix apps/desktop test`: `opens the update download page while disconnected and reports failures` and `opens the download page from connected Settings`; `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc`: `production_ipc_is_main_webview_only`; review fixed URL and no-argument IPC. |
| Managed CLI update | Functional | `cargo test -p relay-cli --locked --test functional update_refuses_unmanaged_binary_without_storage`; macOS CI `RELAY_TEST_BIN="$PWD/target/debug/relay" bash scripts/test-install-preview.sh` tests no-op, bad checksum, replacement and ownership. |
| Guidance and board | — | Review README, desktop distribution and compare README ticket table with board. |
