# 43 Deploy a public HTTPS endpoint for the Rust MCP service

**What to build:** Deploy the Linux image to one ECS Fargate service behind a public Application Load Balancer so both networks can reach the hosted endpoint.

**Blocked by:** [42](42-hosted-linux-build.md)

**Status:** done-pending-deploy

**Issue:** [#68](https://github.com/jordantaylor-eliza/Relay/issues/68)

**Size:** M

**Spec:** [Hosted architecture](../docs/adr/0001-hosted-mcp-first.md), [Client research](../docs/hosted-mvp-research.md#f-mcp-first-client)
- [ ] Provision the pilot with plain CloudFormation in one region. Use an ECR image digest, an ACM certificate on the chosen DNS name, and one private Fargate task with no public IP and a private HTTPS target group. Only the ALB security group can reach the target port. The HTTPS health probe needs no credential and reveals only readiness.
- [ ] Use policy `ELBSecurityPolicy-TLS13-1-3-PQ-2025-09`. Verify the certificate and hostname, hybrid `X25519MLKEM768` with a capable client, verified classical TLS 1.3 fallback, and rejection of TLS 1.2.
- [x] Add a hosted listener profile for stateless JSON Streamable HTTP. Support the `2026-07-28` header-based revision and existing `2025-11-25` initialize flow. Validate the request's revision-specific headers and any supplied Origin, and bound request size. Reject all public MCP work until hosted authentication and authorization are configured. The hosted listener never falls back to local tools or token files.
- [ ] Put an AWS WAF rate-based rule on the ALB that limits source IPs before authentication. Unauthenticated floods make no table writes. Apply per-identity throttles after authentication as in [45](45-hosted-bot-join-request.md).
- [ ] Keep Authorization headers, bearers, OAuth codes and tokens, and message bodies out of service logs and error bodies. ALB access logs and any WAF logging must exclude headers and bodies. Leave ALB access logging, WAF logging and WAF request sampling off for the pilot.

## Pilot deployment inputs

The owner selects an AWS account and region and provides deployment access,
a VPC, public ALB subnets in two or more Availability Zones, and private
IPv4-only task subnets in the ALB zones. The task subnets need HTTPS egress
for ECR, S3 image layers, and CloudWatch Logs. Provide a private ECR
repository and Linux amd64 image digest, a public hostname and Route 53
zone, and an issued ACM certificate ARN for that hostname in the stack
account and region. The stack resolves account and region from
`AWS::AccountId` and `AWS::Region`.

Use [the CloudFormation template](../deploy/hosted.yaml) with those inputs
and the `CAPABILITY_IAM` acknowledgement. The stack outputs the public
`/mcp` URL. The ALB forwards only that path for the selected hostname.
An in-memory self-signed certificate encrypts target traffic. The ACM
certificate authenticates the public endpoint. The private `/healthz`
probe reports listener readiness with HTTP 200 and an empty body.
The pilot allows approximately 300 requests per source IP per minute and
returns HTTP 429 when WAF blocks a request. CloudWatch retains service
logs for 30 days.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The template configures an immutable image, private HTTPS task ingress, TLS 1.3, WAF and hardened containers. | — | Local **CloudFormation validation** runs `cfn-lint deploy/hosted.yaml` and `cfn-guard validate --rules deploy/hosted.guard --data deploy/hosted.yaml`. |
| The CloudFormation deployment serves the selected image over the ALB and the target is private. | — | **Pending owner AWS inputs. Fargate ingress check** verifies the task ENI, image digest, HTTPS target group and credential-free empty health response, confirms healthy task replacement, and checks that only the ALB is reachable from a public client. |
| The ALB enforces TLS 1.3 and offers hybrid and classical groups. | — | **Pending owner AWS inputs. ALB TLS negotiation check** uses a capable `openssl s_client` with SNI, `-verify_hostname`, and `-verify_return_error`. Confirm TLS 1.3 with `-groups X25519MLKEM768` and with `-groups X25519` separately. Confirm `-tls1_2` fails. |
| The deployed task uses the hosted command and hardened container settings. | — | **Pending owner AWS inputs. Fargate task hardening check** inspects the running task definition revision for the hosted TLS command override, UID and GID 65532, a read-only root, `capabilities.drop: ["ALL"]`, and privileged mode disabled. |
| Hosted HTTP validates both revisions, requires TLS, and fails closed with auth absent. | Functional | `cargo test -p relay-cli --locked --test functional` runs `hosted_http_validates_both_protocol_revisions`, `hosted_http_refuses_to_start_without_tls`, and `hosted_http_without_auth_exposes_no_relay_tools`. |
| Unauthenticated requests are rate-limited before auth and make no table writes. | Functional, — | The functional command runs `hosted_unauthenticated_requests_never_write` against the local listener. **Pending owner AWS inputs. WAF pre-auth rate check** exceeds the source IP limit, checks HTTP 429 and WAF block metrics, and verifies zero DynamoDB writes after ticket 45. |
| Logs and error bodies exclude credentials and message content. | Functional, — | The functional command runs `hosted_logs_and_errors_omit_request_secrets` with distinct markers and a safe startup log entry. **Pending owner AWS inputs. CloudWatch redaction check** repeats those assertions after OAuth and messaging land, and confirms that ALB access logging, WAF logging, and WAF request sampling are disabled. |
