# 09 Document and verify pass-one usage

**What to build:** Update `README.md` with Rust installation, CLI usage, local storage configuration, and stdio MCP setup. Document the pass-one scope and run the final Cargo checks.

**Blocked by:** [08 (Expose the pass-one MCP tools over stdio)](08-relay-mcp-stdio.md)

**Status:** done

**Spec:** [Relay Rust CLI](../docs/SPEC.md#6-pass-one-usage-and-verification)

- [x] Rust CI passes formatting, check, Clippy, and the pass-one suite, including the soak and stdio smoke test.
- [x] The README covers installation, working CLI examples, `RELAY_ROOT`, `relay mcp`, and the pass-one scope.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Rust CI passes formatting, check, Clippy, and the pass-one suite, including the soak and stdio smoke test. | Unit, Integration, Functional | The `rust` job runs `cargo fmt --all --check`, `cargo check --workspace --locked`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and all three layers' commands from the [Verification guide](README.md#verification). The **Integration tests** step runs `twenty_agent_soak_delivers_all_messages_and_fences_claims`, and the **Functional tests** step runs `stdio_initializes_lists_tools_sends_and_claims`. |
| The README covers installation, working CLI examples, `RELAY_ROOT`, `relay mcp`, and the pass-one scope. | Functional | In the `rust` job, `cargo test -p relay-cli --locked --test functional` runs `cli_send_inbox_thread_and_reply_round_trip` and `stdio_initializes_lists_tools_sends_and_claims`. Follow the README to build and run the binary, exercise the documented commands with a temporary root, and check the scope against the spec. |
