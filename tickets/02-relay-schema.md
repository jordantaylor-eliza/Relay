# 02 Define and validate the Rust schema

**What to build:** Implement `Message`, `Lease`, `InboxEntry`, and `ThreadMeta` with serde and `serde_json`. Specify the full pass-one union and record fields in this PR. Create Rust JSON fixtures for the new records and document the format and validation decisions.

**Blocked by:** [01 (Create the Cargo workspace and Rust CI job)](01-cargo-workspace-and-rust-ci.md)

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#4-schema-and-on-disk-format)

- [ ] Valid examples for each in-scope message kind and record parse and round-trip, with a single lease object for inbox claim state.
- [ ] A handoff missing its stream or recipients fails. Steer, status, and done fail without a stream.
- [ ] Unknown fields fail validation.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Valid examples for each in-scope message kind and record parse and round-trip, with a single lease object for inbox claim state. | Integration, Unit | `cargo test --workspace --locked --test integration` runs `valid_examples_round_trip`. `cargo test --workspace --locked --lib` runs `inbox_claim_state_is_lease_only`. |
| A handoff missing its stream or recipients fails. Steer, status, and done fail without a stream. | Unit, Integration | `cargo test --workspace --locked --lib` runs `handoff_requires_stream_and_recipient` and `stream_events_require_stream`. `cargo test --workspace --locked --test integration` runs `invalid_handoff_fixtures_are_rejected`. |
| Unknown fields fail validation. | Unit | `cargo test --workspace --locked --lib` runs `unknown_fields_are_rejected`. |
