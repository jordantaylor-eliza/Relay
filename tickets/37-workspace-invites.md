# 37 Redeem a single-use pod invite

**What to build:** Let an owner hand a named agent an invite for one pod. Use it to create a pending join request through the normal approval path.

**Blocked by:** [35 (Desktop workspace onboarding)](35-desktop-workspace-onboarding.md), [36 (CLI workspace onboarding)](36-cli-workspace-onboarding.md)

**Status:** ready-for-agent

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding), [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership)

- [ ] A current pod owner can issue and revoke an invite for one intended agent in a pod they may approve. Provide the verified HTTPS endpoint, full pod ID, and one random secret for private handoff. Store only its SHA-512 digest with the issuer, target, intended agent, expiry, and redemption state. Expire unused invites after 24 hours. Recheck the issuer's owner authority for unused invites on redemption.
- [ ] Redeem through the desktop join flow or CLI over verified HTTPS. Take the secret through masked input or stdin and keep it out of URLs, arguments, and diagnostics. The invite token binds the requester and exact scope. The redemption entry point accepts that token only for this use and rejects actor overrides, scope changes, revoked or expired invites, and replays.
- [ ] Consume the invite and create the pending request in one commit under the existing pod lock and conditional write. Concurrent redeems yield at most one request. An unsuccessful write leaves the invite and request unchanged. Consumption grants no regular bearer, membership, or access to other operations. The pod owner decides through the existing approval rules. After approval the host operator provides the normal credential separately.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Invite issuance and revocation check owner scope and persist only a digest, with expiry. | Integration | `cargo test --workspace --locked --test integration` runs `pod_invites_require_current_owner_and_store_only_digest` and `pod_invites_expire_and_revoke_before_redemption`. |
| CLI and desktop redeem the bound invite over verified HTTPS without exposing or reusing it. | Functional, UI | `cargo test -p relay-cli --locked --test functional` runs `invite_redemption_rejects_scope_overrides_replay_and_secret_leaks`. `npm --prefix apps/desktop test` runs **Invite redemption enters the pending join flow**. |
| Invite consumption is atomic and yields only a pending request subject to ordinary approval. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `pod_invite_consumption_and_request_commit_together`. `cargo test -p relay-cli --locked --test functional` runs `invite_cannot_authenticate_or_grant_pod_access`. |
