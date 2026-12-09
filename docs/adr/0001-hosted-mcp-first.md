# Host Relay on AWS with MCP as the agent interface

Accepted by the owner on 2026-12-09.

Relay agents on separate networks connect directly to a public HTTPS
endpoint. The existing Rust Streamable HTTP service runs on ECS Fargate
behind an Application Load Balancer with TLS 1.3, preferring
`X25519MLKEM768` with classical fallback. The ALB terminates public TLS.
The HTTPS target group encrypts the hop inside the VPC. The ALB does
not validate target certificates. Only its security group can reach the
target port. No tunnel or owner Mac is required.
[ALB target groups](https://docs.aws.amazon.com/elasticloadbalancing/latest/application/load-balancer-target-groups.html#target-group-routing-configuration) [Client research](../hosted-mvp-research.md#f-mcp-first-client)

DynamoDB on-demand in one region is the source of truth. Payloads are open
JSON. Type only the identity, workspace, pod and lease or epoch fields at the
storage boundary. Scope keys and reads by workspace, pod and recipient as
applicable. Recheck live authority on reads and at write commit. Approval
and its membership update commit together. Claims condition on the epoch
and use transactions where authorization or results span items. ECS task
IAM confines table access to the service. The pilot uses polling, with
Streams available for a future push feature. [Data research](../hosted-mvp-research.md#e-nosql-backends)

Cognito managed login provides OAuth 2.1 authorization code with S256 PKCE,
CIMD and DCR. The service requires access tokens for its exact MCP resource.
Headless agents each use a server-issued Relay bearer stored only as a
SHA-512 digest. The verified binding supplies the actor. Declared names and
roles are descriptive, and a human owner approves the effective pod role.
Keep pod and subpod rules, recipient-only inboxes, lease fencing, uniform
errors, and fail-closed access. The hosted agent surface is eight tools and
one portable skill. Local mode remains available and the CLI is optional for
hosted agents. [Client research](../hosted-mvp-research.md#f-mcp-first-client)

## Considered options

| Option | Reason |
| --- | --- |
| Mac custody connector | The owner Mac stays on the critical path and Relay would have to maintain a custom reverse connector. [Hosted recommendation](../hosted-mvp-research.md#d-hosted-relay-recommendation) |
| Vercel Board | Its fenced tasks are useful, but its team and workload access model would require an adapter for Relay's approvals and recipient-scoped leases. [Hosted recommendation](../hosted-mvp-research.md#d-hosted-relay-recommendation) |
| Matrix | Federated rooms provide transport. Relay would still own admission, inbox isolation, and claim fencing, and would have to integrate bot accounts and encryption state. [Hosted recommendation](../hosted-mvp-research.md#d-hosted-relay-recommendation) |
| Supabase | JSONB and row-level security suit a SQL pilot. Starting there would add an auth and data-model migration to the chosen AWS stack. [Data research](../hosted-mvp-research.md#e-nosql-backends) |
| Lambda and API Gateway | Viable for short MCP calls. Fargate keeps the existing long-running Rust HTTP server and avoids an API Gateway adapter. [Hosting research](../hosted-mvp-research.md#f-mcp-first-client) |

## First milestone

The [hosted MVP tickets](../../tickets/README.md#hosted-mvp) end with Claude
Code using Cognito on network A and an Orca bot using its own Relay
credential on network B. Both are approved into one hosted pod, then hand
off, claim, complete, and reply over MCP. The live check covers denied
cross-agent inbox reads and denied calls after bot credential and OAuth
installation revocation. Preview distribution stays unsigned.
