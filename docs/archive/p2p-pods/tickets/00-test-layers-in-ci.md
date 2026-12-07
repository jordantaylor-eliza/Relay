# 00: Run all three test layers in CI

**What to build:** Use Bun's built-in test runner to prove Relay's acceptance criteria in CI. Run each layer as a separate package script and CI job:

- **Unit** (`tests/unit/`, `bun run test:unit`). Fast tests of pure core logic and pod contracts without I/O.
- **Integration** (`tests/integration/`, `bun run test:integration`). Tests of the storage backends and seams, including the existing conformance suite against SQLite and HTTP-mocked S3.
- **Functional** (`tests/functional/`, `bun run test:functional`). Tests that invoke the real Bun CLI and stdio MCP server as a user would, against local storage and HTTP-mocked S3.

Document the per-criterion Verification convention in the ticket README and apply it to ticket 01. TLA+ checking in CI and the ticket 15 partition harness are out of scope.

**Blocked by:** 01 (Scaffold and pod seams)

**Status:** done

**Spec:** SPEC.md §2, §8

- [x] The unit suite covers pure core logic and the pod-ready schema, error and capability contracts.
- [x] The integration suite preserves all 25 conformance cases on each backend and checks compatibility with the optional pod seams.
- [x] The functional suite drives CLI and MCP messaging, inbox claims and acknowledgements, and focus and lesson updates on both backends.
- [x] Each layer has its own Bun script and CI job. All three jobs must pass, and CI still checks types and builds the entrypoints.

## Verification

| Acceptance criterion | CI command and test |
|---|---|
| Unit coverage | `bun run test:unit` runs the core tests in `tests/unit/core.test.ts`, including `storage keys encode Unicode identifiers as a single reversible path segment`, and the pod contract tests in `tests/unit/pod-seams.test.ts`, including `each pod metadata field can be supplied independently`, `an unavailable sequencer has a default message and preserves its cause` and `storage implementations can selectively expose message capabilities`. |
| Integration coverage | `bun run test:integration` runs the complete `local` and `s3` suites in `tests/integration/storage.test.ts` plus `legacy backends store and read messages without pod capabilities` on both backends. |
| Functional coverage | `bun run test:functional` runs `CLI sends and reads messages across processes`, `MCP lists and calls Relay tools over stdio`, `CLI and MCP share inbox claims and acknowledgements` and `CLI and MCP share focus and lessons and reject stale etags` on both backends. |
| Independent CI jobs | `test (unit)`, `test (integration)` and `test (functional)` each run their matching script in the CI workflow. The `verify` job runs `bun run typecheck` and `bun run build`. |
