# 01 Replace the TypeScript scaffold with a Cargo workspace and Rust CI

**What to build:** Remove the TypeScript source, Bun tests, package and compiler configuration, and Bun CI jobs. Create the root Cargo workspace with five stub crates, one smoke test per crate, and a single `relay` binary in `relay-cli`. Commit `Cargo.lock` and pin the stable toolchain in `rust-toolchain.toml`. Run Rust checks in a single cached Ubuntu CI job. Update `README.md` for the Rust workspace and point historical scaffold references at the baseline revision.

**Blocked by:** None

**Status:** done

**Spec:** [Relay Rust CLI](../docs/SPEC.md#1-crate-layout)

This ticket records the original Rust CI setup. See the [current macOS
verification job](README.md#verification).

- [x] Cargo recognizes all five members and only `relay-cli` defines a binary target named `relay`.
- [x] The sole CI job, `rust`, uses the pinned stable toolchain and Cargo caching on Ubuntu. Formatting, check, Clippy, and all five smoke tests pass.
- [x] The TypeScript and Bun source, tests, configuration, and CI jobs are gone. The README describes the Rust workspace and its verification commands.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Cargo recognizes all five members and only `relay-cli` defines a binary target named `relay`. | — | The `rust` job's Check step runs `cargo check --workspace --locked`. Run `cargo metadata --locked --no-deps --format-version 1` to verify the full member and binary target list. |
| The sole CI job, `rust`, uses the pinned stable toolchain and Cargo caching on Ubuntu. Formatting, check, Clippy, and all five smoke tests pass. | Unit, Functional | In the `rust` job, verify toolchain setup and the cache step. Format runs `cargo fmt --all --check`, Check runs `cargo check --workspace --locked`, and Clippy runs `cargo clippy --workspace --all-targets --locked -- -D warnings`. Unit tests runs the four library `tests::workspace_smoke` tests with `cargo test --workspace --locked --lib`. Functional tests runs the CLI's `workspace_smoke` with `cargo test -p relay-cli --locked --test functional`. |
| The TypeScript and Bun source, tests, configuration, and CI jobs are gone. The README describes the Rust workspace and its verification commands. | — | Check that `git ls-files -- cli core mcp tests package.json bun.lock tsconfig.json` returns no paths. Review the remaining tracked files and ignore entries for TypeScript and Bun tooling. Verify that the README commands match the passing steps in the sole `rust` CI job. |
