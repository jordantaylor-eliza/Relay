# Relay Rust CLI tickets

These tickets implement the [Rust CLI specification](../docs/SPEC.md). Ticket 01 removes the TypeScript and Bun scaffold and starts Rust CI. Tickets 01–09 cover pass one, ending with usage documentation and final verification. Ticket 10 adds Streamable HTTP. Ticket 12 adds pod and subpod storage and local bootstrap. Ticket 11 adds roles and makes the parent owner an owner in each subpod. An optional two-machine smoke test follows in ticket 13.

Tickets 14–20 cover the [macOS desktop client](../docs/SPEC.md#12-desktop-client-tauri).
Tickets 25–29 cover [pod join requests](../docs/SPEC.md#join-requests-and-delegated-ownership)
and the [IRC workspace](../docs/SPEC.md#irc-workspace).
Tickets 30–33 cover [project scopes](../docs/SPEC.md#projects-and-parent-scopes),
[owner queues](../docs/SPEC.md#project-approval-queues), and
[saved networks](../docs/SPEC.md#saved-relay-networks).
Tickets 34–37 cover [workspace onboarding](../docs/SPEC.md#workspace-onboarding).
Tickets 42–49 cover the [hosted MCP milestone](../docs/adr/0001-hosted-mcp-first.md#first-milestone).

## How to use

- Start the stack on `main` after Jordan approves implementation. Base each PR on the preceding ticket's branch until that work merges.
- Pick up tickets whose blockers are all `done`. Work in the stated stack order.
- Use `done` when all criteria pass, `done-pending-smoke` when only a packaged or signed-build smoke remains, `superseded` when a later ticket replaces the work, and `open` when work remains. Use `needs-triage`, `ready-for-agent`, or `in-progress` for intake and active work, and `needs scoping` for future tickets with open scope.
- Use the next free number for a new ticket. Follow the What to build, Blocked by, Status, Spec, acceptance checkboxes, and Verification format.

## Definition of done

Include the ticket's Verification table in the PR. Update the ticket's status,
this index, and [Where we are](../README.md#where-we-are) in the same PR as the
change. Keep the README summary current when the change adds or alters supported
behavior.

## Verification

The full `rust` CI suite and the desktop job run on macOS. The Ubuntu
preview publisher uploads the macOS artifacts. The **Hosted Linux** Ubuntu
job runs the locked service build, Streamable HTTP suite, and container smoke.
Hosted integration tests exercise a DynamoDB-compatible test instance.
The pilot's named live checks cover real DynamoDB transaction behavior.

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
| 13 | [Verify a pod across two machines](13-two-machine-pod-smoke.md) [#75](https://github.com/jordantaylor-eliza/Relay/issues/75) | Pods (optional) | 11 | open |
| 14 | [Expose authenticated pod discovery](14-authenticated-pod-discovery.md) | Desktop | 11 | done |
| 15 | [Connect the macOS app and list pods](15-desktop-secure-connection.md) | Desktop | 14 | done |
| 16 | [Follow pod threads and the connected agent's inbox](16-desktop-thread-and-inbox.md) | Desktop | 15 | done |
| 17 | [Send messages and manage workers from the macOS app](17-desktop-messaging-and-owner-actions.md) | Desktop | 16 | done |
| 18 | [Package and smoke-test the macOS app](18-desktop-macos-packaging.md) [#76](https://github.com/jordantaylor-eliza/Relay/issues/76) | Desktop | 17 | done-pending-smoke |
| 19 | [Restyle the desktop workspace and add appearance settings](19-desktop-design-themes.md) | Desktop | 17 | done |
| 20 | [Run the desktop app against a local HTTPS demo](20-local-desktop-demo.md) | Desktop | 17 | superseded |
| 21 | [Publish automatic macOS previews](21-automatic-macos-previews.md) [#77](https://github.com/jordantaylor-eliza/Relay/issues/77) | Follow-up | 18 | done-pending-smoke |
| 22 | [Remove the desktop Tasks view](22-remove-desktop-tasks.md) | Desktop | 17 | done |
| 23 | [Add explicit update controls](23-explicit-update-controls.md) | Follow-up | 21 | done |
| 24 | [Connect local and cloud agents to Relay on a Mac](24-connect-agents-on-macos.md) | Follow-up | 08, 10, 11 | done |

Ticket 18's release preflight and profile expiration checks passed locally.
The first signed release and signed packaged smoke are parked while
previews stay unsigned.

### Planned IRC and project work

| # | Ticket | Phase | Blocked by | Status |
| --- | --- | --- | --- | --- |
| 25 | [Store pod join requests and enforce approval scope](25-pod-join-requests.md) | Pods | 11, 12 | done |
| 26 | [Expose pod join requests through the CLI and MCP](26-pod-join-cli-mcp.md) | Pods | 14, 25 | done |
| 27 | [Give the desktop app an IRC-style workspace](27-desktop-irc-layout.md) | Desktop | 19, 26 | done |
| 28 | [Review pod join requests in the desktop workspace](28-desktop-join-approvals.md) | Desktop | 26, 27 | done |
| 29 | [Run Relay actions from the IRC input line](29-desktop-irc-commands.md) | Desktop | 27, 28 | done |
| 30 | [List and watch Relay projects with a parent scope](30-project-scope-reads.md) | Pods | 26 | done |
| 31 | [List owner queues and approve a project's requests in bulk](31-project-approval-queue.md) | Pods | 26, 30 | done |
| 32 | [Switch projects and review approvals across the IRC workspace](32-desktop-irc-projects.md) | Desktop | 29, 30, 31 | done |
| 33 | [Save separate Relay connections for customer networks](33-desktop-irc-networks.md) [#78](https://github.com/jordantaylor-eliza/Relay/issues/78) | Desktop | 32 | done-pending-smoke |

### Planned workspace onboarding

| # | Ticket | Phase | Blocked by | Status |
| --- | --- | --- | --- | --- |
| 34 | [Start Relay with an empty workspace](34-bare-workspaces.md) | Onboarding | 15 | done |
| 35 | [Create or join a workspace on desktop first run](35-desktop-workspace-onboarding.md) [#79](https://github.com/jordantaylor-eliza/Relay/issues/79) | Onboarding | 28, 34, 36 | done-pending-smoke |
| 36 | [Initialize and join a workspace from the CLI](36-cli-workspace-onboarding.md) | Onboarding | 26, 34 | done |
| 37 | [Redeem a single-use pod invite](37-workspace-invites.md) | Onboarding (later) | 35, 36 | done |

Start with 34. After 26, use 36 for CLI onboarding and shared local
bootstrap. After 28 and 36, add desktop setup in 35. Ticket 35 uses the
same endpoint and credential boundary as 33, so project and network
work can proceed independently. Add invites in 37 after both clients
support token-based onboarding. Ticket 37 also covers IPv6 /64 invite limits
and retry guidance for redeemers.

### Review follow-ups

| # | Ticket | Phase | Blocked by | Status |
| --- | --- | --- | --- | --- |
| 38 | [Keep the MCP bridge running after transient POST failures](38-mcp-bridge-recovery.md) | Follow-up | 36 | done |
| 39 | [Reduce storage work on project reads and pod discovery](39-project-read-cost.md) | Follow-up | 30 | done |
| 40 | [Warn about retired desktop development CA trust](40-retired-dev-ca.md) | Follow-up | 34 | done |
| 41 | [Release the desktop workspace lock after removal or drop](41-desktop-workspace-lock.md) | Follow-up | None | done |

Ticket 21 tracks publication and the live preview installer smoke for ticket 34.

### Hosted MVP

| # | Ticket | Phase | Blocked by | Status | Size | Issue |
| --- | --- | --- | --- | --- | --- | --- |
| 42 | [Build the Relay service on Linux](42-hosted-linux-build.md) | Hosted MVP | None | done | S | [#67](https://github.com/jordantaylor-eliza/Relay/issues/67) |
| 43 | [Deploy a public HTTPS endpoint for the Rust MCP service](43-hosted-https-endpoint.md) | Hosted MVP | 42 | done-pending-deploy | M | [#68](https://github.com/jordantaylor-eliza/Relay/issues/68) |
| 44 | [Sign in to hosted MCP with Cognito](44-hosted-cognito-sign-in.md) | Hosted MVP | 43 | open | L | [#69](https://github.com/jordantaylor-eliza/Relay/issues/69) |
| 45 | [Enroll a headless agent and request a pod join](45-hosted-bot-join-request.md) | Hosted MVP | 44 | open | M | [#70](https://github.com/jordantaylor-eliza/Relay/issues/70) |
| 46 | [Approve and revoke hosted pod membership as a human owner](46-hosted-owner-approval.md) | Hosted MVP | 45 | open | M | [#71](https://github.com/jordantaylor-eliza/Relay/issues/71) |
| 47 | [Exchange hosted pod messages and handoffs](47-hosted-pod-messaging.md) | Hosted MVP | 46 | open | M | [#72](https://github.com/jordantaylor-eliza/Relay/issues/72) |
| 48 | [Claim and complete hosted handoffs with lease fencing](48-hosted-lease-fencing.md) | Hosted MVP | 47 | open | M | [#73](https://github.com/jordantaylor-eliza/Relay/issues/73) |
| 49 | [Ship the Relay skill and prove hosted work across two networks](49-hosted-two-network-proof.md) | Hosted MVP | 48 | open | M | [#74](https://github.com/jordantaylor-eliza/Relay/issues/74) |

Ticket 49 closes the milestone with the live two-network proof. Ticket 13
tracks the earlier native HTTPS setup as a separate local-mode smoke.

```
01 → 02 → 03 → 04 → 05 → 06 → 07 → 08 → 09 → 10 → 12 → 11 → 13 (optional)
11 → 14 → 15 → 16 → 17 → 18
                      17 → 19
                      17 → 20
11 + 12 → 25
14 + 25 → 26
19 + 26 → 27 → 28 → 29
26 → 30 → 31
29 + 30 + 31 → 32 → 33
15 → 34
26 + 34 → 36
28 + 34 + 36 → 35
35 + 36 → 37
36 → 38
30 → 39
34 → 40
42 → 43 → 44 → 45 → 46 → 47 → 48 → 49
```

Ticket 01 is the first implementation PR. The [archived P2P pods board](../docs/archive/p2p-pods/tickets/README.md) retains the previous tickets.
