# 06: Membership: person→device certs, agent delegations, lead role grants

**What to build:** The pod log records who may do what. A person key signs a cert per device. A device (harness) signs agent delegations `{agentId, deviceKey, scopes, expiry}`; every message carries `from=agentId` plus the device signature. A signed lead role grant gates `focus.md` and lesson promotion. The sequencer enforces all of this on write, and every reader re-checks it on read. Revoking an agent is an authorization step: the sequencer rejects its writes.

**Blocked by:** 03 (PodStorage tracer bullet)

**Status:** ready-for-agent

**Spec:** SPEC.md §4 "Identity model"

- [ ] A write from an agent without a valid, unexpired delegation is rejected
- [ ] After revoking an agent, its next write is rejected
- [ ] `focus.md` and lesson writes require a valid lead grant; non-leads get rejected
- [ ] A reader given a log containing a forged or unauthorized write flags it
- [ ] Removing a device's cert does not change the person's identity
