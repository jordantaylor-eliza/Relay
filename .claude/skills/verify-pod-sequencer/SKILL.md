---
name: verify-pod-sequencer
description: Model-check the Relay pod sequencer design (gap-free thread seq, single-winner claim leases, term/token fencing, planned handover, manual takeover, crash restart) with TLA+/TLC. Use when a change touches docs/SPEC.md sections 5, 8 or 9, tickets 03, 04, 05, 12 or 14, or (once it exists) the pod sequencer, device log, sync or PodStorage put path; also before claiming those tickets' safety criteria are met, and when asked whether a sequencer/handover/takeover/fencing change is safe.
---

# Verify the pod sequencer

`verification/pod-sequencer/` holds a TLA+ model of the pod sequencer **as designed in `docs/SPEC.md`**, and a script that runs the TLC model checker over every order of steps within small bounds. There is no implementation yet, so the model is written from the spec. Once the code lands, re-point the model at the code (see "When code lands").

## Sync point

- **Last confirmed against:** commit `99263f2` (docs/SPEC.md and tickets/ as of that commit).
- Move this commit forward only after you have reread the covered sections and tickets (table below) at the new commit and confirmed every model action and its cite still match. If something no longer matches, update the model first (see "Updating the model"), then move the commit.
- To see whether anything covered changed since the sync point:
  ```sh
  git diff 99263f2 -- docs/SPEC.md tickets/03-* tickets/04-* tickets/05-* tickets/12-* tickets/14-*
  ```
  An empty diff, and no new sequencer code, means the model is still current.

## Coverage

| Model part (`PodSequencer.tla`) | Encodes (docs/SPEC.md) | Ticket |
|---|---|---|
| `Put` | §8 "put(key, body, cond): send {key, body, cond, term} to the sequencer. It checks cond against its view, appends a commit entry to its log". §2 sendMessage probes `highestSeq+1` with `ifNoneMatch:"*"` (`AssignMode=probe`). §5 (2) / §8 "later optimization" `appendThread` (`AssignMode=append`). | 03, 04 |
| `Claim` | §5 "Claim lease = claim(messageId, holder, token, expiresAt) committed by the sequencer"; fencing token `(sequencerTerm, claimCounter)` compared lexicographically | 04 |
| `ClaimWrite` | §5 "The holder's later writes carry the token, and the sequencer rejects stale tokens" | 04, 14 |
| `TermOK`, `ActiveSeq`, member side of `Replicate` | §5 "Every member rejects writes and commits carrying a term below the highest it has seen"; §5 Invariants "Only the current-term sequencer CASes" | 04 |
| `Replicate` | §6 "every member replicates the pod", "entries after N per author log plus sequencer commits"; §1 per-device signed, hash-linked logs | 02, 11 |
| `Handover` | §5 "(a) planned: the current sequencer writes handover(term+1, to=D) and stops; D starts at term+1" | 14 |
| `Takeover` | §5 "(b) failover: a lead/admin device ... signs takeover(term+1) after the lease timeout"; §5 (2) "picks up from the highest seq replicated to any reachable member" | 14 |
| `Crash`, `Restart` | §5 (2) "a seq only exists once its commit record is in the sequencer's log"; §9 Phase 1 "Kill the sequencer process mid-write, restart it"; ticket 05 "rebuilds its state from its log" | 05 |
| `Cut`, `Heal` | §9 Phase 2 "Cut the network ... Heal it"; §10 risk 3 | 12, 15 |
| `CausalApply` flag | Not in the spec. An interpretation the spec needs (see findings 4-5): a member holds back an entry of term t until it has applied the start of t, and holds back a handover/takeover until it has every entry its author had. | 11, 14 |

### Properties

Each property is one invariant in `PodSequencer.tla`.

| Invariant | Plain statement | Harm if broken | Spec |
|---|---|---|---|
| `NoSeqReuse` | No thread seq is ever committed for two different messages. | Two agents are told their message is seq 7; history forks. | §5 (2) "never reused" |
| `NoGap` | The committed seqs are always exactly 1..n. | Readers wait forever for a seq that will never exist. | §5 (2) "gap-free ... never skips" |
| `SingleHolder` | Two different holders never hold unexpired claims on the same message at once. | Two agents work the same inbox item. | §1, §5 single-winner claims; §9 "exactly one wins" |
| `FencedWrites` | A sequencer accepts a holder's write only if it carries the newest token ever granted for that message. | A holder whose claim was superseded still completes the work. | §2 "a stale holder's writes must be rejected"; §5 |
| `StaleTermRejected` | No device accepts a write or commit carrying a term below the highest term it has seen. | Old-term writes slip back in after a handover. | §5 "Every member rejects ..." |
| `ViewsAgree` | No two members (or one member) hold different messages at the same seq. | Members' threads differ; Phase 2's "identical logs" check fails. | §9 Phase 2 |
| `CommittedNeverDropped` | No member ever rejects a commit made by the sequencer of the then-current term. | A committed message is permanently missing on that member. | §5 "A write is committed once it's in the sequencer's log" |
| `OneSequencerPerTerm` | Each term has exactly one sequencer. | Two sequencers share a term, so term fencing cannot tell them apart. | §1, §5 "one designated sequencer", "term = fencing epoch" |

## How to run

Prerequisites: a JDK (`brew install openjdk`; the script finds `/opt/homebrew/opt/openjdk/bin/java`, or set `JAVA=/path/to/java`). The script downloads TLA+ tools **v1.7.4** (`tla2tools.jar`, SHA-256 pinned in `fetch-tla2tools.sh`) into the gitignored `tools/` folder.

```sh
verification/pod-sequencer/run.sh            # every check, about 30 s
verification/pod-sequencer/run.sh base       # only checks whose id starts with "base"
verification/pod-sequencer/run.sh --list     # the check table
verification/pod-sequencer/run.sh --adhoc PASS "NoGap" "DEV=3 MaxMsgs=3"   # one exploratory check
```

Do not run two copies at once: each run clears `out/states/`.

Each row prints EXPECT, GOT and OK. The script exits 0 only if every row's outcome matches its expectation. A FAIL row writes `out/<id>.trace` (the counterexample, one step per line, in the spec's words) and `out/<id>.log` (the full TLC output with every variable).

The check groups, defined in the `CHECKS` table in `run.sh`:

- `base-*`: the spec plus `CausalApply`, no takeover. Every property must PASS.
- `asis-*`: the spec as written (takeover on, literal term rule). The properties that still PASS there.
- `finding-*`: the spec as written, expected to FAIL. Each is a finding listed below. They stay FAIL until the spec changes.
- `mut-*`: a base config with one spec rule removed (`Mut=...`). Each must FAIL; this shows the property is able to fail and names the rule that guards it.

| Mutation (`Mut`) | Rule removed | Property that catches it |
|---|---|---|
| `noPrecondition` | §8 "checks cond against its view" | `NoSeqReuse` |
| `restartFromPeers` | ticket 05 "rebuilds its state from its log" (rebuilds only from what peers hold) | `NoSeqReuse` |
| `allocWithoutCommit` | §5 (2) "a seq only exists once its commit record is in the sequencer's log" | `NoGap` |
| `handoverNoStop` | §5 "writes handover(term+1, to=D) and stops" | `OneSequencerPerTerm`, `ViewsAgree` |
| `handoverDirect` | §5 D starts from the handover entry in the log (here D is told directly) | `CommittedNeverDropped` |
| `noTermCheck` | §5 "Every member rejects writes and commits carrying a term below the highest it has seen" | `StaleTermRejected` |
| `noTokenCheck` | §5 "the sequencer rejects stale tokens" | `FencedWrites` |
| `noLeaseCheck` | §5 claim lease (claim only when no unexpired claim) | `SingleHolder` |

## Reading a result

- **All OK:** nothing to do. If you changed covered material, move the sync commit (above) once you have confirmed the model matches.
- **A `base-*` or `asis-*` row FAILs:** read `out/<id>.trace`. For each step, find the spec sentence (Coverage table) that allows it.
  - If every step is something the spec allows, **it is a real bug in the design**. Report it with the trace and the spec sentence that allows the bad step. Do not change the property, the bounds or the expectation to make it pass.
  - If a step is something the spec forbids (for example a member accepts an entry the spec says it rejects, or a device acts as sequencer without a handover), **it is a modelling error**. Fix the action in `PodSequencer.tla`, rerun everything, and confirm all `mut-*` rows still FAIL.
- **A `finding-*` row PASSes:** either the spec was changed to fix that finding (good: update the model to the new spec text, change the row to `base-*`/PASS, and update the findings list below), or the model lost the behaviour that produced it (a modelling error: compare with the trace recorded below).
- **A `mut-*` row PASSes:** the property no longer depends on that rule, or the mutation no longer reaches the code it removes. Treat the property as unverified until you have understood why.
- **GOT = ERROR:** TLC did not finish. Open `out/<id>.log`; usually a parse or semantic error in the `.tla` file, a missing JDK, or the state space outgrew the bounds.

## Updating the model when a change is intentional

1. Find the spec sentence or ticket that changed, and the action(s) that encode it (Coverage table).
2. Edit the action. Keep its comment quoting the new spec text and the ticket.
3. If the change removes or adds a guard, add or update a `mut-*` row that removes the new guard, and confirm it FAILs.
4. If the change fixes a finding, flip that `finding-*` row to a `base-*` PASS row and remove it from the findings list. If it creates a new FAIL, record it as a finding with its trace; do not weaken the property.
5. Run `run.sh`; every row must be OK. Keep the default run under about a minute (check the STATES and SECS columns); if it grows, shrink bounds in the affected rows and update "Bounds" below.
6. Update this skill (coverage, findings, bounds) and move the sync commit.

### When code lands

The model is spec-level today. When tickets 03-05 and 14 are implemented, re-point it at the code: for each action, write the file and function that performs it next to the SPEC cite (likely `pod/sequencer`, `pod/log`, `pod/sync` and `PodStorage.put`, per SPEC §8), check that each action is one atomic step in the code (in particular that the condition check and the commit append in `Put` happen without another write in between, and whether the ack to the client is sent before or after the log append), and change the sync point to the code commit. Any place where the code is atomic in fewer steps than the model, split the action.

## Findings (spec as written, commit 99263f2)

The `finding-*` rows reproduce each one. Steps are the trace TLC prints.

1. **Takeover reuses a committed seq** (`finding-takeover-reuse`, `NoSeqReuse`; also `finding-takeover-views`). 2 devices, the lead takes over only when the sequencer really is down:
   1. d1 (sequencer, term 1) commits seq 1 = message 1.
   2. d1 crashes before d2 has replicated that commit.
   3. Lead d2 signs takeover(term 2).
   4. d2 (sequencer, term 2) commits seq 1 = message 2.

   At fault: §5 (2) "the next one picks up from the highest seq replicated to any reachable member", together with "A write is committed once it's in the sequencer's log". A commit that only the crashed sequencer holds is committed but invisible to the takeover. `finding-takeover-views` shows the other direction: d1 crashes, d2 takes over and commits seq 1, d1 restarts as term-1 sequencer (it has not seen term 2) and commits a different seq 1 (see finding 3 for why it resumes).
2. **Takeover drops a committed message** (`finding-takeover-drop`, `CommittedNeverDropped`). Same start: d1 commits seq 1 and 2, crashes, d2 signs takeover(term 2), d1 restarts, d2 receives d1's term-1 commit seq 1 and rejects it (term 1 below highest seen 2). At fault: §5 "Every member rejects ... commits carrying a term below the highest it has seen" makes legitimate pre-takeover commits unrecoverable.
3. **Old sequencer keeps serving the old term after takeover** (`finding-takeover-split`, `FencedWrites`; `finding-takeover-2claims`, `SingleHolder`; `finding-partition-split` without any crash):
   1. d1 (sequencer, term 1) commits claim(msg, holder=d1, token=(1,1), expiresAt=1).
   2. d1 crashes; lead d2 signs takeover(term 2).
   3. d1 restarts and rebuilds from its log as sequencer for term 1 (it has not yet seen term 2).
   4. d2 (sequencer, term 2) commits claim(msg, holder=d2, token=(2,1)) while d1's lease is unexpired.
   5. d1 accepts holder d1's write with token (1,1).

   At fault: §5 gives the old sequencer no rule to stop (no lease self-expiry, no check for a newer term on restart); "Every member rejects ..." protects only members that have already seen the new term. Ticket 05 "Claims and terms survive the restart" makes the restarted d1 resume term 1.
4. **Two sequencers for the same term** (`finding-term-collision`, `OneSequencerPerTerm`, 3 devices):
   1. d1 (sequencer, term 1) writes handover(term 2, to=d3).
   2. d1 crashes before lead d2 has the handover entry.
   3. d2 signs takeover(term 2).

   At fault: §5 "signs takeover(term+1)" takes term+1 from the lead's own view, which can lag a handover.
5. **Literal term rule drops commits on a third member** (`finding-late-commit`, `CommittedNeverDropped`, 3 devices, planned handover only):
   1. d1 commits seq 1, writes handover(term 2, to=d2); d2 receives both and starts at term 2.
   2. d2 commits seq 2.
   3. d3 receives d2's seq 2 (term 2) before d1's seq 1, then rejects seq 1 (term 1 below highest seen 2).

   At fault: §5 "Every member rejects writes and commits carrying a term below the highest it has seen" applied per entry as it arrives, with per-author logs synced independently (§6). `CausalApply=TRUE` (hold entries back until their term's start and the start's dependencies are applied) removes this; the spec does not say it.
6. **Chained handover reuses seq** (`finding-handover-chain`, `NoSeqReuse`, 3 devices): d1 commits seq 1, hands over to d2; d2 receives it and hands over to d3; d3 receives d2's handover before d1's log and starts at term 3 with no commits, then commits seq 1 again. At fault: §5 "D starts at term+1" does not require D to hold the full thread first. Also removed by `CausalApply=TRUE`.

What holds: with `CausalApply=TRUE` and no takeover (planned handover, crash/restart, partitions), all eight properties hold in both assignment modes (`base-*`), and the literal reading is enough for a 2-device pod without takeover (`base-literal-2dev`). Even with takeover, `NoGap` and `StaleTermRejected` hold (`asis-*`).

## Bounds and assumptions

- Devices: 2 or 3 (`d1` sequencer for term 1, `d2` the lead). Terms up to 3 (2 in some finding rows); up to 3 thread messages; up to 3 claims on one message; clock up to 3 ticks; claim lease 1 tick. Seq and claim checks run in separate configs to keep the state space small (claims with 3 devices took 4 minutes, so claims use 2).
- Default run: 25 rows, the largest 419,632 distinct states (`base-seq-append`); about 30 s on a 15-core Mac with JDK 27.
- Larger as-is runs done once by hand (not in the default run): with 3 devices, MaxTerm 3, MaxMsgs 2, takeover and the literal rule, `NoGap` and `StaleTermRejected` pass in probe mode (5.3 M states, about 1 min each); claims with 3 devices pass in `base` bounds MaxClaims 3 / MaxTime 2 (21 M states, 4 min).
- Clocks are perfect (no skew). This favours the spec.
- "After the lease timeout" is modelled as "the lead cannot reach the sequencer it knows of"; `TakeoverOnlyIfSeqDown=TRUE` (default) further requires it to really be down. The spec defines no sequencer-lease renewal or self-fencing, so none is modelled.
- The spec does not say who becomes sequencer after takeover; the model makes the signing lead the sequencer.
- Each put/claim is one RPC and one atomic step (check + append). Crashes happen between steps.
- Messages from the network may be delayed or lost via partitions; they are not corrupted or forged (signatures, MLS and membership are out of scope).

## Not covered

- Provisional writes (§5 (3), ticket 12) and their later commit; dedup by message `id`.
- Durability to k members (§5 Invariants), anchors, majority takeover with ≥3 anchors (§5, Phase 3), Raft.
- Liveness (that a seq eventually commits, that members eventually converge).
- Clock skew, membership changes, MLS, signatures, invites.
- Other conditional-put keys (focus.md, lessons) beyond the thread seq and one claimable message.
- Anything beyond the bounds above.
