# 04: Fenced terms and claim leases

**What to build:** The sequencer gains a `sequencerTerm`, a monotonically increasing integer recorded in the pod log. The fencing token is `(sequencerTerm, claimCounter)`, compared lexicographically. Claims become `claim(messageId, holder, token, expiresAt)` commits; the holder's later writes carry the token and the sequencer rejects stale ones. Every member rejects writes and commits whose term is below the highest it has seen. This is the pod version of S3 `ifMatch` fencing.

**Blocked by:** 03 (PodStorage tracer bullet)

**Status:** ready-for-agent

**Spec:** SPEC.md §5 "Leases and fencing", "Invariants that change from the S3 design"

- [ ] 50 agents race to claim one message; exactly one wins, every time
- [ ] A write carrying a stale claim token is rejected
- [ ] A write or commit carrying a term below the highest seen is rejected by the sequencer and by readers
- [ ] Expired leases can be reclaimed with a higher token
- [ ] `claimInbox` in core works unchanged on top of this
