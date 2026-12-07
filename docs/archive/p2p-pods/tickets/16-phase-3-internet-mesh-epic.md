# 16: Phase 3: internet mesh (placeholder epic, split later)

**What to build:** Pods that work across the internet with no server the project runs. Split this into vertical tickets once Phase 2 is underway. Expected slices:
- Iroh with self-hosted or community `iroh-relay` (bearer-token auth); n0 public relays only for development
- Anchor role: an always-on member that is the preferred sequencer
- `relay mailbox`: a blind ciphertext store (Keet blind-peer style)
- Key rotation policy (periodic MLS self-updates)
- OpenMLS interop CI (MLS working-group interop runner)
- Optional: Nostr/Marmot-style mailbox adapter; Raft among ≥3 anchors for automatic failover

**Blocked by:** 15 (Partition test harness), 13 (Invite flow)

**Status:** needs-triage (not agent-ready until split)

**Spec:** SPEC.md §6, §9 Phase 3, §10

- [ ] Two devices behind different NATs connect directly (`conn.paths()` shows a direct path); relay fallback works when UDP is blocked
- [ ] A member offline for 7 days catches up from the mailbox alone
- [ ] A mailbox operator can't read content; a removed device gets nothing readable
- [ ] 10-device soak test across 3 networks
