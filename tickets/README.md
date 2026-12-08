# Relay Rust CLI tickets

These tickets implement the [Rust CLI specification](../docs/SPEC.md). Ticket 01 removes the TypeScript and Bun scaffold and starts Rust CI. Tickets 01–09 cover pass one, ending with usage documentation and final verification. Ticket 10 adds Streamable HTTP. Ticket 12 adds pod and subpod storage and local bootstrap. Ticket 11 adds roles and makes the parent owner an owner in each subpod. An optional two-machine smoke test follows in ticket 13.

Tickets 14–20 cover the [macOS desktop client](../docs/SPEC.md#12-desktop-client-tauri).

## How to use

- Start the stack on `main` after Jordan approves implementation. Base each PR on the preceding ticket's branch until that work merges.
- Pick up tickets whose blockers are all `done`. Work in the stated stack order.
- Use the status values `needs-triage`, `ready-for-agent`, `in-progress`, and `done`. Use `needs scoping` for future tickets with open scope.
- Use the next free number for a new ticket. Follow the What to build, Blocked by, Status, Spec, acceptance checkboxes, and Verification format.

## Definition of done

Include the ticket's Verification table in the PR. Update the ticket's status,
this index, and [Where we are](../README.md#where-we-are) in the same PR as the
change. Keep the README summary current when the change adds or alters supported
behavior.

## Verification

The full `rust` CI suite and the desktop job run on macOS. Linux and Windows
are unsupported. The Ubuntu preview publisher uploads the macOS artifacts.

For every acceptance checkbox, add a matching row in the ticket's Verification section. Tag the row with its test layer or layers and name the CI command and exact test or named suite that proves the criterion. Use `—` for criteria verified only by a build or review and name the job, step, or manual check. The test names are planned until the corresponding PR adds them. Update a ticket if the test names change. Check a box after its verification passes, including CI for automated checks, and mark the ticket done once every box is checked.

| Layer | Where to put tests | Required step in each `rust` matrix job |
| --- | --- | --- |
| Unit | `#[cfg(test)]` modules in crate libraries for pure logic, without filesystem access or subprocesses | **Unit tests** runs `cargo test --workspace --locked --lib` |
| Integration | `crates/<crate>/tests/integration.rs` in library crates for real storage in a temporary directory and cross-crate calls, without launching `relay` | **Integration tests** runs `cargo test --workspace --locked --test integration` and `cargo test --workspace --locked --doc` for library doctests |
| Functional | `crates/relay-cli/tests/functional.rs` for tests that run the built `relay` binary with `assert_cmd` and drive `relay mcp` over stdio or Streamable HTTP | **Functional tests** runs `cargo test -p relay-cli --locked --test functional` |

Desktop Rust tests and UI component tests run in the macOS desktop job, as
named in their tickets. The packaged macOS smoke is an end-to-end release check.

## Board

| # | Ticket | Phase | Blocked by | Status |
| --- | --- | --- | --- | --- |
| 01 | [Replace the TypeScript scaffold with a Cargo workspace and Rust CI](01-cargo-workspace-and-rust-ci.md) | Pass one | None | done |
| 02 | [Define and validate the Rust schema](02-relay-schema.md) | Pass one | 01 | done |
| 03 | [Implement local conditional storage](03-relay-storage.md) | Pass one | 02 | done |
| 04 | [Implement thread append and inbox fanout](04-relay-core-append.md) | Pass one | 03 | done |
| 05 | [Implement claim and lease fencing](05-claim-and-lease-fencing.md) | Pass one | 04 | done |
| 06 | [Expose the pass-one commands in the relay binary](06-relay-cli.md) | Pass one | 05 | done |
| 07 | [Run the 20-agent soak and review checklist coverage](07-twenty-agent-soak.md) | Pass one | 06 | done |
| 08 | [Expose the pass-one MCP tools over stdio](08-relay-mcp-stdio.md) | Pass one | 07 | done |
| 09 | [Document and verify pass-one usage](09-pass-one-usage-and-verification.md) | Pass one | 08 | done |
| 10 | [Add Streamable HTTP to relay mcp](10-mcp-streamable-http.md) | Follow-up | 09 | done |
| 12 | [Add pod storage and local bootstrap](12-pod-storage.md) | Pods | 10 | done |
| 11 | [Enforce pod roles and route work](11-pod-roles.md) | Pods | 12 | done |
| 13 | [Verify a pod across two machines](13-two-machine-pod-smoke.md) | Pods (optional) | 11 | ready-for-agent |
| 14 | [Expose authenticated pod discovery](14-authenticated-pod-discovery.md) | Desktop | 11 | done |
| 15 | [Connect the macOS app and list pods](15-desktop-secure-connection.md) | Desktop | 14 | done |
| 16 | [Follow pod threads and the connected agent's inbox](16-desktop-thread-and-inbox.md) | Desktop | 15 | done |
| 17 | [Send messages and manage workers from the macOS app](17-desktop-messaging-and-owner-actions.md) | Desktop | 16 | done |
| 18 | [Package and smoke-test the macOS app](18-desktop-macos-packaging.md) | Desktop | 17 | in-progress |
| 19 | [Restyle the desktop workspace and add appearance settings](19-desktop-design-themes.md) | Desktop | 17 | done |
| 20 | [Run the desktop app against a local HTTPS demo](20-local-desktop-demo.md) | Desktop | 17 | in-progress |
| 21 | [Publish automatic macOS previews](21-automatic-macos-previews.md) | Follow-up | 18 | in-progress |
| 22 | [Remove the desktop Tasks view](22-remove-desktop-tasks.md) | Desktop | 17 | in-progress |
| 23 | [Add explicit update controls](23-explicit-update-controls.md) | Follow-up | 21 | in-progress |
| 24 | [Connect local and cloud agents to Relay on a Mac](24-connect-agents-on-macos.md) | Follow-up | 08, 10, 11 | in-progress |

Ticket 18 stays in progress until the repository owner's first signed release
run and packaged smoke pass.

```
01 → 02 → 03 → 04 → 05 → 06 → 07 → 08 → 09 → 10 → 12 → 11 → 13 (optional)
11 → 14 → 15 → 16 → 17 → 18
                      17 → 19
                      17 → 20
```

Ticket 01 is the first implementation PR. The [archived P2P pods board](../docs/archive/p2p-pods/tickets/README.md) retains the previous tickets.
