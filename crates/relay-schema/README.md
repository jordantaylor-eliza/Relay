# Relay schema

These Serde types define the pass-one JSON contract. Use `serde_json::from_str`
or `from_slice` to read a record and `serde_json::to_vec` to encode it.
Unknown fields fail decoding at every record level, including message content
and nested leases. `Message::validate` checks the recipient requirement on a
message built in Rust. Serialization checks it as well.

## Message

Each message has `id`, `thread`, `seq`, `timestamp`, `from`, `to`, and
`content`. `seq` is an unsigned 64-bit sequence number. The first message in a
thread uses zero. `to` is an array of agent identifiers and may be empty except
for a handoff.

`content.type` selects a variant. Every variant has a string `body`, which may
be empty.

| Type | Additional required fields in `content` |
| --- | --- |
| `send` | None |
| `reply` | `replyTo`, the parent message UUID |
| `handoff` | `stream`, with one or more recipients in `to` |
| `steer` | `stream` |
| `status` | `stream` |
| `done` | `stream` |

Message IDs and reply targets are UUIDs. Writers emit the lowercase, hyphenated
form. Thread, agent, and stream identifiers are case-sensitive and contain
1–128 ASCII letters, digits, underscores, or hyphens.

## InboxEntry, Lease, and ThreadMeta

- `InboxEntry` embeds the full `message` and optionally a `lease`. The inbox
  path identifies the recipient. A new entry omits `lease`. Readers also accept
  an explicit null lease.
- `Lease` has a `holder`, an `expiresAt` timestamp, and a positive unsigned
  64-bit `epoch`. A released lease has `holder: null` and retains its expiry
  and epoch for the next takeover.
- `InboxEntry` can include `claimResult` with the last fenced write's `body`,
  `holder`, and positive `epoch`. Entries without a result omit the field.
- `ThreadMeta` has `thread`, `lastSeq`, and `updatedAt`. It describes the
  latest appended message, using that message's sequence and timestamp.

All timestamps use canonical RFC 3339 UTC with an uppercase `T` and `Z`, such
as `2026-12-07T18:00:00Z` or `2026-12-07T18:00:00.123456789Z`. Fractional
seconds have up to nine digits, with trailing zeros omitted.

The [JSON fixtures](tests/fixtures) contain one example of each message kind
and record, plus two invalid handoffs.
