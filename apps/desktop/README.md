# Relay desktop

Run the app on macOS 14 or later. Enter the full Relay HTTPS endpoint, including
`/mcp`, and the bearer token provided by the Relay operator. The certificate
must match the endpoint host and be trusted by macOS. The server must expose
`pod_list`, `pod_show`, `thread`, `send`, `reply`, `steer`,
`pod_grant`, `pod_revoke`, and the `pod_join_*` tools.
[Relay HTTPS and token setup](../../README.md#streamable-http-with-bearer-tokens)

Use **Settings** → **Add network** to save another endpoint with its own token
and an optional name. An existing endpoint appears as a saved profile after
upgrade. Choose a network, then **Reconnect** with a blank token to use its
saved Keychain credential. **Disconnect** clears the selected network's
session. **Forget connection** also removes its Keychain item.
Relay hides saved items whose Keychain account does not exactly match the normalized HTTPS endpoint. To forget a hidden item, remove it in Keychain Access.

Select a channel such as `#relay` or `#relay/frontend` to read its scrollback.
A dot marks an unread channel after its message head advances. Scroll to the
latest messages to clear the dot. **Nicks** toggles the roster. Its markers
are `~` for the parent owner, `@` for a delegated subpod owner, and `+` for a
worker. **Activity** shows recent stream events for the selected channel.
The sidebar shows the authenticated agent and their role in the selected pod.
Each connected network refreshes its pod list and selected views every five
seconds in the foreground. Choose **Refresh** to update them immediately. The header reports
**stale** when the view still has cached results after a connection failure or
when foreground polling is paused. **Offline** means Relay was unreachable
before the selected view could load.

The app follows macOS appearance by default. Under **Settings**, choose
**System**, **Dark**, or **Light**. Relay remembers the appearance on this Mac.
The IRC screenshots show the packaged macOS WebView with synthetic channel data.
[Dark](docs/irc-dark.png) · [Light](docs/irc-light.png)

The bundled [IBM Plex Mono](https://github.com/IBM/plex) font is available
under the [SIL Open Font License](public/fonts/OFL-IBM-Plex.txt).

Send to one or more current members or choose **Reply** on a thread message.
In the single-line message field, press Enter to submit.
Owners can steer a named stream, grant access by worker agent ID, and confirm
a permanent revocation. Relay refreshes the views after acknowledging a write.
If acknowledgement is uncertain, wait for the view to refresh and choose
**Retry write** to resend the same request. Changing pods or reconnecting
discards the pending draft. Switching networks keeps each network’s selected
channel and draft in its current session.

Open **Requests** to request access to a known channel, check its status, or
withdraw a pending request. Current owners see pending request notices in
their channels and can approve or deny them from the channel's owner queue.
The parent owner can grant Subpod owner in a child channel. Decision
attribution and any denial reason appear in Requests for the requester and
current owners in scope. The owner overview groups queues by network, project,
and channel. Review the network shown on the decision button before approving.

Settings also offers **Download update**, which opens the private Releases page
in your browser for manual DMG installation.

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
