# 43 Deploy a public HTTPS endpoint for the Rust MCP service

**What to build:** Deploy the Linux image to one ECS Fargate service behind a public Application Load Balancer so both networks can reach the hosted endpoint.

**Blocked by:** [42](42-hosted-linux-build.md)

**Status:** open

**Issue:** [#68](https://github.com/jordantaylor-eliza/Relay/issues/68)

**Size:** M

**Spec:** [Hosted architecture](../docs/adr/0001-hosted-mcp-first.md), [Client research](../docs/hosted-mvp-research.md#f-mcp-first-client)

- [ ] Provision the pilot with plain CloudFormation in one region. Use an ECR image digest, an ACM certificate on the chosen DNS name, and a private Fargate task with no public IP. Only the ALB security group can reach the HTTP target port. An ALB health probe needs no credential and reveals only readiness.
- [ ] Use policy `ELBSecurityPolicy-TLS13-1-3-PQ-2025-09`. Verify the certificate and hostname, hybrid `X25519MLKEM768` with a capable client, verified classical TLS 1.3 fallback, and rejection of TLS 1.2.
- [ ] Add a hosted listener profile for stateless JSON Streamable HTTP. Support the `2026-07-28` header-based revision and existing `2025-11-25` initialize flow. Validate the request's revision-specific headers and any supplied Origin, and bound request size. Reject all public MCP work until hosted authentication and authorization are configured. The hosted listener never falls back to local tools or token files.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The CloudFormation deployment serves the selected image over the ALB and the target is private. | — | Manual **Fargate ingress check** reviews the deployed stack, task network and image digest, confirms healthy replacement of a task, and checks that a public client reaches the ALB only. |
| The ALB enforces TLS 1.3 and offers hybrid and classical groups. | — | Manual **ALB TLS negotiation check** probes both group sets, requires hostname and certificate validation, and confirms TLS 1.2 fails. |
| Hosted HTTP validates both revisions and fails closed with auth absent. | Functional | `cargo test -p relay-cli --locked --test functional` runs `hosted_http_validates_both_protocol_revisions` and `hosted_http_without_auth_exposes_no_relay_tools`. |
