# 03: Tracer bullet: PodStorage with an in-process sequencer

**What to build:** A new `PodStorage` backend implementing the existing `Storage` interface (`get/head/put(condition)/list`) on top of an in-process sequencer. Reads come from the local materialized view (`etag = hash(committed value)`). `put` with `ifNoneMatch:"*"` or `ifMatch` goes to the sequencer, which checks the condition against its view, appends a `commit` entry to its device log, and returns the new etag, or a `PreconditionError` core already handles. With `RELAY_BACKEND=pod`, `core`, `cli`, and `mcp` work unchanged. No encryption, no network, no fencing yet.

**Blocked by:** 01 (Scaffold and pod seams), 02 (Signed device log)

**Status:** ready-for-agent

**Spec:** SPEC.md §8, §9 Phase 1

- [ ] `RELAY_BACKEND=pod` selects PodStorage
- [ ] All existing conformance tests pass against PodStorage without modification
- [ ] Every committed write is a `commit` entry in the sequencer's signed log
- [ ] Stress test: 20 concurrent agents each send 1,000 messages to one thread → seq 1..20,000, no gaps, no duplicates
- [ ] `get` exposes `committedSeq` alongside the etag
