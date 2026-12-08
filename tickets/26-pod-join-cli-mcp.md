# 26 Expose pod join requests through the CLI and MCP

**What to build:** Expose request, list, approve, deny, and withdraw through the CLI and the shared MCP path for stdio and Streamable HTTP. Give the parent owner a way to revoke a delegated owner. Keep request data separate from the member roster and discovery responses. Document the workflow with the existing trusted-launcher and bearer-token setup.

**Blocked by:** [25 (Pod join requests and approvals)](25-pod-join-requests.md), [14 (Authenticated pod discovery)](14-authenticated-pod-discovery.md)

**Status:** ready-for-agent

**Spec:** [Join requests and delegated ownership](../docs/SPEC.md#join-requests-and-delegated-ownership)

- [ ] `relay --pod POD pod join request --id UUID`, `withdraw UUID`, `approve UUID [--role worker|subpod_owner]`, and `deny UUID [--reason TEXT]` use the shared core. Expose the same operations through `pod_join_request`, `pod_join_withdraw`, `pod_join_approve`, and `pod_join_deny`. Each MCP action takes `pod` and `id` plus the applicable optional role or reason.
- [ ] `relay --pod POD pod join list` and `pod_join_list` with `pod` return the current owner's scoped audit, including pending requests. Omit the selector to return only the caller's own requests across scopes. Both forms support paging. `relay --pod POD pod revoke-owner AGENT` and `pod_revoke_owner` remove a delegated owner under the parent owner's authority. The target `agent` field identifies the delegate to remove.
- [ ] The trusted local CLI or stdio pin and the HTTP bearer mapping are the sole actor sources. Reject missing credentials, actor or requester arguments, invalid inputs, and attempts to read or decide in the wrong scope. Return safe errors without tokens, authorization headers, message bodies, denial reasons, or raw record data in diagnostics. Keep the existing verified TLS 1.3 path and hybrid preference.
- [ ] `pod_list` keeps reporting effective `owner` or `worker`. `pod_show` retains the immutable `owner` field and lists active delegated owners separately. Neither returns request records or denial reasons. A pending request stays out of membership results until approval commits. Existing member operations and unscoped tools retain their contracts.
- [ ] Document an authenticated agent requesting a known child, a delegated owner approving it, the parent owner selecting a role and revoking a delegate, and the requester checking status or withdrawing. Credential provisioning stays with the host operator.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| CLI and MCP drive the same lifecycle and advertise the decision inputs. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_join_cli_and_mcp_complete_same_lifecycle` and `pod_join_tools_are_advertised_with_strict_schemas`. |
| Own and scoped lists have the right access and cursors, and the parent can revoke a delegate. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_join_list_and_owner_revocation_enforce_scope`. |
| Local, stdio, and HTTP identity comes from the trusted source and errors are redacted. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_join_cli_and_stdio_reject_actor_overrides` and `pod_join_https_rejects_spoofing_and_redacts_errors`. Use the native HTTPS fixture and check the hybrid group and safe responses. |
| Discovery and roster expose active membership only, with compatible fields and private audit data excluded. | Functional | `cargo test -p relay-cli --locked --test functional` runs `pod_join_preserves_discovery_roster_and_unscoped_tools`. |
| The join workflow is documented. | — | Run the **Request access to a pod** walkthrough with distinct pins or bearer tokens. |
