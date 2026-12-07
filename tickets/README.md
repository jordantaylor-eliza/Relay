# Tickets: Relay pods

Tickets for building the P2P pod backend described in [`docs/SPEC.md`](../docs/SPEC.md). Each ticket lists its dependencies.

## How to use

- **Pick up work** from the frontier: any ticket whose blockers are all `done`.
- **Status values:** `needs-triage` → `ready-for-agent` → `in-progress` → `done`. Update the `Status:` line in the ticket file *and* the table below.
- **Check off** acceptance criteria in the ticket as they land. A ticket is `done` only when every box is checked.
- **New tickets:** next free number, same template (What to build / Blocked by / Status / Spec / acceptance checkboxes / Verification).

## Verification

For every acceptance checkbox, add a matching entry under the ticket's `## Verification` heading. Name the CI command and the exact test or named suite that proves the criterion. For build and workflow criteria, name the CI job or step as well. Check the box once its verification passes in CI.

## Board

| # | Ticket | Phase | Blocked by | Status |
|---|---|---|---|---|
| 00 | [Run all three test layers in CI](00-test-layers-in-ci.md) | 1 | 01 | done |
| 01 | [Bring in the Relay scaffold and add the pod seams](01-scaffold-and-pod-seams.md) | 1 | none | done |
| 02 | [Signed, hash-linked device log](02-signed-device-log.md) | 1 | 01 | ready-for-agent |
| 03 | [Tracer bullet: PodStorage with in-process sequencer](03-podstorage-tracer-bullet.md) | 1 | 01, 02 | ready-for-agent |
| 04 | [Fenced terms and claim leases](04-fenced-terms-and-claim-leases.md) | 1 | 03 | ready-for-agent |
| 05 | [Sequencer crash recovery](05-sequencer-crash-recovery.md) | 1 | 04 | ready-for-agent |
| 06 | [Membership: certs, delegations, lead role](06-membership-certs-delegations-roles.md) | 1 | 03 | ready-for-agent |
| 07 | [PodCrypto via ts-mls](07-podcrypto-mls.md) | 1 | 06 | ready-for-agent |
| 08 | [Multi-process pod over the in-process transport](08-multi-process-inproc-transport.md) | 1 | 03 | ready-for-agent |
| 09 | [`relay pod create\|join\|status`](09-cli-pod-commands.md) | 1 | 07, 08 | ready-for-agent |
| 10 | [Iroh transport plus Bun CI](10-iroh-transport-and-bun-ci.md) | 2 | 08 | ready-for-agent |
| 11 | [Sync protocol](11-sync-protocol.md) | 2 | 07, 10 | ready-for-agent |
| 12 | [Provisional writes while partitioned](12-provisional-writes-while-partitioned.md) | 2 | 11 | ready-for-agent |
| 13 | [Invite flow](13-invite-flow.md) | 2 | 11 | ready-for-agent |
| 14 | [Planned handover and manual takeover](14-handover-and-takeover.md) | 2 | 04, 11 | ready-for-agent |
| 15 | [Partition test harness in CI](15-partition-test-harness-ci.md) | 2 | 12, 14 | ready-for-agent |
| 16 | [Phase 3: internet mesh (epic)](16-phase-3-internet-mesh-epic.md) | 3 | 13, 15 | needs-triage |

## Dependency graph

```
01 → 00
01 → 02 → 03
03 → 04 → 05
03 → 06 → 07
03 → 08 → 10
07 + 08 → 09
07 + 10 → 11
11 → 12, 13
04 + 11 → 14
12 + 14 → 15
13 + 15 → 16
```

**Current frontier:** 02.
**Parallel lanes after 03:** {04 → 05}, {06 → 07}, {08 → 10}.
