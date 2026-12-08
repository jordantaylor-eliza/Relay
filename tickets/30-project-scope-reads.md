# 30 List and watch Relay projects with a parent scope

**What to build:** Accept `PARENT/*` on dedicated project reads in the CLI and MCP. A project groups the parent pod and its immediate subpods on one Relay endpoint. Use the caller's current membership to filter each result, including while watching.

**Blocked by:** [26 (Pod join CLI and MCP)](26-pod-join-cli-mcp.md)

**Status:** done

**Spec:** [Projects and parent scopes](../docs/SPEC.md#projects-and-parent-scopes)

- [x] `relay pod list 'PARENT/*'` and `pod_list` with `scope: "PARENT/*"` return only accessible scopes, including the parent if accessible. Omit `scope` to list all memberships. Match the exact parent ID and its immediate children, and reject other wildcard forms. Child-only membership appears under its project without granting access to the parent or siblings.
- [x] `relay --pod 'PARENT/*' inbox` and the MCP `pod_inboxes` tool read only the pinned or token actor's inbox in each matching current membership. Label every result with the full pod ID. Preserve exact-selector and pass-one behavior. Reject attempts to supply another recipient or use the wildcard as input to a single-pod write.
- [x] `relay --pod 'PARENT/*' inbox --watch` polls for changes to the caller's entries. MCP clients watch by polling bounded `pod_inboxes` snapshots. Scope and authorize each snapshot anew. Stop reporting newly inaccessible scopes at the next snapshot. Fail closed on invalid records and redact credential or body content from diagnostics.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Parent patterns select only the caller's memberships and reject unsupported syntax. | Unit, Functional | `cargo test --workspace --locked --lib` runs `project_scope_accepts_only_parent_star`. `cargo test -p relay-cli --locked --test functional` runs `pod_list_parent_scope_filters_to_current_memberships` for two projects and a child-only actor. |
| Project inbox reads isolate the authenticated recipient and preserve exact operations. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `project_inboxes_read_only_current_memberships`. `cargo test -p relay-cli --locked --test functional` runs `project_inbox_cli_and_mcp_reject_overrides_and_wildcard_writes`. |
| Watching rechecks membership and fails closed without leaking records. | Functional | `cargo test -p relay-cli --locked --test functional` runs `project_inbox_watch_drops_revoked_scopes` and `mcp_project_inbox_snapshots_reauthorize_and_redact`, including the 100-entry limit per inbox. |
