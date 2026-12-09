# 03 Implement local conditional storage

**What to build:** Implement `relay-storage` with a storage trait and a local JSON-file backend. Validate keys and implement conditional reads, etags, exclusive create, and atomic replace. Document the chosen etag and locking rules. Design locking and replacement for POSIX and Windows. The suite ran on macOS. [Ticket 24](24-connect-agents-on-macos.md) limits supported platforms to macOS, and Windows remains unverified.

**Blocked by:** [02 (Define and validate the Rust schema)](02-relay-schema.md)

**Status:** done

**Spec:** [Relay Rust CLI](../docs/SPEC.md#5-native-rust-behaviour-checklist)

- [x] Create requires If-None-Match `*`. Conflicting create preserves the original object. Two independent writers racing to create the same key produce one winner.
- [x] Replace requires a matching current etag and rejects missing or stale objects. Competing replacements with the same etag produce one winner, and readers see only whole bodies.
- [x] A matching If-None-Match read returns not modified. Etags follow the documented rule for formatting-only changes.
- [x] The write API requires a condition, and unsafe paths cannot escape the root.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Create requires If-None-Match `*`. Conflicting create preserves the original object. Two independent writers racing to create the same key produce one winner. | Integration | `cargo test --workspace --locked --test integration` runs `conflicting_create_preserves_original` and `racing_create_has_one_winner`. |
| Replace requires a matching current etag and rejects missing or stale objects. Competing replacements with the same etag produce one winner, and readers see only whole bodies. | Integration | `cargo test --workspace --locked --test integration` runs `replace_requires_current_etag`, `racing_replace_has_one_winner`, and `readers_see_whole_objects_during_replace`. |
| A matching If-None-Match read returns not modified. Etags follow the documented rule for formatting-only changes. | Integration | `cargo test --workspace --locked --test integration` runs `matching_read_returns_not_modified` and `etag_follows_documented_formatting_rule`. |
| The write API requires a condition, and unsafe paths cannot escape the root. | Integration | `cargo test --workspace --locked --doc` runs the compile-fail doctest on `Storage::put`, and `cargo test --workspace --locked --test integration` runs `unsafe_keys_are_rejected`. |
