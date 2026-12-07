# 02: Signed, hash-linked device log

**What to build:** A single device can keep its own append-only log: each entry is signed with the device's Ed25519 key and hash-linked to the previous one. Anyone holding the log and the device public key can verify the whole chain and detect tampering, reordering, or gaps. An entry's position is the author sequence `n`, which is always gap-free and works offline. This is the replication substrate for every later ticket (Hypercore-style, written in TS, not a Holepunch dependency).

**Blocked by:** 01 (Scaffold and pod seams)

**Status:** ready-for-agent

**Spec:** SPEC.md §1 "Content replication", §5 "What gap-free can realistically mean" (1)

- [ ] Appending returns the entry with its author sequence `n`, hash, and signature
- [ ] Verification accepts an intact log and rejects a log with a modified entry, a removed entry, a reordered entry, or a bad signature
- [ ] "Entries after N" can be read efficiently (sync in ticket 11 depends on it)
- [ ] The log survives a process restart (persisted, then re-verified on load)
- [ ] Entry format is documented in the ticket PR, since later phases carry it forward
