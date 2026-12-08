# 12 Add pod storage and local bootstrap

**What to build:** Give each pod and optional subpod an isolated namespace under the existing Relay root. Store one owner, the worker roster, and an optional descriptive purpose in a single conditional record. Expose local `relay --agent ID pod create POD [--purpose TEXT]` and owner-only `relay --agent ID --pod POD pod show`. Prepare scoped access to the existing thread, inbox, UUID, and lease storage for ticket 11.

**Blocked by:** [10 (Streamable HTTP)](10-mcp-streamable-http.md)

**Status:** in-progress

**Spec:** [Pods and roles](../docs/SPEC.md#11-pods-and-roles)

- [ ] Validate pod and agent IDs and the roster record. Reject malformed records, a pod ID that disagrees with its key, and a roster that places the owner among the workers.
- [ ] The pinned local CLI creates a pod with itself as sole owner. Exactly one concurrent create wins. A failed create preserves the winner's record. Only the pinned owner can inspect it at this stage.
- [ ] Scoped keys isolate pod records, threads, inboxes, claims, and UUID bindings from other pods and ordinary operations. Initialization and scoped access use the existing root lock and key rules.
- [ ] Until ticket 11 enforces member permissions, only bootstrap and owner inspection are exposed. CLI, stdio, and HTTP deny attempts to route ordinary message and claim operations into a pod.
- [ ] A subpod uses `PARENT/CHILD` with two levels at most. Only the existing parent's owner can create it. Names are unique per parent, concurrent creates have one winner, and parent inspection lists immediate subpods.
- [ ] Parent pods, siblings, and ordinary operations have independent threads, rosters, inboxes, claims, and UUID bindings. Malformed or inconsistent subpod records fail closed.
- [ ] A pod or subpod can store a descriptive purpose at creation and show it to its owner. Purpose is optional, contains 1–256 UTF-8 bytes including a non-whitespace character, and rejects control characters. Lane and outcome names follow the same identifier rules and require no type.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Roster and identifiers are validated. | Unit | `cargo test --workspace --locked --lib` runs `pod_record_validates_roster_and_identifiers` and `pod_record_must_match_key`. |
| Bootstrap pins the owner, preserves the winner, and gates inspection. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_create_and_show_require_pinned_owner` and `pod_concurrent_create_preserves_winner`. |
| Scoped keys isolate records and use local storage rules. | Integration | `cargo test --workspace --locked --test integration` runs `pod_storage_isolates_scopes` and `pod_storage_rejects_unsafe_paths` with real storage. |
| Only bootstrap and owner inspection are exposed while ordinary operations remain available. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `unscoped_operations_cannot_reach_pod_data` across CLI, stdio, and HTTP and exercises an ordinary thread with the same ID. Review the CLI help and MCP tool list for the ticket 12 surface. |
| Parent owner creates unique subpods and can list them. Invalid paths and excess depth are rejected. | Functional | `cargo test -p relay-cli --locked --test functional` runs `subpod_create_and_show_require_parent_owner` and `subpod_concurrent_create_has_one_winner`. |
| Parent and subpod data are isolated, and inconsistent records fail closed. | Integration | `cargo test --workspace --locked --test integration` runs `pod_storage_isolates_scopes` and `subpod_storage_fails_closed_on_inconsistent_records`. |
| Purpose is optional, validated when supplied or read, and displayed to the owner. Both naming patterns work. | Unit, Functional | `cargo test --workspace --locked --lib` runs `pod_record_validates_purpose_on_read`. `cargo test -p relay-cli --locked --test functional` runs `pod_purpose_is_optional_and_validated` and `subpod_create_and_show_require_parent_owner`. |
