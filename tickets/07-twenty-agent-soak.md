# 07 Run the 20-agent soak and review checklist coverage

**What to build:** Run one Rust integration soak in the `rust` CI job against a shared temporary local root. Drive 20 agents through two sends each, 20 replies, and 10 handoffs. Review storage, schema, command, and lease coverage against the spec and the [historical scaffold tests](../docs/SPEC.md#9-reference-mapping). Ticket 08 covers MCP.

**Blocked by:** [06 (Expose the pass-one commands in the relay binary)](06-relay-cli.md)

**Status:** done

**Spec:** [Relay Rust CLI](../docs/SPEC.md#5-native-rust-behaviour-checklist)

- [x] The workload commits all 70 distinct messages with no lost writes, sequence gaps, or missing inbox entries.
- [x] The same soak proves one claim winner at epoch 1, renew without a bump, takeover at epoch 2 after expiry and after release, and rejection of a stale-epoch or wrong-holder write.
- [x] The implementation PR links each in-scope schema, storage, messaging, and lease rule to a passing named Rust test, including any gaps closed by this ticket.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The workload commits all 70 distinct messages with no lost writes, sequence gaps, or missing inbox entries. | Integration | `cargo test --workspace --locked --test integration` runs `twenty_agent_soak_delivers_all_messages_and_fences_claims` and checks the thread logs and recipient inboxes against the workload. |
| The same soak proves one claim winner at epoch 1, renew without a bump, takeover at epoch 2 after expiry and after release, and rejection of a stale-epoch or wrong-holder write. | Integration | `cargo test --workspace --locked --test integration` runs `twenty_agent_soak_delivers_all_messages_and_fences_claims` and checks the observed epochs, contention, and fenced-write outcomes. |
| The implementation PR links each in-scope schema, storage, messaging, and lease rule to a passing named Rust test, including any gaps closed by this ticket. | Unit, Integration, Functional | Use the named tests from tickets 02–06 and run each layer's commands from the [Verification guide](README.md#verification), including `cargo test --workspace --locked --test integration` for the soak. Review the Checklist coverage table in [PR #12](https://github.com/jordantaylor-eliza/Relay/pull/12) against the spec's §5 and §9. |
