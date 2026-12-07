# 01: Bring the Relay scaffold into this repo and add the pod-ready seams

**What to build:** This repo currently holds only the spec. Bring in the Relay Bun/TypeScript scaffold (`core`, `cli`, `mcp`, schema, conformance suite) so the existing S3 and local backends run and the 25 conformance tests pass here. Then add the backward-compatible seams the pod backend needs, without changing how any existing backend behaves:
- a new `SequencerUnavailable` error class next to `PreconditionError`
- an optional `storage.capabilities` object (for the later `append` / `sendProvisional` capabilities)
- optional message schema fields: `author: {device, agent, n}`, `sig`, `term`, `state: "provisional" | "committed"`

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Spec:** SPEC.md §2, §8

- [ ] The Relay scaffold builds and runs under Bun in this repo
- [ ] All existing conformance tests pass against the S3 (or mocked S3) and local backends
- [ ] `SequencerUnavailable` exists and is exported alongside `PreconditionError`
- [ ] The optional capabilities object and optional message fields exist; old messages without them still parse and validate
- [ ] No behavioural change to existing backends (the conformance suite is unchanged)
