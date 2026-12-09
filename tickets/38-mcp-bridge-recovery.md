# 38 Keep the MCP bridge running after transient POST failures

**What to build:** Keep `relay mcp --connect` available to stdio hosts when one POST in `crates/relay-cli/src/https.rs` fails.

**Blocked by:** [36 (CLI workspace onboarding)](36-cli-workspace-onboarding.md)

**Status:** done

**Spec:** [Workspace onboarding](../docs/SPEC.md#workspace-onboarding), [Transport and identity](../docs/SPEC.md#transport-and-identity)

- [x] For a POST timeout, dropped connection, or invalid HTTP or MCP response, emit one JSON-RPC error with code `-32000`, a fixed diagnostic, and the original request ID. Keep reading stdin and forward the next request in the same process. Keep notifications silent. Reject redirects without following them. Leave retries to the caller because Relay may have committed the first request.
- [x] Exit nonzero on HTTP `401` or `403`, or on a typed TLS peer verification failure such as a rejected chain, name, date, SPKI pin, or handshake signature. Classify using the HTTP status and TLS error chain or the verifier's typed result. A transport timeout, refused connection, or EOF alone is recoverable. Preserve TLS 1.3, hybrid group preference, endpoint verification, and bearer-derived identity. Keep tokens, message bodies, and raw remote errors out of failure output.

## Verification

| Acceptance criterion | Layer | CI command and test |
| --- | --- | --- |
| Failed POSTs return the matching error, keep the same process available, and never replay the POST or follow a redirect. Notifications stay silent. | Functional | `cargo test -p relay-cli --locked --test functional` runs `mcp_bridge_continues_after_failed_posts` for timeout, disconnect, wrong response ID, redirect, and a failed notification before a successful call. The fixture counts requests to detect replays. `mcp_bridge_uses_fixed_json_rpc_error_messages` verifies fixed messages for standard codes and redaction of remote messages and data. |
| Authentication and certificate verification failures exit with redacted diagnostics. | Functional | The functional command runs `mcp_bridge_exits_on_http_auth_failure`, `mcp_bridge_exits_on_untrusted_certificate`, and `mcp_bridge_rejects_wrong_pin_and_name`. Check both auth statuses, an untrusted chain, and pinned verification failures. |
