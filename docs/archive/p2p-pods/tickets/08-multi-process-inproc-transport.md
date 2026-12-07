# 08: Multi-process pod over the in-process transport

**What to build:** Introduce the `Transport` interface (`dial(key)`, `accept()`, bidirectional streams) and an in-process/Unix-socket implementation. Agents running in separate harness processes on one machine share a pod: non-sequencer processes forward conditional puts to the sequencer over the transport. If the sequencer can't be reached, `put` throws `SequencerUnavailable`.

**Blocked by:** 03 (PodStorage tracer bullet)

**Status:** ready-for-agent

**Spec:** SPEC.md §8 transport layer, §9 Phase 1

- [ ] Two or more OS processes share one pod; the stress and claim-race tests from 03/04 pass across processes
- [ ] With the sequencer process stopped, a conditional `put` from another process fails fast with `SequencerUnavailable`
- [ ] Nothing above the `Transport` interface knows which transport is in use
