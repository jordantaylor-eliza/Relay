# Research behind the hosted Relay decision

Decision-relevant findings from the December 9, 2026 research memos, with
their source links and the pilot tool schemas. The
[ADR](adr/0001-hosted-mcp-first.md) records the owner's final choices.

## D. Hosted Relay recommendation

The earlier memo recommended a hosted Rust service so agents could connect
across networks with individual bearers. It proposed a hosted Mac and local
disk for the first proof, with OAuth and managed storage later. A
Mac-custody connector would leave availability tied to the owner Mac.
Vercel Board documents epoch-fenced tasks, but its team/workload grants and
task model differ from Relay's owner decisions and per-recipient claims.
Matrix federation and bot accounts would provide transport and identity
primitives, while Relay would still own its task and lease rules.
[Relay pod rules](SPEC.md#11-pods-and-roles) ·
[Board access](https://vercel.com/docs/board/access) ·
[Board task spec](https://github.com/vercel/board/blob/main/SPEC.md#tasks) ·
[Matrix Client-Server API](https://spec.matrix.org/latest/client-server-api/)

## E. NoSQL backends

DynamoDB supports open document payloads and transactions across keyed
items. The pilot can key lookups by workspace, pod, recipient, and work ID.
A transaction can check the active credential and membership while
conditionally updating a lease, and it can commit a join decision with the
membership change. Server time governs expiry and epoch conditions fence
subsequent writes. Use a strongly consistent read path for authorization.
Streams can later provide delivery hints while MCP remains the authorized
read path. [DynamoDB transactions](https://docs.aws.amazon.com/amazondynamodb/latest/developerguide/transaction-apis.html) ·
[Multi-tenant key design](https://aws.amazon.com/blogs/database/amazon-dynamodb-data-modeling-for-multi-tenancy-part-1/) ·
[Streams](https://docs.aws.amazon.com/amazondynamodb/latest/developerguide/Streams.html)

Supabase offers JSONB, SQL joins, row-level security, and hosted OAuth.
Moving to DynamoDB later would require redesigning keys and projections
and remapping identities, in addition to moving the data. The data memo
also considered Lambda with Regional REST API Gateway for a short-call
MCP service. [Supabase MCP deployment](https://supabase.com/docs/guides/ai-tools/byo-mcp) ·
[Supabase OAuth flows](https://supabase.com/docs/guides/auth/oauth-server/oauth-flows) ·
[API Gateway response streaming](https://docs.aws.amazon.com/apigateway/latest/developerguide/response-transfer-mode.html)

## F. MCP-first client

Fargate can run Relay's existing service behind the ALB and preserve
Streamable HTTP. Cognito documents PKCE, CIMD, DCR, and resource binding
for authorization-code access tokens. The resource server must verify the
exact audience. Cognito client-credentials tokens lack that binding, so
the headless route uses a dedicated Relay bearer. Prove resource binding
at code exchange and refresh with the installed Claude Code and prove
credential isolation with the installed Orca bot. The research reviewed
documentation and source. The live checks are in the ticket stack.
[ECS service load balancing](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/service-load-balancing.html) ·
[ALB TLS policies](https://docs.aws.amazon.com/elasticloadbalancing/latest/application/describe-ssl-policies.html) ·
[MCP authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization) ·
[Cognito resource binding](https://docs.aws.amazon.com/cognito/latest/developerguide/cognito-user-pools-define-resource-servers.html#cognito-user-pools-resource-binding) ·
[Cognito CIMD](https://docs.aws.amazon.com/cognito/latest/developerguide/cognito-user-pools-client-id-metadata.html) ·
[Cognito DCR](https://docs.aws.amazon.com/cognito/latest/developerguide/cognito-user-pools-dynamic-client-registration.html) ·
[Claude Code MCP](https://code.claude.com/docs/en/mcp) ·
[Orca MCP](https://orca.dev/docs/agents/mcp-servers)

### Pilot input schemas

Each object under `tools` is a JSON Schema 2020-12 input schema. Include
the shared `$defs` in each published schema or inline its references.
Hosted work requires an exact pod and the actor comes from authentication.
`pod_list` returns the actor and current memberships. `thread.after` is an
exclusive sequence cursor. `claim.complete` preserves the epoch and result.
Write the result before completing, then reply to share it in the pod.
[Tool schemas](https://modelcontextprotocol.io/specification/2026-07-28/server/tools) ·
[Relay work rules](SPEC.md#addressing-and-work)

```json
{
  "$defs": {
    "name": { "type": "string", "minLength": 1 },
    "id": { "type": "string", "format": "uuid" },
    "epoch": { "type": "integer", "minimum": 1, "maximum": 9007199254740991 },
    "ttl": { "type": "integer", "minimum": 1, "maximum": 1440, "default": 15 },
    "to": { "type": "array", "uniqueItems": true, "items": { "$ref": "#/$defs/name" } },
    "body": { "type": "string" }
  },
  "tools": {
    "send": {
      "type": "object", "additionalProperties": false, "required": ["pod", "id", "body"],
      "properties": { "pod": { "$ref": "#/$defs/name" }, "id": { "$ref": "#/$defs/id" }, "body": { "$ref": "#/$defs/body" }, "to": { "$ref": "#/$defs/to" } }
    },
    "reply": {
      "type": "object", "additionalProperties": false, "required": ["pod", "id", "parent", "body"],
      "properties": { "pod": { "$ref": "#/$defs/name" }, "id": { "$ref": "#/$defs/id" }, "parent": { "$ref": "#/$defs/id" }, "body": { "$ref": "#/$defs/body" }, "to": { "$ref": "#/$defs/to" } }
    },
    "thread": {
      "type": "object", "additionalProperties": false, "required": ["pod"],
      "properties": { "pod": { "$ref": "#/$defs/name" }, "after": { "type": "integer", "minimum": 0, "maximum": 9007199254740991 } }
    },
    "inbox": {
      "type": "object", "additionalProperties": false, "required": ["pod"],
      "properties": { "pod": { "$ref": "#/$defs/name" } }
    },
    "handoff": {
      "type": "object", "additionalProperties": false, "required": ["pod", "id", "stream", "to", "body"],
      "properties": { "pod": { "$ref": "#/$defs/name" }, "id": { "$ref": "#/$defs/id" }, "stream": { "$ref": "#/$defs/name" }, "to": { "$ref": "#/$defs/to", "minItems": 1, "maxItems": 1 }, "body": { "$ref": "#/$defs/body" } }
    },
    "claim": {
      "type": "object", "additionalProperties": false, "required": ["action", "pod", "id"],
      "properties": { "action": { "enum": ["claim", "renew", "write", "complete"] }, "pod": { "$ref": "#/$defs/name" }, "id": { "$ref": "#/$defs/id" }, "epoch": { "$ref": "#/$defs/epoch" }, "ttl": { "$ref": "#/$defs/ttl" }, "body": { "$ref": "#/$defs/body" } },
      "oneOf": [
        { "properties": { "action": { "const": "claim" }, "epoch": false, "body": false } },
        { "properties": { "action": { "const": "renew" }, "body": false }, "required": ["epoch"] },
        { "properties": { "action": { "const": "write" }, "ttl": false }, "required": ["epoch", "body"] },
        { "properties": { "action": { "const": "complete" }, "body": false, "ttl": false }, "required": ["epoch"] }
      ]
    },
    "pod_list": { "type": "object", "additionalProperties": false },
    "pod_join_request": {
      "type": "object", "additionalProperties": false, "required": ["pod", "id", "display_name", "requested_role"],
      "properties": { "pod": { "$ref": "#/$defs/name" }, "id": { "$ref": "#/$defs/id" }, "display_name": { "type": "string", "minLength": 1, "maxLength": 120 }, "requested_role": { "enum": ["worker", "subpod_owner"] } }
    }
  }
}
```
