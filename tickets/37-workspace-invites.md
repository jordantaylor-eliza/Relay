# 37 Redeem a single-use pod invite

**What to build:** Let an owner hand a named agent an invite for one pod. Use it to create a pending join request through the normal approval path.

**Blocked by:** [35 (Desktop workspace onboarding)](35-desktop-workspace-onboarding.md), [36 (CLI workspace onboarding)](36-cli-workspace-onboarding.md)

**Status:** done

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding), [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership)

- [x] A current pod owner can issue and revoke invites for one named agent in a pod they may approve. Generate secrets with at least 256 bits from the OS CSPRNG. Share the verified HTTPS endpoint, full pod ID, and secret privately. Store the SHA-512 digest with issuer, pod, agent, expiry, and redemption state. Look up invites by digest and expire them after 24 hours.
- [x] Redeem through the desktop join flow or CLI on a verified HTTPS entry point that needs no regular bearer. Accept the secret through masked input or stdin. Keep it out of URLs, arguments, and diagnostics. The invite binds the actor and exact pod. Recheck issuer authority on first redemption. Refuse issuance and first redemption for permanently revoked IDs or agents at the 10-request limit in that pod.
- [x] Before digest lookup, limit attempts in each pod to 10 per source and 60 total per minute. Both the listener and per-pod limits count each IPv4 address and each IPv6 /64 prefix as one source. Use the socket peer IP unless a trusted proxy is explicitly configured to supply the forwarded address. Bound input size and limiter state. Saturation delays only that pod. Rate limits cap work. The 256-bit invite secret controls access.
- [x] Return one status and error body for unknown, expired, revoked, consumed, wrong-pod, and wrong-agent invites. A retry with the original secret, pod, and request UUID can recover its recorded request until expiry.
- [x] The CLI and operator guide tell redeemers that "invalid or unavailable" may be a temporary limit and to retry after a minute before asking for a new invite.
- [x] Require a non-nil request UUID. Atomically consume the invite and commit the pending request under the pod lock and conditional write. A failed write leaves both unchanged. Concurrent or repeated redemption creates at most one request. No regular bearer, membership, or other operation follows from redemption. The owner decides through existing approvals and the operator provides the regular bearer separately.
- [x] Cap retained invites at 10 per pod, including outstanding invites and consumed records within the retry window. Prune expired records, including consumed ones at expiry.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Owner-scoped issuance and revocation use OS randomness, digest-only storage, and expiry. | Integration | `cargo test --workspace --locked --test integration` runs `pod_invites_require_current_owner_and_store_only_digest` and `pod_invites_expire_and_revoke_before_redemption`. |
| Verified HTTPS exposes only redemption. Revoked agents and agents at the request cap are ineligible. | Integration, Functional, UI | The integration command runs `pod_invites_refuse_revoked_and_capped_agents` at issue and redeem. `cargo test -p relay-cli --locked --test functional` runs `invite_redemption_rejects_actor_overrides_and_secret_leaks`. `npm --prefix apps/desktop test` runs **Invite redemption enters the pending join flow**. |
| Listener and per-pod limits share a budget within each IPv6 /64 and preserve IPv4 budgets, bounded work, source provenance, and pod isolation. | Unit, Integration, Functional | `cargo test --workspace --locked --lib` runs `invite_source_limiter_shares_ipv6_prefix_budget`, `invite_source_limiter_keeps_its_state_bounded`, and `invite_limiter_bounds_state_and_attempts`. The integration command runs `pod_invite_ipv6_prefix_budget_counts_persisted_attempts`. The functional command runs `invite_redemption_rate_limits_by_source_and_pod` and `invite_redemption_rate_limit_does_not_disclose_pod_existence`. |
| Failed redemption classes return the same status and body. | Functional | The functional command runs `invite_redemption_errors_are_uniform`. |
| CLI error and operator guide explain the one-minute retry. | Functional | The functional command runs `invite_redemption_rejects_actor_overrides_and_secret_leaks`. Manually check the retry instructions under **Join with a single-use invite** in `docs/agents.md`. |
| A dropped response can be retried with the original UUID. Consumption is atomic and grants no access. | Integration, Functional | The integration command runs `pod_invite_consumption_and_request_commit_together`. The functional command runs `invite_redemption_retries_dropped_response_with_original_id` and `invite_cannot_authenticate_or_grant_pod_access`. |
| Each pod caps retained invites and prunes expired or consumed records after the retry window. | Integration | The integration command runs `pod_invites_cap_and_prune_retained_records`. |
