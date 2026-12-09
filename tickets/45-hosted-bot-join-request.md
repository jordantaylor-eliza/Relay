# 45 Enroll a headless agent and request a pod join

**What to build:** Give an Orca bot its own revocable Relay credential and let both authenticated agent types submit and replay their own pending requests.

**Blocked by:** [44](44-hosted-cognito-sign-in.md)

**Status:** open

**Issue:** [#70](https://github.com/jordantaylor-eliza/Relay/issues/70)

**Size:** M

**Spec:** [Pilot input schemas](../docs/hosted-mvp-research.md#pilot-input-schemas), [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership)
- [ ] Use a trusted operator path to issue one Relay bearer per headless agent from at least 256 bits of OS randomness. Deliver it once via a private channel, store only its SHA-512 digest and a revocable binding to one immutable workspace and agent ID. Enforce expiry, record last-used time after authentication, and document issuing a replacement, updating the bot and revoking the old bearer. Keep secrets out of URLs, config examples and diagnostics.
- [ ] Add `/mcp/headless` on the same HTTPS hostname for opaque Relay bearers. Reject cross-use of credential types between routes. Resolve the bearer on each request and ignore asserted identity headers. Use the workspace from the verified binding for all operations. Reject request-supplied workspace selectors. Confirm the actual Orca bot can send its own Bearer header without sharing it with another bot or session.
- [ ] Expose `pod_join_request` on both routes with the researched schema. Bind the exact pod and non-nil request UUID to the verified caller. Treat proposed display name and requested role as labels and hints. Keep one pending request per agent per pod, replay the original request state, preserve existing denial/withdrawal caps, and apply uniform errors to unauthorized scopes and foreign requests. Pending callers see their own identity and current memberships via `pod_list` but gain no access to the requested pod.
- [ ] Use the ALB's pre-auth IP limit from [43](43-hosted-https-endpoint.md) and throttle both MCP routes by verified workspace and identity after authentication. Missing, malformed, unknown, expired and revoked bearers return the same 401 status and body without revealing whether a digest exists. Invalid credentials cause no table writes.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Digest-only credentials have one actor, expiry, last-used tracking and a rotation procedure. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `hosted_bot_credentials_store_only_digest_and_bind_one_actor`. `cargo test -p relay-cli --locked --test functional` runs `hosted_bot_expiry_rotation_and_last_used`. Review the operator rotation procedure. |
| The routes derive workspace and actor from the correct credential type. | Functional, — | The functional command runs `hosted_mcp_routes_reject_cross_used_credentials_and_asserted_identity` and `hosted_bearer_binding_isolates_same_named_pods_across_workspaces`. Manual **Orca credential isolation check** calls `pod_list` from the chosen bot and confirms a second bot or session lacks its credential. |
| Join requests are scoped, idempotent and confer no membership. | Integration, Functional | The integration command runs `hosted_join_request_replays_and_enforces_request_limits`. The functional command runs `hosted_pending_agent_cannot_override_identity_or_access_pod`. |
| Unauthenticated floods are limited with zero writes, and authenticated actors have separate quotas. | Functional, — | The functional command runs `hosted_headless_401_does_not_disclose_digest_existence` and `hosted_mcp_throttles_verified_identities_independently`. Rerun the **WAF pre-auth rate check** against both deployed routes and confirm zero table writes. |
