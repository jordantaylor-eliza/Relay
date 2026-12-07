# Relay Rust CLI tickets

These tickets implement the [Rust CLI specification](../docs/SPEC.md). Ticket 01 removes the TypeScript and Bun scaffold and starts Rust CI. Tickets 01–09 cover pass one, ending with usage documentation and final verification. Ticket 10 adds Streamable HTTP.

## How to use

- Start the stack on `main` after Jordan approves implementation. Base each PR on the preceding ticket's branch until that work merges.
- Pick up tickets whose blockers are all `done`. Work in the stated stack order.
- Use the status values `needs-triage`, `ready-for-agent`, `in-progress`, and `done`. Update the ticket's status and this index together.
- Use the next free number for a new ticket. Follow the What to build, Blocked by, Status, Spec, acceptance checkboxes, and Verification format.

## Verification

For every acceptance checkbox, add a matching row in the ticket's Verification section. Name the CI command and exact test or named suite that proves the criterion. For build and workflow criteria, name the job or step as well. The names in these tickets are planned until the corresponding PR adds them. Update a ticket if the test names change. Check a box after verification passes in CI, and mark the ticket done once every box is checked.

## Board

| # | Ticket | Phase | Blocked by | Status |
| --- | --- | --- | --- | --- |
| 01 | [Replace the TypeScript scaffold with a Cargo workspace and Rust CI](01-cargo-workspace-and-rust-ci.md) | Pass one | None | in-progress |
| 02 | [Define and validate the Rust schema](02-relay-schema.md) | Pass one | 01 | needs-triage |
| 03 | [Implement local conditional storage](03-relay-storage.md) | Pass one | 02 | needs-triage |
| 04 | [Implement thread append and inbox fanout](04-relay-core-append.md) | Pass one | 03 | needs-triage |
| 05 | [Implement claim and lease fencing](05-claim-and-lease-fencing.md) | Pass one | 04 | needs-triage |
| 06 | [Expose the pass-one commands in the relay binary](06-relay-cli.md) | Pass one | 05 | needs-triage |
| 07 | [Run the 20-agent soak and review checklist coverage](07-twenty-agent-soak.md) | Pass one | 06 | needs-triage |
| 08 | [Expose the pass-one MCP tools over stdio](08-relay-mcp-stdio.md) | Pass one | 07 | needs-triage |
| 09 | [Document and verify pass-one usage](09-pass-one-usage-and-verification.md) | Pass one | 08 | needs-triage |
| 10 | [Add Streamable HTTP to relay mcp](10-mcp-streamable-http.md) | Follow-up | 09 | needs-triage |

```
01 → 02 → 03 → 04 → 05 → 06 → 07 → 08 → 09 → 10
```

Ticket 01 is the first implementation PR. The [archived P2P pods board](../docs/archive/p2p-pods/tickets/README.md) retains the previous tickets.
