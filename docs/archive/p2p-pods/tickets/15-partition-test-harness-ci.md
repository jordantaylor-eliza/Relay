# 15: Partition test harness in CI

**What to build:** A Jepsen-style harness runs the pod across two containers in CI, injecting partitions, latency, and loss (netem / iptables), and checks the pod invariants after each run: committed seq gap-free and never reused, exactly one claim winner, no stale-term writes accepted, logs converge after healing.

**Blocked by:** 12 (Provisional writes), 14 (Handover and takeover)

**Status:** ready-for-agent

**Spec:** SPEC.md §9 Phase 2 "Proves it works"

- [ ] Harness runs on every PR (or nightly, if too slow; document the choice)
- [ ] Scenarios cover: partition during writes, partition during claim race, handover under partition, takeover then old sequencer returns
- [ ] An invariant violation fails CI with a reproducible seed/log
