# 11: Sync protocol

**What to build:** Devices replicate the pod: pull each author's log "after N" on connect, then receive live pushes of new entries and sequencer commits. Every member holds the whole pod. Entries are verified (signature, hash chain, membership, term) before being applied. A write counts as durable once replicated to k members (default k=2 when ≥2 are online).

**Blocked by:** 07 (PodCrypto via ts-mls), 10 (Iroh transport)

**Status:** ready-for-agent

**Spec:** SPEC.md §6 "Peer caching", §9 Phase 2

- [ ] Two devices that wrote independently converge to identical logs (hash compare)
- [ ] A device that was offline catches up on reconnect with no missing or duplicate entries
- [ ] Invalid entries (bad signature, stale term, non-member) are rejected and not re-served
- [ ] Durable vs committed state is reported per write
