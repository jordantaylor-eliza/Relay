# Relay pods: peer-to-peer transport, encryption, and ordering research

Prepared for the Relay project (`mr-j90/Relay`, Bun/TypeScript) on Friday, Dec 4, 2026.
Package versions and licenses come from the npm registry (checked Dec 4, 2026). Runtime claims marked **[tested]** were run on this box with **Bun 1.4.4** and **Node 24.22.1**. The smoke tests are in `/workspace/relay/p2p-bun-smoke/t/`. Anything not verified is marked **[unverified]**.

---

## 1. Executive summary

**Recommendation:** keep Relay's core as is, and add a P2P backend that implements the existing `Storage` interface (`get/head/put(condition)/list`) on top of a **pod sequencer**: one member device holds a fenced lease and makes the final call on every conditional write. Underneath, each device keeps a **signed, hash-linked append-only log**. Logs replicate over **Iroh** (QUIC, dial by public key, hole punching, self-hostable relays) and are encrypted with **MLS (ts-mls)**.

| Layer | Pick | Why | Fallback |
|---|---|---|---|
| Transport / NAT | **Iroh 1.x** via `@number0/iroh` (official Node bindings, napi-rs) | Stable wire protocol since 1.0 (Jun 15, 2026). QUIC multipath + NAT traversal, self-hostable `iroh-relay`, mDNS/local-only modes. Element (Neutrino) and p2panda both chose it. **[tested]**: it runs on Bun 1.4.4 (local QUIC stream, and it came online on the n0 relay). | **js-libp2p 3.x**, pure JS. **[tested]** on Bun: TCP+Noise+Yamux ping and mDNS discovery work. |
| Pod encryption | **MLS (RFC 9420) via `ts-mls` 2.0.0**, MIT, pure TS | Group keys with forward secrecy and post-compromise security, and removals that work. **[tested]** on Bun: add 2 members → remove 1 → the removed member gets an AEAD failure on the next message. | OpenMLS (Rust, audited) compiled to WASM or napi later, behind the same `PodCrypto` interface |
| Ordering / claims | **One designated sequencer per pod with a fenced lease** (term = fencing epoch). No Raft in v1. | Gap-free numbers and single-winner claims need *one* decider. With 2 devices, Raft can't survive either one failing. | Raft among ≥3 always-on anchors (v2+, optional) |
| Content replication | Per-device signed append logs (Hypercore-*style*, written in TS) | Proves who wrote what, makes sync simple ("send me entries after N"), and works offline | Loro / Automerge only for future co-edited docs, not for thread logs |
| Offline delivery | Every member replicates the pod. Optional **anchor** members stay always on. Optional self-hosted **blind mailbox** that stores only ciphertext. | Same model as Keet blind peers, Briar Mailbox, chatmail, and Matrix-as-backhaul | Community iroh relays for connectivity only |

**Rejected as the primary stack:** Holepunch (Hyperswarm/Hypercore/Autobase). **[tested]** On Bun 1.4.4 it **panics** in native addons (`unsupported uv function: uv_interface_addresses` / `uv_buf_init`; Bun tracking issue #18546 is still open), while the same code works on Node 24. Using it would mean moving Relay to Node or Bare. Its *design* (blind peers, Autobase/Autobee linearization) is the best prior art, and we borrow from it. libsignal is AGPL-3.0 and built for 1:1 and small groups, so it's a poor fit too.

**Biggest change from the S3 design:** S3 gave every writer a global atomic compare-and-set. In a pod, only the sequencer can do that. "Gap-free" now applies to **committed** sequence numbers. While a device is cut off from the sequencer, it can still write *provisional* messages (numbered per author), but it **cannot** take claims or commit thread sequence numbers. In CAP terms, messaging stays available (AP) and claims/ordering stay consistent (CP).

**Phases:** (1) several agents, one pod, one machine: in-process sequencer, MLS on, no network. (2) two devices on a LAN: Iroh with relays disabled, mDNS, replication, sequencer handover. (3) internet mesh: Iroh relays (self-hosted or community), anchors, blind mailbox, invite links.

---

## 2. Requirements carried over from the S3 design

Taken from the scaffold (`core/src/storage/types.ts`, `core/src/log.ts`, `core/src/inbox.ts`):

- `Storage.put(key, body, {ifNoneMatch:"*"} | {ifMatch: etag})` must reject conflicting writes. Thread sequence numbers (`sendMessage` probes `highestSeq+1` and retries on `PreconditionError`), inbox claims, `focus.md`, and the lesson index all depend on it.
- At-least-once delivery, idempotent by message `id`.
- Claim leases with fencing epochs: a stale holder's writes must be rejected.
- Per-thread `seq` with no gaps; per-agent inboxes; a per-stream bridge.

**Key design point:** if the P2P backend gives the same conditional-put guarantee, `core/`, `cli/`, `mcp/`, the schema, and the 25 conformance tests run unchanged. Section 8 covers how.

---

## 3. (a) Transport and NAT traversal

| Option | Latest (npm, Dec 2026) | License | Bun today | NAT traversal | Tradeoffs |
|---|---|---|---|---|---|
| **Iroh** (n0, Rust) via `@number0/iroh` | 1.2.0 (bindings; repo `n0-computer/iroh-ffi`). Rust core 1.0 released 2026-06-15; p2panda already tracks iroh 1.5.0 | MIT OR Apache-2.0 | **[tested] works** on Bun 1.4.4 (napi-rs prebuilt `iroh-linux-x64-gnu`). `engines` says Node ≥20.3, so Bun isn't officially supported. | QUIC hole punching + multipath, falls back to encrypted relay, relays are self-hostable (`iroh-relay`, bearer-token auth since 1.0) | **Pros:** dial by Ed25519 key, so the device key is the address. Wire stability promised across 1.x. Local-only and relay-disabled presets. Custom transports (BLE). **Cons:** JS bindings expose only Endpoint/Connection/streams, with **no gossip, blobs, or docs**, so we write our own sync protocol (which we want anyway). n0 public relays are "dev and hobby use only", rate-limited, and see metadata (IPs, timing). Native binary per platform. |
| **js-libp2p** | `libp2p` 3.5.4; `@libp2p/noise` 17.0.10, `@libp2p/yamux` 8.0.10 (the `@chainsafe/*` names are deprecated), `@libp2p/kad-dht` 16.4.12, `@libp2p/circuit-relay-v2` 4.2.19, `@libp2p/webrtc` 7.0.6 | Apache-2.0 OR MIT | **[tested] works**: TCP+Noise XX+Yamux ping and mDNS discovery on Bun 1.4.4. WebRTC/relay transports load; NAT traversal over the internet is **[unverified]** on Bun. | Circuit Relay v2 + DCUtR (simultaneous TCP dials), AutoNAT, WebRTC | **Pros:** pure TS, no native deps for TCP, large ecosystem, releases almost daily. **Cons:** lots of configuration. TCP hole punching is less reliable than QUIC/UDP. The DHT is overkill for small pods. Large dependency tree (≈80 packages for mdns/dht/relay/webrtc). |
| **Hyperswarm / HyperDHT** (Holepunch) | hyperswarm 4.17.2, hyperdht 6.37.0 | MIT | **[tested] fails**: Bun panics (`uv_interface_addresses`). Hypercore/Autobase also panic (`uv_buf_init`). Works on Node 24. Holepunch targets Node and its own **Bare** runtime (bare 1.40.0). | UDX (UDP) hole punching via the DHT, Noise XX (`noise-handshake`, `@hyperswarm/secret-stream`) | Best "just works" P2P in JS, but it would mean leaving Bun or running a Node sidecar. Watch Bun issue #18546. |
| **WebRTC**: `node-datachannel` / `werift` | 0.33.7 / 0.29.3 | MPL-2.0 (file-level copyleft, fine for OSS) / MIT | **[tested]** both import on Bun. No connection was attempted. | ICE/STUN/TURN | Needs a signalling channel. Mainly useful later for browser peers (the viewer). Not the core transport. |
| **Tailscale / Headscale** overlay | Go (tsnet). Headscale is a self-hosted control server | BSD-3 | Not a library for Bun. Would run as a sidecar. | WireGuard + DERP | Great for teams already on Tailscale (Relay just talks TCP over the tailnet). It needs a control plane (Tailscale SaaS or self-hosted Headscale), which conflicts with "no servers we run". Document it as a supported deployment, not a dependency. |
| **Nostr relays** (`nostr-tools` 2.26.1) | — | Unlicense | Pure JS | None needed (client→relay) | Not P2P transport, but a ready-made network of **store-and-forward** relays. Marmot (White Noise) already runs **MLS over Nostr** (kind 445 events). A credible optional mailbox (section 6). |
| **Veilid** | No npm package. Rust core; the unified-bindings milestone is still open with a 0.12.0 target of Feb 2027 | MPL-2.0 **[unverified for current version]** | No | Private routing | Too early for TS. |

**Verdict:** Iroh, accessed through a small `Transport` interface (`dial(key)`, `accept()`, bidirectional streams), with js-libp2p as the pure-JS fallback behind the same interface. Before Phase 3, run a CI job that exercises the napi binding under Bun on Linux and macOS, because Bun isn't officially supported.

---

## 4. (b) Pod encryption and membership

| Option | Implementation (TS/Bun) | License | Removal / FS / PCS | Tradeoffs |
|---|---|---|---|---|
| **MLS, RFC 9420** | **`ts-mls` 2.0.0** (published ~Nov 30, 2026). Pure TS, one dependency (`@hpke/core`). 25 cipher suites including X-Wing / ML-KEM (post-quantum). | MIT | Yes: TreeKEM, O(log n) commits, epoch-based FS + PCS. **[tested]** removed member can't decrypt the next epoch. | **Not audited**; single volunteer maintainer. Advisory **GHSA-gwp3-968w-m7gv** (fixed in 1.6.4, Aug 28, 2026): a commit with a single Remove left out the UpdatePath, so removed members could keep reading. 1.x had OpenMLS interop bugs (issue #831) that are fixed on 2.x. MLS assumes commits are **totally ordered per epoch**, which our sequencer provides (a natural fit). |
| MLS via **OpenMLS** (Rust) | `openmls-wasm` 0.1.0 on npm (Oct 2025, looks like a demo package) **[unverified maturity]**. OpenMLS itself is mature and, per search results, had an SRLabs audit in 2026 **[unverified details]**. Would need our own WASM/napi build. | MIT | Yes | Better assurance, but costs a Rust build toolchain. Plan it as the hardening step. Wire's `@wireapp/core-crypto` 11.0.4 wraps OpenMLS but is **GPL-3.0**, so avoid it. |
| **Noise** (XX, IK) | `@libp2p/noise`, `noise-handshake` (Holepunch), or the transport's own TLS 1.3 (Iroh/QUIC uses raw-public-key TLS) | Apache/MIT | Point-to-point only, with no group membership | Use as the **transport** layer (authenticated device-to-device channel). It doesn't solve group keys. Iroh already provides it. |
| **Signal** Double Ratchet / Sender Keys | `@signalapp/libsignal-client` 0.109.0 | **AGPL-3.0-only** | Double Ratchet has FS+PCS, but only 1:1. Sender Keys have FS but **no PCS**, and removal means re-keying every sender over O(n²) pairwise channels | AGPL plus native addon plus pairwise fan-out. A poor fit for pods with many agents. |
| Matrix Olm/Megolm | `@matrix-org/matrix-sdk-crypto-wasm` 19.1.0 | Apache-2.0 | Megolm: no PCS | Tied to the Matrix model. Skip it. |
| p2panda "spaces" | Rust only (0.8.x) | MIT/Apache-2.0 | Group encryption designed for P2P (DCGKA-style **[unverified]**) | The v0.8.0 notes say it **"contains known security vulnerabilities in spaces"**. Worth watching as research. |

### Identity model (devices, people, agents)

- **Device key** (Ed25519) = the Iroh `EndpointId` = the device's transport identity. Each **device (harness)** is one **MLS leaf**.
- **Person key**: a long-lived key that signs a cert for each of that person's devices ("device D belongs to person P"). Losing a device means removing its leaf, without changing the person's identity.
- **Agent identity**: agents are **sub-principals of a device**, not MLS members. The harness signs a delegation `{agentId, deviceKey, scopes, expiry}`, and every message carries `from=agentId` plus the device signature. This keeps the MLS tree small and stable as agents spin up and down (dozens per machine). Revoking an agent is an *authorization* step: the sequencer rejects its writes. If an agent must be cryptographically isolated (untrusted code), run it on its own device key and leaf.
- **Lead role** (focus.md and lesson promotion) = a signed role grant recorded in the pod log. The sequencer enforces it the same way S3's `ifMatch` did, and every member re-checks it when reading.
- **Credential validation**: replace ts-mls's `unsafeTestingAuthenticationService` with a service that checks the person→device cert chain against the pod's membership log.

**Verdict:** ts-mls 2.x now, pinned, behind a `PodCrypto` interface. Before any "1.0 secure" claim: run the MLS working-group interop runner against OpenMLS in CI, write an explicit "removed member cannot decrypt" regression test (already drafted in `p2p-bun-smoke/t/mls.ts`), and budget for an external review or a move to OpenMLS.

---

## 5. (c) Gap-free numbering and single-winner claims without a central store

### Options

| Approach | Gap-free per thread? | Single-winner claims? | 2-device pod | Partitions | TS maturity |
|---|---|---|---|---|---|
| **Raft in the pod** | Yes (log index) | Yes (leader + term = fencing token) | **Bad**: quorum is 2/2, so if either device is off, the pod freezes | Minority side halts, including plain messaging unless you split paths | No maintained TS Raft lib on npm (`raft` 0.1.7 last published 2022, `liferaft` 1.0.0 in 2022). We'd write or port one, which is a big job to get right. |
| **CRDTs** (Automerge 3.5.0, Yjs 13.6.33, Loro 1.20.0, all MIT, **[tested]** load on Bun) | **No.** CRDTs converge on content, not on a consensus counter. Two sides can both create "seq 7". | **No.** LWW or multi-value semantics allow two winners. | Fine | Always available | Mature. Good for co-edited docs, wrong for logs and claims. |
| **Designated sequencer with fenced lease** (recommended) | Yes, for committed numbers | Yes (sequencer decides; fencing epoch = `term:counter`) | Works: the sequencer is one named device. If it's offline, others keep writing provisionally and claims pause. | Messaging AP, claims/ordering CP | Simple to write in TS. This is roughly how Hypercore works (single writer). |
| **Per-thread owner/sequencer** | Yes | Yes | Works | Each thread is available where its owner is reachable | Variant of the above. Spreads load but complicates handover. Keep for v2. |
| **Hash-linked single-writer logs** (Hypercore style) | Gap-free **per author** | No | Works | AP | Our replication substrate |
| **Multi-writer linearization** (Autobase/Autobee) | A deterministic total order, but it **can reorder** until indexers or checkpoints settle it. Autobee (Keet 4.22) dropped Autobase's majority-of-indexers quorum, so trust moves to the app | No built-in leases | Autobase needs an indexer majority; Autobee doesn't | AP with reordering | JS-only, and Holepunch libraries crash on Bun **[tested]** |
| **Vector clocks + deterministic total order** (sort by Lamport, then author) | Order is deterministic, but late arrivals **insert** into history, so numbers shift | No | Works | AP | DIY |

### What "gap-free" can realistically mean

1. **Author sequence** `(deviceKey, agentId, n)`: always gap-free and available offline. It's the hash-chained position in that device's log. Use it for dedup (at-least-once) and for "did I receive everything from X?".
2. **Committed thread sequence** `seq`: assigned only by the current sequencer, gap-free and never reused. If a sequencer dies mid-assignment, the next one picks up from the **highest seq replicated to any reachable member** plus the handover rule below. It never skips, because a seq only exists once its commit record is in the sequencer's log.
3. **Provisional messages** written without the sequencer show up in the viewer and CLI marked `pending` (seq = null, ordered by author time), and get a committed seq on reconnect. Agents that need strict order (handoffs, claims, done) must wait for commit. Plain chat doesn't need to.

### Leases and fencing

- `sequencerTerm` is a monotonically increasing integer recorded in the pod log. Fencing token = `(sequencerTerm, claimCounter)`, compared lexicographically.
- **Handover**: (a) **planned**: the current sequencer writes `handover(term+1, to=D)` and stops; D starts at term+1. (b) **failover**: a lead/admin device (or, in pods with ≥3 anchors, a majority) signs `takeover(term+1)` after the lease timeout. With 2 devices this is a **human or lead decision**, deliberately not automatic, because a 2-node system can't tell "peer down" from "link down".
- Every member rejects writes and commits carrying a term below the highest it has seen. That is the P2P version of S3 `ifMatch` fencing.
- Claim lease = `claim(messageId, holder, token, expiresAt)` committed by the sequencer. The holder's later writes carry the token, and the sequencer rejects stale tokens.

### Invariants that change from the S3 design

| S3 invariant | Pod invariant |
|---|---|
| Any writer can atomically CAS any key, anytime | Only the current-term sequencer CASes. Others forward conditional puts to it (RPC over Iroh) or fail fast with `SequencerUnavailable`. |
| A write is durable once S3 acks it | A write is **committed** once it's in the sequencer's log; **durable** when replicated to k members (configurable, default k=2 when ≥2 are online). Report both states. |
| Global strong read-after-write | Reads come from the local replica and can be stale. `get` returns `{etag, term, committedSeq}`. A conditional put is still safe because the sequencer re-checks it. |
| Seq gaps impossible | Committed seq gaps impossible. Provisional messages have no seq yet. |
| Claims always available | Claims need the sequencer to be reachable (CP). |
| IAM/STS prefix scoping | MLS membership plus device/agent delegation certs, checked on every replica |
| Lessons/focus single-writer via ETag | Same rule, enforced by the sequencer and re-checked by readers via the signed role grant |

**Verdict:** a designated sequencer with fenced terms over per-device signed logs. Add optional Raft among always-on anchors only if real pods need automatic failover. Use CRDTs only for future shared documents, never for thread logs or claims.

---

## 6. (d) Store-and-forward for offline members

| Mechanism | Sees plaintext? | Who runs it | Prior art | Use in Relay |
|---|---|---|---|---|
| **Peer caching**: every member replicates the whole pod (text is small) | Members only | Members | Keet, Jami (one git repo per conversation), Briar | Default. Sync = "entries after N per author log" plus sequencer commits. |
| **Anchor member**: an always-on device that is a full MLS member (home server, mini PC, CI box, a lead's workstation) | Yes (it's a member) | The team | Matrix Neutrino plan (homeserver as backhaul), Syncthing-style "introducer" | Recommended for real teams. A natural **sequencer host**. |
| **Blind mailbox**: self-hosted, stores MLS ciphertext by pod id, serves it to members by key | **No** (ciphertext only; still sees metadata like sizes, timing, member keys) | Anyone (self-hosted, community) | **Keet blind peers** (`blind-peer` 3.21.0 / `blind-peering` 2.15.0 / `blind-peer-cli` 1.17.0, Apache-2.0), **Briar Mailbox** (latest 1.0.9, Jul 2024; Briar has been in maintenance mode since Jul 9, 2026), **Delta Chat chatmail** (2.62+ uses 3 relays per profile, fetches from all), **Marmot** MLS over Nostr relays | Phase 3: `relay mailbox` subcommand in the same binary. It can't be a sequencer (it can't verify contents beyond signatures), but it keeps availability up. |
| **Iroh relays** | No (E2E encrypted; sees IPs and timing) | n0 public (dev only), self-hosted `iroh-relay`, community | Iroh | Connectivity only, not storage. Default to self-hosted or community for production. |
| **Nostr relays** as mailboxes | No (if MLS-wrapped, like Marmot) | Public community | Marmot / White Noise | Optional adapter in v2. Use several relays for redundancy. |

**Honest note on "no servers":** fully serverless works on a LAN and when members overlap in time. Across the internet, reliable delivery to members who are never online together needs *some* always-on box. Make it a **choice** (anchor member, blind mailbox, or community relay), never something the project runs and users depend on. Keet, Briar, Delta Chat, and Matrix-P2P all made the same choice.

---

## 7. (e) Prior art

| Project | Status (Dec 2026) | Stack | License | Lesson for Relay |
|---|---|---|---|---|
| **Matrix P2P** (Pinecone, Dendrite P2P) | Pinecone/Dendrite P2P stopped in 2023. **Restarted Jul 2026** (Dutch Government funding) as **Neutrino**, an embedded Rust homeserver, experimental and "not yet secure" (doesn't check event signatures). Element says it is **not building an overlay network**; it uses **Iroh** plus BLE for small meshes and normal homeservers for store-and-forward. `matrix-org/dendrite` is archived; development moved to `element-hq/dendrite`. | Rust, Iroh, CoAP | Neutrino: see repo **[unverified]** | Building your own overlay is a research project. Use Iroh, target small meshes, and back them with optional servers. |
| **Briar** (Bramble) | **Maintenance mode** since Jul 9, 2026 (security fixes only). Mailbox 1.0.9 (2024). | Java/Kotlin, Tor, BT, Wi-Fi | GPL-3.0 | Mailbox pattern. Android background limits and battery drain hurt; avoid always-on mobile assumptions. |
| **Jami** (OpenDHT) | Active ("Euclid" 2026 release, OpenDHT on C++20) | C++, OpenDHT, ICE/TURN; each conversation ("swarm") is a **git repo of signed commits** | GPL-3.0 (Jami); OpenDHT GPL-3.0 **[unverified current]** | Signed hash-linked history per conversation is the same idea as our per-device logs. Git-merge ordering shows why we need a sequencer for numbering. |
| **Keet / Holepunch** | Active. Keet 4.22 replaced Autobase with **Autobee** (no indexer quorum; trust moves to the app). Blind peers in production. | Hypercore, Autobase/Autobee, Hyperswarm, Bare | MIT / Apache-2.0 | The best design reference: single-writer logs plus deterministic apply, blind peers. Doesn't run on Bun **[tested]**. |
| **p2panda** | Active, v0.8.2 (Nov 25, 2026), pre-1.0. Encrypted "spaces" in 0.8.0 with known vulnerabilities. | Rust on **Iroh**; single-writer append logs; at-least-once event streams | MIT OR Apache-2.0 (Rust). `p2panda-js` 0.8.1 is AGPL-3.0-or-later | The architecture closest to ours (logs + Iroh + at-least-once + acks). Read their sync docs. |
| **Willow / Earthstar** | Earthstar v11 (Willow-based) still in beta/progress; `willow-js` WGPS predates the 2025 Confidential Sync changes | TS (Deno/JSR) | LGPL-3.0 (earthstar 10.x on npm) **[v11 license unverified]** | Good capability (Meadowcap) ideas. Not ready to depend on. |
| **Berty / Wesh** | Active (weshnet v2.3.x, Nov 2026) | Go on IPFS/kubo | Apache-2.0 / MIT **[unverified]** | Shows the cost of building on IPFS. Go, not TS. |
| **DXOS** | Active (0.17.0) | TS (ECHO, HALO) | **FSL-1.1-Apache-2.0** (source-available, becomes Apache after 2 years) | License is a problem for an OSS dependency. |
| **Anytype any-sync** | Active | Go; DAG-based CRDT spaces plus sync/file nodes | any-sync MIT; Anytype clients source-available | Optional self-hostable "sync nodes" is the same answer as our anchors and mailboxes. |
| **Delta Chat / chatmail** | Active; multi-relay onboarding (Nov 2026) | Email (IMAP/SMTP) + Autocrypt/OpenPGP | MPL-2.0 core **[unverified]** | Several replaceable relays per identity work well in practice. |
| **Marmot / White Noise** | Active | MLS over Nostr relays | see repo **[unverified]** | Proves MLS ciphertext over untrusted store-and-forward relays works. |
| **Automerge-repo** | 2.6.0-alpha | TS, CRDT docs + network adapters | MIT | Good if we later add co-edited docs. |

---

## 8. Recommended architecture

```
 CLI / MCP / viewer          (unchanged)
        │
 core/  sendMessage, claimInbox, focus, lessons   (unchanged; talks to Storage)
        │
 Storage interface ── S3Storage │ LocalDirStorage │ PodStorage  ◄── new
                                                    │
         PodStorage: local replica (SQLite or files) + CAS RPC to sequencer
                                                    │
     pod/   log (signed, hash-linked per device) · sequencer (term, CAS, commits)
            membership (person→device certs, agent delegations, roles)
            crypto (PodCrypto → ts-mls) · sync (pull "after N", push live)
                                                    │
     transport/  Transport interface → InProc │ Iroh (@number0/iroh) │ libp2p (fallback)
```

**How `PodStorage` maps to the existing interface:**
- `get/head/list` read the local materialized view, with `etag = hash(committed value)`.
- `put(key, body, cond)`: send `{key, body, cond, term}` to the sequencer. It checks `cond` against its view, appends a `commit` entry to its log (MLS-encrypted, signed), and returns the new etag. If the condition fails, the sequencer returns a precondition error and PodStorage throws the same `PreconditionError` core already handles. If the sequencer is unreachable, throw `SequencerUnavailable` (new error class).
- Result: `sendMessage`'s retry loop, `claimInbox`, `focus`, and lessons work unchanged, and `conformance/storage.test.ts` runs against PodStorage as-is.
- Later optimization (Phase 2/3): a native `appendThread(threadId, msg)` capability so the sequencer assigns `seq` in one round trip instead of probe-and-retry, plus a `sendProvisional` path for offline writers. Expose both as optional capabilities (`storage.capabilities?.append`) so S3 and local backends don't change.
- Message schema additions (backward compatible, optional fields): `author: {device, agent, n}`, `sig`, `term`, `state: "provisional"|"committed"`.

---

## 9. Phased plan

### Phase 1: several agents in one pod on a single machine
- **Components:** `pod/log`, `pod/sequencer`, `pod/membership`, `PodCrypto` (ts-mls with real credential validation), `PodStorage`, `transport/inproc` (in-memory or Unix-socket streams between harness processes). The CLI gains `relay pod create|join|status` (local only).
- **Proves it works:**
  - All existing conformance tests pass with `RELAY_BACKEND=pod`.
  - New tests: 20 concurrent agents send 1,000 messages to one thread, giving seq 1..20,000 with no gaps or duplicates. 50 agents race to claim one message and exactly one wins. A stale-term write is rejected. A removed member can't decrypt the next epoch. Kill the sequencer process mid-write, restart it, and seq resumes with no gap and no reuse.
- **Carries forward:** log format, sequencer and fencing logic, MLS integration, PodStorage, test suite.

### Phase 2: a pod across two devices on a LAN
- **Components:** `transport/iroh` with `presetN0DisableRelay` or minimal preset plus mDNS/local discovery (or js-libp2p mDNS as fallback), the `sync` protocol (pull per-author logs after N, live push), invite flow (QR/ticket containing the pod id, sequencer key, and an MLS Welcome after key-package exchange), planned handover, and manual takeover.
- **Proves it works:**
  - A Bun-to-Bun Iroh stream between two machines.
  - Cut the network: the non-sequencer device can still write provisional messages but claims fail with `SequencerUnavailable`. Heal it: provisional messages get committed seq numbers, with no gaps and identical logs on both devices (hash compare).
  - Planned handover with in-flight claims: the old holder's writes are rejected after the handover.
  - A Jepsen-style test harness (netem / iptables partitions) runs in CI on two containers.
- **Carries forward:** transport interface, sync protocol, invite and handover flows.

### Phase 3: a mesh across the internet
- **Components:** Iroh with **self-hosted or community `iroh-relay`** (bearer-token auth) and n0 public relays only for development. **Anchor** role (always-on member, preferred sequencer). `relay mailbox` (blind ciphertext store, Keet-style). Optional Nostr/Marmot-style mailbox adapter. Optional Raft among ≥3 anchors for automatic sequencer failover. Key rotation policy (periodic MLS self-updates). OpenMLS interop CI.
- **Proves it works:**
  - Two devices behind different NATs connect directly (check that Iroh reports a direct path in `conn.paths()`), and relay fallback works when UDP is blocked.
  - A member offline for 7 days catches up from the mailbox alone, with no other member online.
  - A mailbox operator can't read content (ciphertext test), and a removed device gets nothing readable.
  - A 10-device soak test across 3 networks.
- **Carries forward to v2:** per-thread sequencers, a browser viewer over WebRTC/WebTransport, BLE.

---

## 10. Open risks

1. **`@number0/iroh` on Bun isn't officially supported** (engines: Node ≥20.3). It works today **[tested]** but could break with a Bun or binding update. Mitigations: CI on Bun for every target, libp2p fallback, or run the transport in a small Node sidecar.
2. **ts-mls is unaudited and has a single maintainer**, with a serious removal bug as recently as Aug 2026. Mitigations: pin versions, interop CI against OpenMLS, our own removal regression tests, plan an OpenMLS WASM/napi path and an external review before claiming "secure".
3. **2-device pods can't fail over safely on their own.** Takeover has to be a human or lead decision. Explain this clearly in the UX.
4. **Metadata leakage** through relays and mailboxes (IPs, timing, sizes, pod membership keys). Document the threat model; consider padding and batching later.
5. **Bun native-addon gaps** (issue #18546) rule out Holepunch for now. Re-check every quarter; if fixed, blind-peer and Autobee become attractive building blocks.
6. **Scope creep into an overlay network.** Matrix's experience (Pinecone) says don't build one.
7. **Old-history access for new members:** MLS gives new members no access to earlier epochs. Decide whether to re-encrypt and share history, or share summaries (`summary.md` / context packs) instead. Recommendation: share the context pack, not raw history.
8. **License hygiene:** avoid AGPL (`libsignal`, `p2panda-js`), GPL (`@wireapp/core-crypto`), and FSL (DXOS). Everything recommended is MIT, Apache-2.0, or MPL-2.0. Choose Relay's license (Apache-2.0 suggested, for the patent grant).

---

## 11. Smoke-test evidence (this box, Dec 4, 2026)

| Test | Bun 1.4.4 | Node 24.22.1 |
|---|---|---|
| js-libp2p 3.5.4 TCP + Noise + Yamux ping | ✅ | ✅ |
| js-libp2p mDNS discovery (+ webRTC/relay transports constructed) | ✅ | not run |
| `@number0/iroh` 1.2.0 local QUIC bidirectional stream | ✅ | not run |
| `@number0/iroh` n0 preset `online()` (relay reachable) | ✅ (`use1-1.relay.n0.iroh.link`) | not run |
| hyperswarm 4.17.2 + hyperdht testnet | ❌ panic `uv_interface_addresses` | ✅ |
| corestore + autobase 7.28.2 two-writer linearize | ❌ panic `uv_buf_init` | ✅ |
| ts-mls 2.0.0 add 2 → remove 1 → removed can't decrypt | ✅ | ✅ |
| Automerge 3.5.0, Loro 1.20.0, Yjs 13.6.33 load and edit | ✅ | not run |
| node-datachannel 0.33.7, werift 0.29.3 import | ✅ | not run |

Scripts: `/workspace/relay/p2p-bun-smoke/t/{libp2p,mdns,iroh,hyperswarm,autobase-only,mls,misc}.ts|mjs`.

---

## 12. Sources

- Iroh 1.0 announcement: https://www.iroh.computer/blog/v1
- Iroh v1.0.0 release: https://github.com/n0-computer/iroh/releases/tag/v1.0.0
- Iroh public relays policy: https://docs.iroh.computer/iroh-services/relays/public
- Iroh FFI / Node bindings repo: https://github.com/n0-computer/iroh-ffi
- `@number0/iroh` on npm: https://www.npmjs.com/package/@number0/iroh
- heise on Iroh 1.0: https://www.heise.de/en/news/Iroh-1-0-turns-the-internet-into-a-secure-localhost-11337046.html
- js-libp2p: https://github.com/libp2p/js-libp2p
- js-libp2p releases: https://github.com/libp2p/js-libp2p/releases
- DCUtR README: https://github.com/libp2p/js-libp2p/blob/main/packages/protocol-dcutr/README.md
- Hyperswarm: https://github.com/holepunchto/hyperswarm
- HyperDHT: https://github.com/holepunchto/hyperdht
- Autobase: https://github.com/holepunchto/autobase
- Blind peer: https://github.com/holepunchto/blind-peer
- Pear docs, blind peering: https://docs.pears.com/p2p/how-to/blind-peering/keep-data-available-with-blind-peering/
- Keet blind peering: https://support.keet.io/security-and-privacy/blind-peering/
- Keet Autobee deep dive: https://support.keet.io/release-notes/autobee-deep-dive/
- Bun libuv tracking issue #18546: https://github.com/oven-sh/bun/issues/18546
- node-datachannel: https://github.com/murat-dogan/node-datachannel
- werift: https://github.com/shinyoshiaki/werift-webrtc
- ts-mls: https://github.com/LukaJCB/ts-mls
- ts-mls security policy: https://github.com/LukaJCB/ts-mls/security
- ts-mls advisory GHSA-gwp3-968w-m7gv: https://github.com/LukaJCB/ts-mls/security/advisories/GHSA-gwp3-968w-m7gv
- ts-mls 1.x interop issue #831: https://github.com/LukaJCB/ts-mls/issues/831
- RFC 9420 (MLS): https://datatracker.ietf.org/doc/html/rfc9420
- OpenMLS: https://github.com/openmls/openmls
- libsignal: https://github.com/signalapp/libsignal
- Noise Protocol Framework: https://noiseprotocol.org/noise.html
- Automerge: https://github.com/automerge/automerge
- Yjs: https://github.com/yjs/yjs
- Loro: https://github.com/loro-dev/loro
- Are We P2P Yet (Matrix): https://arewep2pyet.com/
- DWebCamp 2026 "P2P Matrix – A New Hope": https://arewep2pyet.com/assets/pdf/2026-07-09%20DWebCamp%20P2P%20Matrix%20-%20A%20New%20Hope.pdf
- Neutrino: https://github.com/element-hq/neutrino
- Dendrite (archived): https://github.com/matrix-org/dendrite/
- Briar maintenance mode: https://www.briarproject.org/news/2026-maintenance-mode/
- Briar Mailbox: https://f-droid.org/packages/org.briarproject.mailbox/
- Jami Swarm: https://docs.jami.net/developer/jami-concepts/swarm.html
- Jami Euclid release: https://jami.net/euclid/
- p2panda: https://github.com/p2panda/p2panda
- p2panda v0.8.0 notes: https://github.com/p2panda/p2panda/releases/tag/v0.8.0
- Earthstar Willow branch: https://github.com/earthstar-project/earthstar/tree/willow
- Willow changes: https://willowprotocol.org/more/changes/
- Weshnet: https://github.com/berty/weshnet
- any-sync: https://github.com/anyproto/any-sync
- Delta Chat multi-relay (Nov 2026): https://delta.chat/en/2026-11-07-pin-messages-and-multi-relay-onboarding
- Marmot protocol: https://github.com/marmot-protocol/marmot
- Veilid milestones: https://gitlab.com/veilid/veilid/-/milestones
- DXOS: https://github.com/dxos/dxos
- Headscale: https://github.com/juanfont/headscale
- nostr-tools: https://github.com/nbd-wtf/nostr-tools
