# 10: Iroh transport plus a Bun CI job

**What to build:** An Iroh implementation of the `Transport` interface via `@number0/iroh`, dialing by device public key (the Ed25519 device key is the Iroh `EndpointId`). Phase 2 runs with relays disabled plus mDNS/local discovery. Because Bun isn't officially supported by the bindings, add a CI job that exercises the napi binding under Bun on Linux and macOS. js-libp2p stays the documented fallback behind the same interface (not built in this ticket).

**Blocked by:** 08 (Multi-process transport)

**Status:** ready-for-agent

**Spec:** SPEC.md §3, §10 risk 1

- [ ] Bun-to-Bun Iroh bidirectional stream between two processes, and between two machines on a LAN
- [ ] Peers find each other via local discovery with relays disabled
- [ ] The pod tests from 08 pass with the Iroh transport swapped in
- [ ] CI job runs the binding under Bun on Linux and macOS and fails loudly if it breaks
