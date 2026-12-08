# Relay desktop

Run the app on macOS 14 or later. Enter the full Relay HTTPS endpoint, including
`/mcp`, and the bearer token provided by the Relay operator. The certificate
must match the endpoint host and be trusted by macOS. The server must expose
`pod_list`, `pod_show`, `thread`, and `inbox`.
[Relay HTTPS and token setup](../../README.md#streamable-http-with-bearer-tokens)

After the first successful connection, choose **Reconnect** with a blank token
to reuse the saved credential for that endpoint. **Disconnect** clears the
current session. **Forget connection** also removes the saved Keychain item.
Select a pod or subpod to read its roster, thread, stream events, and your inbox.
The app refreshes the pod list and selected views every five seconds while it is
in the foreground. Choose **Refresh** to update them immediately.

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
