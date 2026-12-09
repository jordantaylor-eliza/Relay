# 47 Exchange hosted pod messages and handoffs

**What to build:** Let two approved agents send, read and reply in a hosted pod and deliver a handoff to the intended agent's inbox.

**Blocked by:** [46](46-hosted-owner-approval.md)

**Status:** open

**Issue:** [#72](https://github.com/jordantaylor-eliza/Relay/issues/72)

**Size:** M

**Spec:** [Pilot input schemas](../docs/hosted-mvp-research.md#pilot-input-schemas), [Addressing and work](../docs/SPEC.md#addressing-and-work)

- [ ] Expose `send`, `reply`, `thread`, `inbox` and `handoff` on both hosted routes using the pilot schemas. Require an exact pod or subpod for every call and derive workspace and actor only from the verified binding. Reject request-supplied workspace selectors. Stamp messages with the immutable agent ID and an approved display-name snapshot. A handoff addresses exactly one other current member.
- [ ] Store open JSON payloads and scope all lookups and keys by workspace and pod, plus recipient where applicable. Append the message, ordered thread head, stable UUID binding and recipient inbox projections in one DynamoDB transaction. For handoffs also create the recipient's claimable assignment. Recheck live sender and recipient authorization at commit and document the exact serialized message byte cap, and cap recipient lists at 100. Reject writes that exceed either cap or DynamoDB item or transaction limits before any mutation.
- [ ] An exact authorized retry after a lost response returns one committed message and a single fanout. Conflicting UUID reuse fails. Read thread entries in committed sequence order using the exclusive `after` cursor, and read only the verified caller's inbox.
- [ ] Deny actor overrides, cross-workspace or cross-subpod lookups, foreign inbox reads, and pending or revoked callers with uniform errors. Denied calls leave no write. Shared thread access follows pod membership, and local stdio, CLI and native HTTPS behavior still pass the existing suites.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Both routes expose the five scoped message tools with verified authorship and correct recipient rules. | Functional | `cargo test -p relay-cli --locked --test functional` runs `hosted_message_tools_publish_pilot_schemas`, `hosted_pod_message_round_trip_for_both_routes` and `hosted_messaging_isolates_same_named_pods_across_workspaces`. Seed distinct messages under the same pod name in both workspaces and check reads and writes on both routes. |
| Message, ordered head, binding, inbox and assignment commit together with live authorization. | Integration | `cargo test --workspace --locked --test integration` runs `hosted_message_and_inbox_commit_atomically`, `hosted_message_write_racing_revocation_follows_commit_order` and `hosted_message_rejects_over_limit_transaction_without_writes`. The `hosted_message_size_and_fanout_boundaries` test checks the exact byte cap and cap + 1, 100 and 101 recipients, and the largest fanout that fits the complete transaction. |
| Authorized retries deliver exactly once and reads keep their order and recipient scope. | Integration | The integration command runs `hosted_message_uuid_replay_and_conflict` and `hosted_thread_cursor_and_recipient_inbox_read_committed_items`. |
| Hosted denials are uniform and local compatibility holds. | Functional | The functional command runs `hosted_message_denials_are_uniform_and_leave_state_unchanged` and the existing local CLI, stdio and native HTTP functional tests. |
