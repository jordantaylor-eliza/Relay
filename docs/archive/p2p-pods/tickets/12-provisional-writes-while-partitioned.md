# 12: Provisional writes while partitioned

**What to build:** When a device can't reach the sequencer, plain messaging stays available: it writes provisional messages (`state: "provisional"`, seq = null, ordered by author time) that the CLI and viewer show as `pending`. Claims, handoffs, and anything needing strict order fail with `SequencerUnavailable`. On reconnect, provisional messages get committed seq numbers. Exposed as an optional `sendProvisional` capability so S3/local backends don't change.

**Blocked by:** 11 (Sync protocol)

**Status:** ready-for-agent

**Spec:** SPEC.md §1 "Biggest change", §5 (3), §8 "Later optimization"

- [ ] Cut the network: the non-sequencer device can send messages, which show as `pending`
- [ ] During the partition, claims fail with `SequencerUnavailable`
- [ ] Heal the network: provisional messages get committed seq with no gaps, and both devices' logs are identical (hash compare)
- [ ] Provisional messages are deduplicated by message `id` (at-least-once delivery holds)
