# 14: Planned handover and manual takeover

**What to build:** Planned handover: the current sequencer writes `handover(term+1, to=D)` and stops; D starts at term+1. Failover: a lead/admin device signs `takeover(term+1)` after the lease timeout. In a 2-device pod this is always an explicit human or lead action, never automatic, because 2 nodes can't tell "peer down" from "link down". The CLI explains this clearly.

**Blocked by:** 04 (Fenced terms and claim leases), 11 (Sync protocol)

**Status:** ready-for-agent

**Spec:** SPEC.md §5 "Leases and fencing", §10 risk 3

- [ ] Planned handover with in-flight claims: after handover, the old holder's writes are rejected
- [ ] Manual takeover via CLI works only for a lead/admin and only after the lease timeout
- [ ] After takeover, the old sequencer (if it comes back) has its term-N writes rejected by every member
- [ ] Committed seq stays gap-free across both handover and takeover
