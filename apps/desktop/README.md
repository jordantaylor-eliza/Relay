# Relay desktop

Run the app on macOS 14 or later. Enter the full Relay HTTPS endpoint, including
`/mcp`, and the bearer token provided by the Relay operator. The certificate
must match the endpoint host and be trusted by macOS. The server must expose
`pod_list`, `pod_show`, `thread`, `inbox`, `send`, `reply`, `steer`,
`pod_grant`, and `pod_revoke`.
[Relay HTTPS and token setup](../../README.md#streamable-http-with-bearer-tokens)

After the first successful connection, choose **Reconnect** with a blank token
to reuse the saved credential for that endpoint. **Disconnect** clears the
current session. **Forget connection** also removes the saved Keychain item.
Select a pod or subpod to read its roster, thread, stream events, and your inbox.
The app refreshes the pod list and selected views every five seconds while it is
in the foreground. Choose **Refresh** to update them immediately.

Send to one or more current members or choose **Reply** on a thread message.
Owners can steer a named stream, grant access by worker agent ID, and confirm
a permanent revocation. Relay refreshes the views after acknowledging a write.
If acknowledgement is uncertain, wait for the view to refresh and choose
**Retry write** to resend the same request. Changing pods or reconnecting
discards the pending draft.

See [macOS distribution and packaged smoke](distribution.md) to install or
update Relay, start a local HTTPS fixture, or prepare a signed release.

## Develop on macOS

Install Node.js 24 and the repository's pinned Rust toolchain. From the
repository root, run:

```sh
npm ci --prefix apps/desktop
npm --prefix apps/desktop run tauri -- dev
```

## Verify

```sh
npm --prefix apps/desktop test
npm --prefix apps/desktop run build
cargo build -p relay-cli --locked
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --lib --test transport
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked --features custom-protocol --test ipc
```

Set `RELAY_TEST_BIN` to the fixture binary's absolute path if Cargo builds
the Relay CLI outside the root workspace's default target directory.
