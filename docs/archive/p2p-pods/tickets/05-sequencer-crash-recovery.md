# 05: Sequencer crash recovery

**What to build:** If the sequencer process dies mid-write and restarts, it rebuilds its state from its log and resumes so that committed thread `seq` never skips and is never reused. A seq exists only once its commit record is in the sequencer's log; anything in flight at the crash either committed or did not.

**Blocked by:** 04 (Fenced terms and claim leases)

**Status:** ready-for-agent

**Spec:** SPEC.md §5 (2), §9 Phase 1 "Proves it works"

- [ ] Test: kill the sequencer at random points during a concurrent write load, restart, continue; the final thread has no gaps and no duplicate seq
- [ ] Clients that were mid-`put` during the crash get either success or a retryable error, never a silent loss
- [ ] Claims and terms survive the restart
