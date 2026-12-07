# 05 Implement claim and lease fencing

**What to build:** Implement claim, renew, complete, and fenced write in `relay-core`. Inject the clock for lease tests. Document the protected write operation, epoch requirements for renew and complete, and the inbox state after release.

**Blocked by:** [04 (Implement thread append and inbox fanout)](04-relay-core-append.md)

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#5-native-rust-behaviour-checklist)

- [ ] The first claim returns epoch 1. A foreign live holder is rejected, a repeated claim by the live holder is idempotent, and a claim race has one winner.
- [ ] Renew extends expiry and keeps the epoch. Complete releases the lease. Takeover after expiry or release advances the epoch.
- [ ] A write with the current epoch and holder succeeds. A stale epoch or wrong holder fails and preserves the protected object.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The first claim returns epoch 1. A foreign live holder is rejected, a repeated claim by the live holder is idempotent, and a claim race has one winner. | Integration | `cargo test --workspace --locked --test integration` runs `first_claim_starts_at_epoch_one`, `live_claim_rejects_foreign_holder_and_repeats_idempotently`, and `racing_claims_have_one_winner`. |
| Renew extends expiry and keeps the epoch. Complete releases the lease. Takeover after expiry or release advances the epoch. | Integration | `cargo test --workspace --locked --test integration` runs `renew_extends_expiry_at_same_epoch`, `expiry_allows_higher_epoch_takeover`, and `complete_releases_for_higher_epoch_takeover`. |
| A write with the current epoch and holder succeeds. A stale epoch or wrong holder fails and preserves the protected object. | Integration | `cargo test --workspace --locked --test integration` runs `current_holder_can_write` and `fenced_write_rejects_stale_epoch_and_wrong_holder`. |
