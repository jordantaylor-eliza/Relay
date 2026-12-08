# Relay core

`Relay` uses the same storage for send, reply, handoff, thread reads, and
one-shot inbox reads. Use validated schema identifiers for thread, agent, and
stream arguments. Write methods return the committed message, including its
assigned sequence and timestamp.

## Retry and partial writes

- The request's message UUID is its retry key across the storage root.
  `OutgoingMessage::new` generates a UUID v4. A caller that needs to retry
  across invocations must keep the UUID and reuse it with the same thread,
  sender, ordered recipient list, content kind, and content fields. Reusing
  the ID with different input returns a conflict.
- An exclusive create at `message-ids/{id}.json` binds the UUID to its request
  before append. An interruption at this stage leaves the ID reserved, without
  consuming a sequence. Replaying the original request can finish the append.
- The immutable log at `threads/{thread}/log/{seq}.json` is the commit point.
  Sequences start at zero and use 20 decimal digits in filenames. An exclusive
  create conflict makes the contender inspect the winning record before trying
  the next sequence. Gaps and duplicate UUIDs in a log are errors.
- After commit, Relay creates `agents/{agent}/inbox/{id}.json` once per
  recipient and conditionally updates `threads/{thread}/meta.json` with the
  sequence and timestamp of the latest log entry it observed. Meta never moves
  backwards, even if timestamps do. Inbox fanout and meta are separate writes
  and may be temporarily incomplete.
- Replay of a committed request returns the original sequence and timestamp,
  restores its missing inbox entries, and brings meta up to the latest log
  entry observed during replay. Existing inbox entries and their leases are
  preserved. Thread and inbox reads have no recovery side effects.

## Thread, inbox, and reply

- A thread read with `None` starts at seq 0. `Some(seq)` returns entries
  strictly after that sequence. Use the last returned sequence as the next
  cursor. A missing thread or a cursor at or past the end returns an empty list.
- A one-shot inbox read returns all extant entries for that recipient,
  including leased entries. It sorts by UTC instant, sequence, and finally UUID
  to break ties across threads. Reads confer no lease.
- Reply takes a parent message UUID. The UUID binding locates the thread, and
  the parent must already be committed in that thread's log. The reply appends
  to the same thread and records the UUID as `content.replyTo`. Reply fans out
  to the explicitly supplied recipients.

## Stream bridge

- Handoff requires a stream identifier and at least one recipient. The
  committed handoff records `content.stream` in the thread log and every
  recipient's inbox. The association belongs to the message and stream names
  may appear on multiple messages.
- Thread and inbox reads decode all six schema kinds, including `steer`,
  `status`, and `done`. Handoff is the pass-one stream write operation.
