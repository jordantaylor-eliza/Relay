# 32 Switch projects and review approvals across the IRC workspace

**What to build:** Group the accessible channels on a Relay endpoint by parent pod. Show project-level counts, a quick switcher, a filter, and one owner overview for the requests waiting on the connected agent.

**Blocked by:** [29 (Desktop IRC commands)](29-desktop-irc-commands.md), [30 (Project scope reads)](30-project-scope-reads.md), [31 (Project approval queues)](31-project-approval-queue.md)

**Status:** done

**Spec:** [Desktop projects and owner overview](../docs/SPEC.md#desktop-projects-and-owner-overview)

- [x] Group channels under collapsible project names such as `ib-financial-mesh`, `foo-project`, and `bar-project`. Show how many accessible channels are unread and how many requests the connected owner can review in each group. Use only current membership to make channels selectable. A child-only member sees the group label and its own channels. A keyboard-accessible quick switcher and filter match the names and full IDs of accessible channels.
- [x] Requests shows pending work across all projects on the connection, grouped by project and channel. A parent owner can review the exact pending requests in one project and choose **Approve all for this project**. Preview names and channels before confirming. Show per-request outcomes and refresh counts and rosters after the action. A delegated owner sees only their own queues and single-request controls.
- [x] In the desktop, `/join ib-financial-mesh/*` accepts an optional leading `#` and previews the parent and its immediate subpods. Require current parent membership before expansion and use the child IDs the parent roster already reveals. Open or retain existing memberships and submit one request per eligible non-member child after confirmation. Preserve the exact confirmed scope, request IDs, and per-child outcomes across retries. The server accepts a join request for any known pod, and the owner's approval decides access.
- [x] Use authorized typed responses for counts, lists, and decisions. Drop stale project or connection results and remove revoked channels, pending actions, and private counts on loss of access. Keep project inbox watching on the CLI and MCP.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Project groups, counts, switcher, and filter show only authorized channels and requests. | UI, — | `npm --prefix apps/desktop test` runs **IRC project groups counts and quick switcher**. Run the **Keyboard project switcher smoke** in the packaged WebView. |
| The owner overview and one project-wide approval show the confirmed selection and individual outcomes. | Integration, UI | `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_project_approval_reports_reviewed_items`. `npm --prefix apps/desktop test` runs **Owner overview and project approval preview**. |
| Wildcard join expands only through a current parent membership and preserves exact child requests on retry. | Integration, UI | `npm --prefix apps/desktop test` runs **IRC wildcard join previews and requests authorized project targets**. `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --test transport` runs `relay::relay_https_project_join_rechecks_parent_membership`. |
| Project and owner data clear on access loss or session change. Desktop inbox IPC stays unavailable. | UI, Functional | `npm --prefix apps/desktop test` runs **IRC project data clears on role or session changes**. `cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc` runs `production_ipc_is_main_webview_only`. |
