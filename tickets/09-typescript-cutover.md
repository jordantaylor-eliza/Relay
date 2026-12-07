# 09 Cut over to the Rust CLI

**What to build:** Remove `cli/`, `core/`, `mcp/`, `tests/`, `package.json`, `bun.lock`, `tsconfig.json`, the Bun jobs and steps in `.github/workflows/ci.yml`, and the Bun-specific `.gitignore` entries. Keep the Rust job. Update `README.md` to cover installation, commands, storage, and stdio MCP. Describe the loss of the S3 backend, focus, lessons, and terminal acknowledgement. Point [scaffold links in the spec](../docs/SPEC.md#9-reference-mapping) at the baseline revision when removing their live paths.

**Blocked by:** [08 (Expose the pass-one MCP tools over stdio)](08-relay-mcp-stdio.md)

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#6-typescript-cutover)

- [ ] The pass-one suite passes on the cutover commit, including the soak and stdio smoke test.
- [ ] The tracked TypeScript and Bun paths are gone. CI builds, checks, and tests using Cargo alone.
- [ ] The README describes the Rust binary, `RELAY_ROOT`, `relay mcp`, and the features dropped at cutover.

## Verification

| Acceptance criterion | CI command and test |
| --- | --- |
| The pass-one suite passes on the cutover commit, including the soak and stdio smoke test. | In CI job `rust`, `cargo test --workspace --locked` runs the full suite, including `twenty_agent_soak_delivers_all_messages_and_fences_claims` and `stdio_initializes_lists_tools_sends_and_claims`. |
| The tracked TypeScript and Bun paths are gone. CI builds, checks, and tests using Cargo alone. | Run `git ls-files -- cli core mcp tests package.json bun.lock tsconfig.json` from the repository root and check for empty output. Inspect `.gitignore` and the CI workflow. The `rust` job runs `cargo build --workspace --locked`, `cargo check --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked`. |
| The README describes the Rust binary, `RELAY_ROOT`, `relay mcp`, and the features dropped at cutover. | In the `rust` job, `cargo test --workspace --locked` runs `cli_send_inbox_thread_and_reply_round_trip` and `stdio_initializes_lists_tools_sends_and_claims`. Run the README's commands from the built binary and verify the storage and removal notes against the cutover diff. |
