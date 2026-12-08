# 12 Add pod storage and local bootstrap

**What to build:** Give each pod an isolated namespace under the existing Relay root. Store one owner and the worker roster in a single conditional record. Expose local `relay --agent ID pod create POD` and owner-only `relay --agent ID --pod POD pod show`. Prepare scoped access to the existing thread, inbox, UUID, and lease storage for ticket 11.

**Blocked by:** [10 (Streamable HTTP)](10-mcp-streamable-http.md)

**Status:** ready-for-agent

**Spec:** [Pods and roles](../docs/SPEC.md#11-pods-and-roles)

- [ ] Validate pod and agent IDs and the roster record. Reject malformed records, a pod ID that disagrees with its key, and a roster that places the owner among the workers.
- [ ] The pinned local CLI creates a pod with itself as sole owner. Exactly one concurrent create wins. A failed create preserves the winner's record. Only the pinned owner can inspect it at this stage.
- [ ] Scoped keys isolate pod records, threads, inboxes, claims, and UUID bindings from other pods and ordinary operations. Initialization and scoped access use the existing root lock and key rules.
- [ ] Until ticket 11 enforces member permissions, only bootstrap and owner inspection are exposed. CLI, stdio, and HTTP deny attempts to route ordinary message and claim operations into a pod.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Roster and identifiers are validated. | Unit | `cargo test --workspace --locked --lib` runs `pod_record_validates_roster_and_identifiers` and `pod_record_must_match_key`. |
| Bootstrap pins the owner, preserves the winner, and gates inspection. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_create_and_show_require_pinned_owner` and `pod_concurrent_create_preserves_winner`. |
| Scoped keys isolate records and use local storage rules. | Integration | `cargo test --workspace --locked --test integration` runs `pod_storage_isolates_scopes` and `pod_storage_rejects_unsafe_paths` with real storage. |
| Only bootstrap and owner inspection are exposed while ordinary operations remain available. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `unscoped_operations_cannot_reach_pod_data` across CLI, stdio, and HTTP and exercises an ordinary thread with the same ID. Review the CLI help and MCP tool list for the ticket 12 surface. |
