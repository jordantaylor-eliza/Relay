# 39 Reduce storage work on project reads and pod discovery

**What to build:** Reduce contention in `crates/relay-core/src/pods.rs` while desktop discovery polls every five seconds and MCP clients poll project inboxes.

**Blocked by:** [30 (Project scope reads)](30-project-scope-reads.md)

**Status:** ready-for-agent

**Spec:** [Projects and parent scopes](../docs/SPEC.md#projects-and-parent-scopes), [Desktop refresh](../docs/SPEC.md#ui-and-refresh)

- [ ] Run `project_inboxes` and `list_pods_in_scope` under a shared, read-only root lock. Check current membership and read the authorized data in the same snapshot. Writers still take the exclusive lock.
- [ ] Bound the MCP inbox result in core to the latest 100 entries per pod in the existing timestamp, sequence, and UUID order. Keep the CLI's full history. Retain the validation pass over UUID-keyed entries, including entries outside the returned tail. This keeps corruption detection without adding an index or changing on-disk keys.
- [ ] On a normal `pod_list` poll, read the head from `meta.json`, confirm its committed slot exists, and check for the next slot without enumerating the log directory. An interrupted append can commit a slot before updating metadata. Fall back to scanning slots if metadata is unusable or the successor exists. Preserve the committed head for empty logs, older roots, and interrupted appends. Inspect only member pods.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Readers can overlap while membership and data remain in one snapshot, excluding writes. | Integration | `cargo test --workspace --locked --test integration` runs `project_reads_share_root_lock_with_readers` and `project_inboxes_read_only_current_memberships`. Check that an exclusive writer cannot acquire the lock during a shared snapshot. |
| MCP returns the ordered tail and still rejects corrupt entries outside it. CLI reads remain complete. | Functional | `cargo test -p relay-cli --locked --test functional` runs `mcp_project_inbox_snapshots_reauthorize_and_redact` and `cli_project_inbox_preserves_full_history`. Include timestamps out of sequence so UUID or slot order cannot stand in for inbox order. |
| Discovery reports the committed head after an interrupted append and avoids listing logs with current metadata. | Integration, — | The integration command runs `pod_discovery_exposes_only_authorized_committed_heads`, with missing and stale metadata cases. Run **Pod discovery steady-state storage trace** on two consecutive polls to verify that current metadata uses slot lookups without listing a populated member log. |
