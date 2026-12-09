# 43 Deploy a public HTTPS endpoint for the Rust MCP service

**What to build:** Deploy the Linux image to one ECS Fargate service behind a public Application Load Balancer so both networks can reach the hosted endpoint.

**Blocked by:** [42](42-hosted-linux-build.md)

**Status:** open

**Issue:** [#68](https://github.com/jordantaylor-eliza/Relay/issues/68)

**Size:** M

**Spec:** [Hosted architecture](../docs/adr/0001-hosted-mcp-first.md), [Client research](../docs/hosted-mvp-research.md#f-mcp-first-client)
- [ ] Provision the pilot with plain CloudFormation in one region. Use an ECR image digest, an ACM certificate on the chosen DNS name, and one private Fargate task with no public IP and a private HTTPS target group. Only the ALB security group can reach the target port. The HTTPS health probe needs no credential and reveals only readiness.
- [ ] Use policy `ELBSecurityPolicy-TLS13-1-3-PQ-2025-09`. Verify the certificate and hostname, hybrid `X25519MLKEM768` with a capable client, verified classical TLS 1.3 fallback, and rejection of TLS 1.2.
- [ ] Add a hosted listener profile for stateless JSON Streamable HTTP. Support the `2026-07-28` header-based revision and existing `2025-11-25` initialize flow. Validate the request's revision-specific headers and any supplied Origin, and bound request size. Reject all public MCP work until hosted authentication and authorization are configured. The hosted listener never falls back to local tools or token files.
- [ ] Put an AWS WAF rate-based rule on the ALB that limits source IPs before authentication. Unauthenticated floods make no table writes. Apply per-identity throttles after authentication as in [45](45-hosted-bot-join-request.md).
- [ ] Keep Authorization headers, bearers, OAuth codes and tokens, and message bodies out of service logs and error bodies. ALB access logs and any WAF logging must exclude headers and bodies. Leave ALB access logging, WAF logging and WAF request sampling off for the pilot.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The CloudFormation deployment serves the selected image over the ALB and the target is private. | — | Manual **Fargate ingress check** reviews the deployed stack, task network and image digest, confirms healthy task replacement, verifies HTTPS target traffic and health checks, and checks that a public client reaches only the ALB. |
| The ALB enforces TLS 1.3 and offers hybrid and classical groups. | — | Manual **ALB TLS negotiation check** probes both group sets, requires hostname and certificate validation, and confirms TLS 1.2 fails. |
| Hosted HTTP validates both revisions and fails closed with auth absent. | Functional | `cargo test -p relay-cli --locked --test functional` runs `hosted_http_validates_both_protocol_revisions` and `hosted_http_without_auth_exposes_no_relay_tools`. |
| Unauthenticated requests are rate-limited before auth and make no table writes. | Functional, — | The functional command runs `hosted_unauthenticated_requests_never_write`. Manual **WAF pre-auth rate check** exceeds the IP limit from a pilot client and checks WAF block metrics and zero DynamoDB writes after 45. |
| Logs and error bodies exclude credentials and message content. | Functional, — | The functional command runs `hosted_logs_and_errors_omit_request_secrets` with distinct markers for each field and a safe control log entry. Manual **CloudWatch redaction check** repeats the assertions against deployed logs and error bodies after OAuth and messaging land, and verifies the ALB and WAF logging settings. |
