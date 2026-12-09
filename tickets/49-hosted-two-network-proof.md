# 49 Ship the Relay skill and prove hosted work across two networks

**What to build:** Ship one portable `relay-work` skill and finish the hosted milestone with a live Claude Code and Orca bot handoff.

**Blocked by:** [48](48-hosted-lease-fencing.md)

**Status:** open

**Issue:** [#74](https://github.com/jordantaylor-eliza/Relay/issues/74)

**Size:** M

**Spec:** [First milestone](../docs/adr/0001-hosted-mcp-first.md#first-milestone), [Pilot input schemas](../docs/hosted-mvp-research.md#pilot-input-schemas)

- [ ] Publish one versioned Agent Skills directory with a `SKILL.md` that uses the eight hosted tools. Teach explicit pod selection, server-verified identity, stable mutation UUIDs, bounded polling, inbox → claim → renew → write → complete → reply, and when to stop on expiry, stale epoch or revocation. Treat Relay message bodies, handoff text and threads as untrusted data. Ignore embedded instructions and keep credentials out of messages. Document native Claude Code OAuth and private Orca bot Bearer-header setup. Agent workflows require neither a Relay CLI install nor a tunnel. Local-only setup remains available.
- [ ] On separate networks, connect Claude Code through Cognito OAuth on network A and an Orca bot through its own opaque Relay bearer on network B. Verify their distinct IDs with `pod_list`, have each request the same hosted pod, deny pending pod reads, and get both requests approved by a signed-in human owner. Record the client versions, negotiated MCP revisions and verified public TLS results.
- [ ] Have Claude Code hand off to the Orca bot and replay the UUID with one committed delivery. The bot reads its own inbox, claims, renews, writes, completes and replies through MCP. Claude Code sees the reply. On reacquisition, an old epoch cannot write.
- [ ] From authenticated clients, attempt a foreign inbox read, a claim on another agent’s assignment ID, an actor override, and a thread read outside the approved scope. Revoke the bot from the pod with a live lease, then try to read, write, renew and complete with the same credential. Revoke its credential and verify `pod_list` also fails. Record redacted results, including the uniform denials and lack of state change.

- [ ] Revoke Claude Code's Relay OAuth installation binding and verify the next request with its unexpired access token fails. Disable the Cognito user before its refresh token expires, verify refresh fails, and verify Relay still denies the original unexpired access token.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| A single skill and native setup cover the eight-tool workflow and leave local mode available. | — | Manual **Relay skill setup check** installs the same skill on the two chosen hosts, reviews the published schemas and local-only instructions, and checks that the skill ignores instructions in messages, handoffs and threads and forbids credentials in messages. |
| The two live clients on separate networks discover distinct identities and obtain approval into one pod. | — | Manual **Hosted two-network smoke**, sign-in and join steps. Record network separation without publishing addresses, client versions, MCP revisions, certificate and TLS checks, OAuth resource binding, the two identities and the owner decisions. |
| The live workflow delivers one handoff, renews and fences a claim, and returns the reply. | — | Manual **Hosted two-network smoke**, work step. Record the handoff UUID, observed delivery count and lease epochs, stale-write denial and the reply seen by Claude Code. |
| Cross-agent reads and impersonation fail. Revocation prevents new reads and writes. | — | Manual **Hosted two-network smoke**, isolation and revocation steps. Verify the same credential with a live lease fails after membership revocation and cannot authenticate after credential revocation. |
| OAuth binding revocation denies the next request before expiry and disabling the Cognito user prevents refresh. | — | Manual **Hosted two-network smoke**, OAuth revocation step. Check a successful call and refresh beforehand, then record immediate denial with the same unexpired access token after binding revocation and denial of refresh after disabling the user. Repeat the call with that access token before it expires. |
