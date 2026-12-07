# 13: Invite flow

**What to build:** A pod member generates an invite (ticket string and QR code) containing the pod id, the sequencer key, and what's needed for key-package exchange. The new device redeems it, receives an MLS Welcome, gets a device cert recorded in the membership log, and starts syncing. New members get the context pack, not raw history (MLS gives no access to earlier epochs).

**Blocked by:** 11 (Sync protocol)

**Status:** ready-for-agent

**Spec:** SPEC.md §9 Phase 2, §10 risk 7

- [ ] A second device on the LAN joins a pod from an invite and can read and write new messages
- [ ] An invite can't be reused after redemption, or expires (pick one and document it)
- [ ] The new member receives the context pack and cannot decrypt pre-join epochs
