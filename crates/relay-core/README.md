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

## Inbox leases

- Identify the inbox entry by recipient and message UUID. A holder ID is
  separate from the inbox recipient. A first claim grants epoch 1. A live
  foreign lease blocks claim, and a repeat by the live holder returns the
  existing lease and expiry. A claim after expiry or release increments the
  previous epoch. An exhausted epoch returns an error.
- Renew, complete, and `claim_write` require the live holder's ID and current
  epoch. Renew sets expiry to the current time plus TTL. A request whose
  deadline would be at or before the current expiry returns an error.
- `claim_write` replaces the recipient's last `claimResult` with a body,
  holder, and epoch. The result and lease live in the same inbox object, so a
  conditional replace fences the result write. The original message, its
  thread log, and other recipients' inbox entries are preserved. A send
  replay preserves the result along with the lease.
- Complete clears the lease holder and retains expiry and epoch. The inbox
  still includes the original message, released lease, and any last result.
  Takeover preserves that result so readers can see which epoch wrote it.
- The default TTL is 15 minutes. Claim and renew accept 1–1440 whole minutes.
  Each attempt samples the local UTC clock after reading the inbox record and
  treats the lease as expired at its deadline. All users of a storage root
  should use the same stable host clock. The expiry check has zero grace.
  Lease operations return an error for a stored expiry more than 1440 minutes
  ahead of the sampled clock. Fencing epochs remain ordered across clock
  adjustments. Use `Relay::with_clock` to supply a controlled clock.
