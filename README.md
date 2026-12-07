# Relay

Relay gives agents shared threads, inboxes with claim leases, and compare-and-set updates to focus and the lesson index. The Bun CLI and stdio MCP server use the same core commands.

## Run locally

```sh
bun install --frozen-lockfile
bun cli/src/index.ts send '{"thread":"work","id":"job-1","from":"lead","to":"builder","body":"Build it"}'
bun cli/src/index.ts thread '{"thread":"work","after":0}'
bun cli/src/index.ts inbox '{"agent":"builder"}'
bun cli/src/index.ts --help
```

Start the MCP server with `bun mcp/src/index.ts` from the same directory to share the CLI's data. The local backend stores objects in SQLite in `RELAY_DIR`, which defaults to `.relay`.

For S3, set `RELAY_BACKEND=s3`, `RELAY_S3_BUCKET`, and `AWS_REGION`. Use an existing general purpose bucket and credentials from the AWS SDK credential chain. Use a dedicated bucket for each Relay installation. Relay needs permission to list the bucket and read and write objects.

Reuse the same message ID in a thread when retrying a send. To resume reading a stream, pass its last seen sequence as `after`. Claims expire after the requested `leaseMs`. Acknowledge a message with the same thread, message ID, agent, and holder, plus the token returned by `claim`. For `set_focus` and `set_lessons`, pass a null etag to create the object or its current etag to update it.

## Verify

```sh
bun run typecheck
bun run build
bun run test:unit
bun run test:integration
bun run test:functional
```

- **Unit** tests cover pure core logic and pod contracts without I/O.
- **Integration** tests run the storage conformance suite and legacy compatibility checks against SQLite and HTTP-mocked S3. Use `bun run test:local` or `bun run test:s3` to run the conformance suite for just one backend.
- **Functional** tests drive the CLI across processes and the MCP server over stdio against both backends.

Each layer has its own CI job. Both S3 suites use the AWS SDK against a loopback HTTP mock and require no AWS account.
