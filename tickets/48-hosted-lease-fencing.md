# 48 Claim and complete hosted handoffs with lease fencing

**What to build:** Let a recipient claim its hosted handoff, renew the lease, record a result and complete the work through the `claim` tool.

**Blocked by:** [47](47-hosted-pod-messaging.md)

**Status:** open

**Issue:** [#73](https://github.com/jordantaylor-eliza/Relay/issues/73)

**Size:** M

**Spec:** [Pilot input schemas](../docs/hosted-mvp-research.md#pilot-input-schemas), [Lease behavior](../docs/SPEC.md#5-native-rust-behaviour-checklist), [Data research](../docs/hosted-mvp-research.md#e-nosql-backends)

- [ ] Add `claim` with the researched `claim`, `renew`, `write` and `complete` action schemas on both routes. Scope work to the caller's assigned handoff and exact pod. Use the Fargate task clock as the time source and one task for the pilot. Use bounded TTLs and sample time again on retries. The first claim sets epoch 1, a live same-holder retry outside the expiry margin returns the existing lease, and reacquisition after expiry or completion advances the epoch.
- [ ] Fence writes, renewal and completion by verified holder, current authorization and expected epoch. Use a one-second skew margin. Stop holder operations when `now + margin >= expiry` and permit expiry takeover only when `now - margin >= expiry`. Use DynamoDB conditions and `TransactWriteItems` where checks and mutations span items. Renewal keeps the epoch. Completion releases the lease and preserves the epoch and result.
- [ ] Under conflicting requests, ambiguous responses and revocation races, re-read current authorized state before retrying and keep the resulting state consistent. A stale or foreign epoch, expired lease, revoked actor, failed check or database error cannot commit a result or extend the lease. Keep errors uniform across inaccessible scopes and assignments.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The hosted claim schema and recipient lease lifecycle work over MCP. | Functional, Integration | `cargo test -p relay-cli --locked --test functional` runs `hosted_claim_tool_runs_all_actions_for_recipient`. `cargo test --workspace --locked --test integration` runs `hosted_claim_retry_expiry_and_reacquire_follow_epoch_contract`. |
| A conditional transaction fences renew, write and complete, with no partial result or epoch regression. | Integration | The integration command runs `hosted_lease_mutations_require_live_holder_epoch_and_membership`, `hosted_complete_preserves_result_and_epoch` and `hosted_lease_expiry_fences_two_clocks_at_skew_margin`. Drive two clocks one second apart and check holder and takeover boundaries without an overlap. |
| Concurrent claim, retry and revocation behavior is atomic and fail closed. | Integration, Functional, — | The integration command runs `hosted_concurrent_claim_and_revocation_follow_commit_order` and `hosted_lease_retry_resolves_ambiguous_commit`. The functional command runs `hosted_lease_denials_are_uniform`. Manual **DynamoDB concurrency check** repeats the claim contention and revocation scenarios against the deployed table. |
