# 01: Bring the Relay scaffold into this repo and add the pod-ready seams

**What to build:** This repo currently holds only the spec. Bring in the Relay Bun/TypeScript scaffold (`core`, `cli`, `mcp`, schema, conformance suite) so the existing S3 and local backends run and the 25 conformance tests pass here. Then add the backward-compatible seams the pod backend needs, without changing how any existing backend behaves:
- a new `SequencerUnavailable` error class next to `PreconditionError`
- an optional `storage.capabilities` object (for the later `append` / `sendProvisional` capabilities)
- optional message schema fields: `author: {device, agent, n}`, `sig`, `term`, `state: "provisional" | "committed"`

**Blocked by:** None (can start immediately)

**Status:** done

**Spec:** SPEC.md §2, §8

- [x] The Relay scaffold builds and runs under Bun in this repo
- [x] All existing conformance tests pass against the S3 (or mocked S3) and local backends
- [x] `SequencerUnavailable` exists and is exported alongside `PreconditionError`
- [x] The optional capabilities object and optional message fields exist; old messages without them still parse and validate
- [x] No behavioural change to existing backends (the conformance suite is unchanged)

## Verification

| Acceptance criterion | CI command and test |
|---|---|
| Scaffold builds and runs under Bun | `bun run typecheck` and `bun run build` in `verify`. `bun run test:functional` runs `CLI sends and reads messages across processes` and `MCP lists and calls Relay tools over stdio` on both backends. |
| Existing conformance cases pass on S3 and local | `bun run test:integration` runs all 25 storage conformance cases in `tests/integration/storage.test.ts` for each of the `local` and `s3` suites. |
| Public sequencer error | `bun run test:unit` runs `the public storage errors distinguish an unavailable sequencer from a failed condition`. |
| Optional capabilities and metadata with legacy parsing | `bun run test:unit` runs `storage implementations can selectively expose message capabilities`, `each pod metadata field can be supplied independently`, `committed pod metadata round-trips`, `a provisional message can carry an author position without a committed sequence` and `legacy messages round-trip without adding pod fields`. |
| Legacy backend behavior | `bun run test:integration` runs the unchanged storage conformance cases plus `legacy backends store and read messages without pod capabilities` on both backends. |
