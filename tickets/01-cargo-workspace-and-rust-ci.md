# 01 Create the Cargo workspace and Rust CI job

**What to build:** Create the root Cargo workspace and the five crate members. Reserve the single `relay` binary for `relay-cli`. Commit `Cargo.lock` and add a Rust job to `.github/workflows/ci.yml`. Keep the existing Bun jobs during the implementation stack.

**Blocked by:** None

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#1-crate-layout)

- [ ] Cargo recognizes all five members and only `relay-cli` defines a binary target named `relay`.
- [ ] The `rust` job passes Cargo check, test, and clippy. The existing Bun jobs still run independently.

## Verification

| Acceptance criterion | CI command and test |
| --- | --- |
| Cargo recognizes all five members and only `relay-cli` defines a binary target named `relay`. | In CI job `rust`, use `cargo metadata --locked --no-deps --format-version 1` to inspect member names and binary targets. |
| The `rust` job passes Cargo check, test, and clippy. The existing Bun jobs still run independently. | In CI job `rust`, run `cargo check --workspace --locked`, `cargo test --workspace --locked`, and `cargo clippy --workspace --all-targets --locked -- -D warnings`. Verify the `verify`, `test (unit)`, `test (integration)`, and `test (functional)` jobs on the same PR. |
