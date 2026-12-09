# 13 Verify a pod across two machines

**What to build:** Optionally run and document a two-machine pod smoke test. Keep a single Relay root on the host and connect a worker on another machine to the existing Streamable HTTP MCP endpoint over native HTTPS. Record the test steps and a redacted result in the implementation PR.

**Blocked by:** [11 (Pod roles and work routing)](11-pod-roles.md)

**Status:** open

**Issue:** [#75](https://github.com/jordantaylor-eliza/Relay/issues/75)

Run and record the **Two-machine pod smoke** below. The automated TLS and
authorization tests in tickets [10](10-mcp-streamable-http.md) and
[11](11-pod-roles.md) exercise those paths on one machine.

**Spec:** [One Mac, then two machines](../docs/SPEC.md#one-mac-then-two-machines)

- [ ] The named two-machine smoke test verifies the host certificate and hostname and confirms TLS 1.3 with `X25519MLKEM768` for the MCP client connection. Each agent uses a separate bearer token.
- [ ] A host owner steers and hands off a stream. The remote worker reads their own inbox, claims the handoff, writes and completes the result, and replies. The owner sees the reply through the host CLI. History and inbox entries exist only in the host's store.
- [ ] The worker is denied when they try to act as the owner, read the owner's pod inbox, or issue a steer. After the owner revokes the worker, the same bearer token cannot read the pod or claim work there.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| The client verifies the host and uses hybrid TLS with distinct agent tokens. | — | Manual **Two-machine pod smoke**, connection step. Record the certificate verification result, protocol, and negotiated group from the client connection. Omit credentials. |
| The owner and remote worker complete a handoff through a single store. | — | Manual **Two-machine pod smoke**, work step. Record the stream, message UUID, lease epoch and result, and the reply visible on the host. |
| The remote client cannot impersonate the owner or access the pod after revocation. | — | Manual **Two-machine pod smoke**, permissions step. Record the denial for each forbidden action and confirm the server stayed running when the owner revoked the worker. |
