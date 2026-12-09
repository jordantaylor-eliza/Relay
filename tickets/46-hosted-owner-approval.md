# 46 Approve and revoke hosted pod membership as a human owner

**What to build:** Give a Cognito-authenticated human owner a minimal browser queue to review and decide hosted join requests and revoke membership.

**Blocked by:** [45](45-hosted-bot-join-request.md)

**Status:** open

**Issue:** [#71](https://github.com/jordantaylor-eliza/Relay/issues/71)

**Size:** M

**Spec:** [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership), [Hosted architecture](../docs/adr/0001-hosted-mcp-first.md)

- [ ] Serve a minimal owner-only queue on the same host with a separate Cognito browser client. Use server-side session expiry and logout, CSRF protection and a `__Host-` session cookie with `Secure`, `HttpOnly`, `SameSite=Strict`, `Path=/` and no `Domain`. Set a strict CSP including `frame-ancestors 'none'` and send `X-Frame-Options: DENY`. Authorize each page and action against the verified browser identity and a fresh owner record. Show the verified requester ID beside the proposed name and role. Allow a human owner to approve, deny and revoke one agent at a time.
- [ ] Preserve the approval matrix. A fixed parent owner may approve or deny in the parent and each child and appoint or revoke delegated subpod owners. A delegated owner may approve workers or deny in its own child and cannot confer access to the parent, siblings or other owners. Use `worker` as the default, and keep permanently revoked IDs ineligible for rejoin in the affected scope.
- [ ] Use a DynamoDB transaction to recheck live deciding authority and pending state, then commit the approval audit and membership together. Record deciding actor, granted role and server time. A failed commit leaves both unchanged. Exact authorized retries return the recorded outcome, and conflicting decisions or access lost during review fail with uniform errors.
- [ ] Revoke on the next operation with no wait for OAuth token expiry. Recheck the live credential binding and membership for both agent routes. Distinguish pod membership revocation from operator credential revocation. Deny new pod reads and writes after membership revocation, including with existing leases.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| A Cognito owner can safely review and decide from the browser. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `hosted_owner_queue_rejects_non_owner_sessions_and_csrf`, `hosted_owner_queue_sets_anti_framing_headers_and_strict_csp` and `hosted_owner_session_cookie_expiry_and_logout`. Manual **Hosted owner review** signs in, inspects a verified requester, then approves, denies and revokes using the queue. Remove a delegate’s authority after page load and confirm a queued decision fails. |
| Approval and revocation follow parent and child scope and role rules. | Integration | `cargo test --workspace --locked --test integration` runs `hosted_parent_and_delegated_owner_approval_matrix` and `hosted_revoked_identity_cannot_rejoin_same_pod`. |
| Authority, audit and membership remain consistent during retries, failed writes and races. | Integration | The integration command runs `hosted_approval_audit_and_membership_commit_atomically` and `hosted_approval_replay_and_authority_race`. |
| Current credentials cannot retain revoked pod access. | Functional | The functional command runs `hosted_membership_revocation_applies_to_both_agent_routes` against `pod_list` and join requests. Tickets [47](47-hosted-pod-messaging.md) and [48](48-hosted-lease-fencing.md) extend it to messages and active leases. |
