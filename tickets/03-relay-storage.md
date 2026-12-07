# 03 Implement local conditional storage

**What to build:** Implement `relay-storage` with a storage trait and a local JSON-file backend. Validate keys and implement conditional reads, etags, exclusive create, and atomic replace. Document the chosen etag and locking rules. Design locking and replacement for POSIX and Windows, and record where both have been exercised.

**Blocked by:** [02 (Define and validate the Rust schema)](02-relay-schema.md)

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#5-native-rust-behaviour-checklist)

- [ ] Create requires If-None-Match `*`. Conflicting create preserves the original object. Two independent writers racing to create the same key produce one winner.
- [ ] Replace requires a matching current etag and rejects missing or stale objects. Competing replacements with the same etag produce one winner, and readers see only whole bodies.
- [ ] A matching If-None-Match read returns not modified. Etags follow the documented rule for formatting-only changes.
- [ ] The write API requires a condition, and unsafe paths cannot escape the root.

## Verification

| Acceptance criterion | CI command and test |
| --- | --- |
| Create requires If-None-Match `*`. Conflicting create preserves the original object. Two independent writers racing to create the same key produce one winner. | `cargo test --workspace --locked` runs `conflicting_create_preserves_original` and `racing_create_has_one_winner`. |
| Replace requires a matching current etag and rejects missing or stale objects. Competing replacements with the same etag produce one winner, and readers see only whole bodies. | `cargo test --workspace --locked` runs `replace_requires_current_etag`, `racing_replace_has_one_winner`, and `readers_see_whole_objects_during_replace`. |
| A matching If-None-Match read returns not modified. Etags follow the documented rule for formatting-only changes. | `cargo test --workspace --locked` runs `matching_read_returns_not_modified` and `etag_follows_documented_formatting_rule`. |
| The write API requires a condition, and unsafe paths cannot escape the root. | `cargo test --workspace --locked` runs the compile-fail doctest on `Storage::put` and `unsafe_keys_are_rejected`. |
