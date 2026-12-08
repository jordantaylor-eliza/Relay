# 11 Enforce pod roles and route work

**What to build:** Expose pod-scoped work through the CLI and the shared MCP tool path for stdio and Streamable HTTP. Use the permissions table in the spec to let a pod owner grant or revoke workers, steer a stream, and broadcast a handoff. Let current members collaborate, hand off to one other member, and use claims on their own inbox. Check pod permissions in the core with the actor supplied by the entry point.

**Blocked by:** [12 (Pod storage and local bootstrap)](12-pod-storage.md)

**Status:** in-progress

**Spec:** [Pods and roles](../docs/SPEC.md#11-pods-and-roles)

**Owner decision.** The parent owner is also an owner in every subpod,
with read, steer, broadcast, and roster management access. Subpod roles
confer no access to the parent or siblings. Workers need a separate grant
for each subpod. Subpods are optional and generic. Pod members can read the
shared thread and only their own inbox.

## Defaults for owner approval

- Use `relay --pod POD pod show|grant|revoke` and MCP `pod_show`,
  `pod_grant`, and `pod_revoke`. Grant and revoke take a target agent ID.
  Pod creation stays available through the host CLI.
- Use `--pod POD` for CLI work and a `pod` argument on each MCP call.
  An explicit thread must match the selected pod. Both interfaces default a
  pod claim or inbox read to the authenticated actor.
- Use `steer` and `handoff --all` in the CLI, and `steer` and
  `handoff` with `all: true` in MCP.
- Unauthorized pod operations return `pod access denied`. Missing pins,
  conflicting identity or thread arguments, invalid recipients, and UUID
  conflicts get specific errors. Roster reads list immediate subpod IDs.
- Workers leave a pod through an owner revocation. Revoked agent IDs
  remain recorded and require a fresh ID to return.

- [ ] Require a trusted CLI or stdio pin, or the existing HTTP token mapping, for every exposed pod operation. Reject spoofed actor, thread, and inbox arguments. Outsiders and revoked workers cannot access the pod even with a valid token. Ordinary reads and writes retain their pass-one behavior.
- [ ] Owners can show, grant, and revoke worker membership. The owner is fixed and revoked IDs stay revoked. A worker cannot change membership or affect another pod. A new worker can read the thread history and receives future messages addressed to them.
- [ ] Current members can send and reply within the pod and hand off a stream to one other member. Both roles can read their own inbox and use claim, renew, write, and complete there. Existing lease epoch rules apply.
- [ ] Only the owner can steer and broadcast handoffs. Relay computes recipients from the roster, excludes the sender, and appends one stream message with one inbox entry per recipient. Reject an empty broadcast and an explicit recipient list on a broadcast.
- [ ] Retrying a committed request preserves its sequence and original recipients and repairs fanout only for still-active recipients. Reject changes to a UUID-bound request and to the expanded recipients of an uncommitted reservation. Replay of a denied request cannot restore access.
- [ ] Roster changes and protected reads and writes share a commit order. If revocation wins, a removed agent cannot use a previously issued epoch or commit a pending append or retry. Denied calls leave all protected state intact.
- [ ] Document and exercise the one-Mac workflow with an owner and two workers. Explain when a local pin is trustworthy and how to use isolated loopback HTTP when agent processes can run arbitrary commands.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Each entry point pins the actor and rejects scope and identity substitution. Requests without a selector reach only pass-one data. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_cli_and_stdio_require_pins` and `pod_http_token_enforces_actor_and_scope`. Exercise unpinned, mismatched, outsider, and revoked identities, and probe older entry points without a pod selector. |
| The owner manages the worker roster, which grants history access within one pod. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `pod_roster_enforces_owner_and_membership_lifecycle`. `cargo test -p relay-cli --locked --test functional` runs `pod_owner_manages_workers_over_mcp`. |
| Both roles can collaborate and act on their own leased work. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_members_reply_handoff_and_fence_own_claims` with both roles, a wrong recipient, and a stale epoch. |
| Only the owner broadcasts. Recipients and stream content are derived and validated. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `pod_broadcast_commits_once_to_current_members`. `cargo test -p relay-cli --locked --test functional` runs `pod_worker_cannot_broadcast_or_steer` across CLI and MCP. |
| Retries use the original request and respect roster changes. | Integration | `cargo test --workspace --locked --test integration` runs `pod_broadcast_retry_repairs_original_active_recipients` and `pod_uncommitted_retry_conflicts_after_recipient_change`, with interruptions after UUID reservation and after log commit. |
| Revoke orders against reads, appends, retries, and existing leases. Denied operations leave storage unchanged. | Integration | `cargo test --workspace --locked --test integration` runs `pod_revoke_orders_with_reads_and_message_commit` and `pod_revoke_fences_claims_and_retries`. Force both race orders and check persisted state. |
| One-Mac usage and the local trust boundary are documented and exercised. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `pod_three_local_agents_share_one_root`. Run the README's **Work in a pod on one Mac** walkthrough and review its trust boundary against the spec. |
