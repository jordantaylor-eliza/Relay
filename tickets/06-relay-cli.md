# 06 Expose the pass-one commands in the relay binary

**What to build:** Implement the clap entry point for send, inbox, thread, reply, handoff, and claim, including renew, complete, and write. Use `relay-core` for command behavior and the local directory backend selected by `--root` or `RELAY_ROOT`. Define help, JSON output, flag defaults, and error handling. Ticket 08 adds `relay mcp`.

**Blocked by:** [05 (Implement claim and lease fencing)](05-claim-and-lease-fencing.md)

**Status:** done

**Spec:** [Relay Rust CLI](../docs/SPEC.md#pass-one-scope)

- [x] The built CLI sends, reads the recipient inbox and thread from separate invocations, replies, and hands off. A handoff without `--to` or `--stream` fails.
- [x] The CLI exercises claim, renew, complete, and write. A fenced write requires `--epoch` and a stale epoch fails.
- [x] `--root` and `RELAY_ROOT` select storage. Out-of-scope verbs and flags, including pass-one `inbox --watch` without a project scope, fail clearly with exit code 1.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The built CLI sends, reads the recipient inbox and thread from separate invocations, replies, and hands off. A handoff without `--to` or `--stream` fails. | Functional | `cargo test -p relay-cli --locked --test functional` runs `cli_send_inbox_thread_and_reply_round_trip` and `cli_handoff_requires_to_and_stream`. |
| The CLI exercises claim, renew, complete, and write. A fenced write requires `--epoch` and a stale epoch fails. | Functional | `cargo test -p relay-cli --locked --test functional` runs `cli_claim_renew_write_and_complete` and `cli_write_rejects_missing_and_stale_epochs`. |
| `--root` and `RELAY_ROOT` select storage. Out-of-scope verbs and flags, including pass-one `inbox --watch` without a project scope, fail clearly with exit code 1. | Functional | `cargo test -p relay-cli --locked --test functional` runs `cli_uses_flag_and_environment_roots` and `cli_rejects_out_of_scope_commands_and_flags`. |
