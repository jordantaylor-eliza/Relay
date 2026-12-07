# 04 Implement thread append and inbox fanout

**What to build:** Implement send, one-shot inbox, thread reads, reply, and handoff through `relay-core`. Use a local Rust storage instance in integration tests. Define the retry and partial-write recovery rules, thread cursor, reply parent, and supported stream bridge operations before writing those paths.

**Blocked by:** [03 (Implement local conditional storage)](03-relay-storage.md)

**Status:** needs-triage

**Spec:** [Relay Rust CLI](../docs/SPEC.md#5-native-rust-behaviour-checklist)

- [ ] Send creates a thread log at seq 0, writes a separate inbox entry per recipient, and updates thread meta. Reads order log entries by sequence and inbox entries by time then sequence.
- [ ] Racing appends produce contiguous unique sequences. Retrying the same send appends no duplicate and repairs any missing inbox or meta writes.
- [ ] Reply resolves its parent and uses the same append path. Handoff requires a recipient and a stream and records the stream association.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Send creates a thread log at seq 0, writes a separate inbox entry per recipient, and updates thread meta. Reads order log entries by sequence and inbox entries by time then sequence. | Integration | `cargo test --workspace --locked --test integration` runs `send_creates_log_inboxes_and_meta` and `thread_and_inbox_reads_follow_documented_order`. |
| Racing appends produce contiguous unique sequences. Retrying the same send appends no duplicate and repairs any missing inbox or meta writes. | Integration | `cargo test --workspace --locked --test integration` runs `racing_appends_are_contiguous` and `retry_repairs_derived_records_without_duplicate_append`. |
| Reply resolves its parent and uses the same append path. Handoff requires a recipient and a stream and records the stream association. | Integration | `cargo test --workspace --locked --test integration` runs `reply_appends_to_parent_thread` and `handoff_requires_and_persists_stream_and_recipient`. |
