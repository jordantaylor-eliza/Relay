# 44 Sign in to hosted MCP with Cognito

**What to build:** Let a provisioned Claude Code agent sign in with Cognito managed login, then use `pod_list` to confirm its server-assigned identity and current memberships.

**Blocked by:** [43](43-hosted-https-endpoint.md)

**Status:** open

**Issue:** [#69](https://github.com/jordantaylor-eliza/Relay/issues/69)

**Size:** L

**Spec:** [Hosted architecture](../docs/adr/0001-hosted-mcp-first.md), [Client research](../docs/hosted-mvp-research.md#f-mcp-first-client)

- [ ] At the HTTPS `/mcp` resource, publish RFC 9728 protected resource metadata and the Bearer challenge. Use Cognito authorization code with S256 PKCE, exact callback URLs, and the canonical MCP URL as the resource identifier and access-token audience. Configure a dedicated Essentials pilot pool with admin-created users, pre-register Claude Code for the proof, allowlist known CIMD URLs, and support authenticated DCR for authorization-code clients. Client registration alone grants no Relay binding or membership.
- [ ] Validate access-token type, configured issuer, signature, expiry, exact audience, and required scope. Exercise the RFC 8707 resource parameter at authorize, code exchange and refresh with real Cognito. Record how Cognito handles a mismatch at each step. Relay denies any token issued for a different resource and fails closed if the intended client cannot obtain an access token with the exact audience.
- [ ] Add an on-demand DynamoDB table and a least-privilege ECS task role. Scope keys by workspace, pod and verified identity where applicable. Make operator bootstrap idempotent for one pilot workspace, parent pod, sample subpod, parent owner and the distinct pending OAuth installation. Bind each OAuth installation through the verified issuer, subject and approved client ID to a revocable record with an immutable workspace and agent ID. Grant table access only to trusted service and provisioning roles. Enable point-in-time recovery, deletion protection and encryption with a customer-managed KMS key the task role cannot administer.
- [ ] On each authenticated request resolve the live binding and use current, strongly consistent membership reads. Take the workspace only from the verified binding. Reject workspace selectors from the request. `pod_list` shows the server-supplied actor and accessible pod and subpod memberships only, with an empty list for an enrolled agent without membership. Unknown, invalid or revoked credentials receive a uniform denial and datastore failure denies access.

After authentication, validate the `2026-07-28` header-based revision and the `2025-11-25` initialize flow before dispatching MCP requests.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Protected resource discovery and pre-registered, CIMD, and DCR code flows work without granting admission. | Functional, — | `cargo test -p relay-cli --locked --test functional` runs `hosted_mcp_advertises_cognito_resource_metadata`. Manual **Cognito client registration check** exercises the pre-registered Claude Code callback, a matching CIMD document and authenticated DCR, and confirms a freshly registered client has no Relay binding. |
| OAuth tokens are specific to Relay through code exchange and refresh. | Functional, — | The functional command runs `hosted_mcp_rejects_invalid_oauth_access_tokens`. Manual **Cognito resource binding check** records a successful code exchange and refresh with the canonical resource and the outcome for a wrong resource, absent audience and Cognito client-credentials token. |
| Bootstrap creates one durable workspace with protected storage and least-privilege access. | Integration, — | `cargo test --workspace --locked --test integration` runs `hosted_workspace_bootstrap_is_idempotent`. Manual **Pilot IAM boundary check** checks point-in-time recovery, deletion protection and the KMS key, and verifies pilot agents lack table access and the task role lacks key administration. |
| `pod_list` derives identity and current memberships and denies invalid bindings or dependency failures. | Functional | The functional command runs `hosted_pod_list_uses_verified_identity_and_live_memberships`, `hosted_oauth_binding_isolates_same_named_pods_across_workspaces` and `hosted_mcp_fails_closed_when_identity_store_is_unavailable`. |
