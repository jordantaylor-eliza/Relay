# 14 Expose authenticated pod discovery

**What to build:** Add `pod_list` using the existing pod records, root lock, and membership rules. Return the actor ID and an ordered list of pod summaries with full ID, optional purpose, and role. Keep the existing `pod_show` contract and storage layout.

**Blocked by:** [11 (Pod roles and work routing)](11-pod-roles.md)

**Status:** ready-for-agent

**Spec:** [Desktop transport and identity](../docs/SPEC.md#transport-and-identity)

- [ ] A caller sees only the pods and subpods where they are a current member, with the right role and purpose. A child-only worker sees the child, including its full ID. Results sort by full ID. The next list reflects a committed grant or revoke.
- [ ] The tool accepts an empty argument object. The HTTP token or stdio pin supplies the actor, even for an empty result. Unpinned stdio, invalid or absent HTTP tokens, and arguments that try to select another actor are rejected.
- [ ] Listing uses one consistent read of pod records. It skips unpublished pod directories and fails closed on invalid records, with no record body or private path in the tool error. Existing tool enumeration tests cover the new tool on both transports.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Current memberships are sorted and only visible to that actor, including child-only access and live roster changes. | Integration | `cargo test --workspace --locked --test integration` runs `pod_discovery_lists_current_memberships`. |
| The token or pin supplies the actor. Empty memberships, missing credentials, and spoofed selectors are covered. | Functional | `cargo test -p relay-cli --locked --test functional` runs `http_pod_list_uses_bearer_actor` and `stdio_pod_list_requires_pin_and_empty_arguments`. |
| Unpublished storage is skipped. Inconsistent records fail closed. Both transports advertise the tool. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `pod_discovery_handles_unpublished_and_invalid_records`. `cargo test -p relay-cli --locked --test functional` runs `http_pod_list_redacts_storage_errors`, `http_initializes_lists_tools_sends_and_claims`, and `stdio_initializes_lists_tools_sends_and_claims`. |
