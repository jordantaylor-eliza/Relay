# 25 Store pod join requests and enforce approval scope

**What to build:** Add the join request lifecycle to `relay-core`. Store request state and its audit trail in the target pod's conditional record so approval and membership commit together. Extend the child roster with delegated owners while retaining the immutable parent owner.

**Blocked by:** [11 (Pod roles and work routing)](11-pod-roles.md), [12 (Pod storage and local bootstrap)](12-pod-storage.md)

**Status:** done

**Spec:** [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership), [Storage and commit order](../docs/SPEC.md#storage-and-commit-order)

- [x] An authenticated non-member can request a known pod or subpod for itself. A pending request confers no discovery, roster, thread, inbox, or work access. Unknown pods and permanently revoked IDs fail closed. Only the requester can withdraw a pending request.
- [x] The immutable parent owner can approve or deny in the parent and all children. An active delegated owner can approve or deny only in their own child. Approval grants `worker` by default. Only the parent owner can grant `subpod_owner`, only by approving an eligible non-member in that child. The delegated role carries owner rights within that child and grants no access to the parent or siblings.
- [x] The parent owner alone can permanently revoke a delegated owner. Current authorization is checked even on retries. An owner revocation takes effect for the next ordered read or write and does not unwind earlier approvals. Existing direct worker grants and revocations remain available. A direct grant for an agent with a pending request returns a conflict so an owner must resolve that request explicitly.
- [x] A repeated submission with the same request UUID and requester returns the recorded request, including terminal state. Allow one pending request per requester per pod. A second UUID while pending returns a conflict and the existing request ID to that requester. An eligible requester can submit a fresh, non-nil UUID after denial or withdrawal, up to ten requests per pod. Reject excess submissions without changing the record. A stale, mismatched, or conflicting decision cannot change membership. An exact retry by the same still-authorized decision maker returns the original outcome.
- [x] Record the pod, request UUID, requester, server timestamps, terminal actor and outcome, approved role, and optional denial reason. Only scoped current owners and the requester can read the request. Separate request projections from roster views and member discovery. Return audit pages with at most 100 records, with stable paging and no cross-scope cursor or actor substitution.
- [x] Legacy records load with no delegated owners or requests. Validate both the parent relationship and the request and roster invariants before use. Order approval, denial, withdrawal, direct grants, and revocation under the existing root lock. Commit transitions with an etag check. A failed write leaves both membership and request state intact, and concurrent requests or decisions produce one winner and one audit outcome.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Pending access is fenced, invalid targets fail closed, and only the requester can withdraw. | Integration | `cargo test --workspace --locked --test integration` runs `pod_join_pending_confers_no_access` and `pod_join_withdrawal_is_requester_only`. |
| The parent and delegated owner have the specified scope and role choices. | Integration | `cargo test --workspace --locked --test integration` runs `pod_join_approval_enforces_owner_scope_and_granted_role`, including work and discovery for a child-only owner. |
| Revocation fences owners, and direct worker management respects pending requests. | Integration | `cargo test --workspace --locked --test integration` runs `pod_join_revoked_owner_cannot_decide_or_replay` and `pod_direct_grant_conflicts_with_pending_join`. |
| Duplicate submissions and stale decisions follow the UUID and state rules. Excess submissions and nil UUIDs leave the record intact. | Integration | `cargo test --workspace --locked --test integration` runs `pod_join_request_and_decision_retries_are_idempotent` and `pod_join_limits_submissions_without_changing_record`. |
| Audit records are complete, private, and paged. | Unit, Integration | `cargo test --workspace --locked --lib` runs `pod_join_denial_reason_validates_text`. `cargo test --workspace --locked --test integration` runs `pod_join_audit_projects_only_authorized_records`. |
| Legacy records load, invalid state fails closed, and competing writes and failed etag writes commit atomically. | Unit, Integration | `cargo test --workspace --locked --lib` runs `pod_record_accepts_legacy_and_rejects_invalid_join_state`. `cargo test --workspace --locked --test integration` runs `pod_join_decisions_and_revocation_share_commit_order` and `pod_join_conditional_write_cannot_publish_partial_approval`. |
