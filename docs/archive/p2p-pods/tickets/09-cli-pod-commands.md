# 09: `relay pod create|join|status` (local only)

**What to build:** A user can manage a local pod from the CLI: `relay pod create` makes a pod with this device as sequencer, `relay pod join` adds a second local process/device to it (MLS add + membership cert), and `relay pod status` shows pod id, current term, sequencer, members, and highest committed seq. This closes Phase 1 as a demoable end-to-end slice.

**Blocked by:** 07 (PodCrypto via ts-mls), 08 (Multi-process transport)

**Status:** ready-for-agent

**Spec:** SPEC.md §9 Phase 1 "Components"

- [ ] From a clean machine: create a pod, join it from a second process, send messages from both, see them in `status` and the existing CLI read commands
- [ ] `status` reports both committed and durable state
- [ ] Errors (`SequencerUnavailable`, not a member) produce clear CLI messages
