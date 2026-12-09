# 31 List owner queues and approve a project's requests in bulk

**What to build:** Add a pending-owner view across projects and a bulk action for the immutable parent owner. Show the exact requests selected for bulk approval and record the outcome of each request in its own pod.

**Blocked by:** [26 (Pod join CLI and MCP)](26-pod-join-cli-mcp.md), [30 (Project scope reads)](30-project-scope-reads.md)

**Status:** done

**Spec:** [Project approval queues](../docs/SPEC.md#project-approval-queues)

- [x] `relay pod join list --owner-pending` and `pod_join_list` with `view: "owner_pending"` return pending requests across every scope the caller currently owns on the endpoint. Return authorized counts per project and page the records. An optional `PARENT/*` filter limits the view to one project without expanding owner authority. Delegated owners see only their own child requests.
- [x] The parent owner can approve up to 100 reviewed pending requests in the parent and its children in one action. `relay --pod PARENT pod join approve-project --request POD=UUID` accepts repeated `--request` flags. The `pod_join_approve_project` tool also takes the parent ID and an explicit list of full pod IDs and request UUIDs from the review. Every approval grants `worker`. Reject the entire submission before writes if it exceeds the limit or an item is outside the project, repeated, or structurally invalid. Delegated owners use single-request approvals in their own child.
- [x] Authorize every item at its commit, under the existing lock and etag condition. Return one result per reviewed request. Report stale, conflicting, unauthorized, or failed items without overwriting other decisions. Earlier successful commits remain valid after a later error. Retrying the same selection does not duplicate an approval or pick up new requests.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The owner overview includes pending requests and counts only for current authorized scopes. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `owner_pending_projects_filter_counts_and_pages`. `cargo test -p relay-cli --locked --test functional` runs `project_owner_queue_cli_and_mcp_use_authenticated_owner`. |
| Bulk approval grants workers for up to 100 reviewed items selected by the parent owner. | Integration, Functional | `cargo test --workspace --locked --test integration` runs `project_bulk_approve_limits_batch_to_one_page`. `cargo test -p relay-cli --locked --test functional` runs `project_bulk_approve_requires_parent_owner_and_reviewed_ids`. |
| Bulk outcomes are recoverable and independently authorized per request. | Integration | `cargo test --workspace --locked --test integration` runs `project_bulk_approve_retries_only_reviewed_requests` and `project_bulk_approve_reports_partial_commit_without_duplicate_audit`. |
