# macOS distribution and packaged smoke

## Install or update Relay

Relay supports macOS 14 and later on Apple Silicon and Intel. Get the DMG from
the release operator. Open it, drag Relay into Applications, eject the image,
and open Relay from Applications. A signed release is Developer ID signed
and notarized and opens through Gatekeeper. To verify a signed download before
opening it, run `xcrun stapler validate /path/to/Relay.dmg`. After copying the
app, run `spctl --assess --type execute --verbose=2 /Applications/Relay.app`.

For an unsigned test build, download the `relay-macos-universal-unsigned`
artifact from the intended GitHub CI run and extract its DMG. Confirm the run
belongs to the intended commit. In an unsealed preview, Relay checks the
bundled helper's ad-hoc signature for integrity only. The signature provides
no signing identity. After copying Relay into Applications, try
Control-clicking (right-clicking) the app in Finder and choosing **Open**.
On current macOS versions, after the first blocked launch, use **System
Settings → Privacy & Security → Open Anyway** and approve the prompt. If
Finder continues to refuse the test build and you have verified its
provenance, you can remove the quarantine attribute from this copy only with
`xattr -dr com.apple.quarantine /Applications/Relay.app`, then open it again.
[Apple guidance for opening apps](https://support.apple.com/en-us/102445)
[Apple's ad-hoc signature flag](https://developer.apple.com/documentation/security/seccodesignatureflags/adhoc)

To find a new DMG, select **Download update** in Settings. This opens the
private GitHub Releases page in your browser; sign in with repository access.
Quit Relay and replace Relay.app in Applications from the new DMG.
Reopen it, choose **Reconnect** with a blank token, and confirm the expected actor. macOS may ask
for Keychain access when the signing identity changes. If necessary, allow
the verified copy to read the Relay item or select **Forget connection** and
enter the token again. Download and installation are manual.

## Connect to a Relay HTTPS host

Use a dedicated Relay root for the agents and their pods. Generate a
different random token for every agent, store only the SHA-512 digests on the
server, and give each agent their raw token through a private channel.
Follow [Relay's bearer-token format and rotation instructions](../../README.md#streamable-http-with-bearer-tokens).
For a remote host, use a PEM certificate chain that macOS trusts and that
covers the hostname in the app's HTTPS URL. Restrict the private key and
token mapping to the Relay operator.

```sh
relay --root "$RELAY_ROOT" mcp --http --bind 192.0.2.10 --port 8443 \
  --allow-host relay.example.com --token-file "$relay_private/tokens" \
  --tls-cert /path/to/fullchain.pem --tls-key /path/to/privkey.pem
```

Substitute the server's bind IP and actual DNS name. Enter
`https://relay.example.com:8443/mcp` with the matching hostname in Relay.
Native TLS uses TLS 1.3 and prefers hybrid `X25519MLKEM768` with a verified
classical fallback. [Relay native TLS setup](../../README.md#native-tls)

## Create a workspace in the desktop app

On first run, select **Create a new workspace** and enter a parent pod name
and purpose. The app uses the Relay binary included in the bundle. You
can restart the app and select **Resume setup** after an interruption or
**Reconnect** when the workspace is ready.

Relay first probes the Data Protection Keychain for a non-synchronizing,
device-only owner credential. The signed release enables this store with the
app's Keychain Sharing entitlements and `Contents/embedded.provisionprofile`.
Keep the same signing team for later builds to preserve protected Keychain
access. [Signed release setup](#enable-signed-releases)
[Apple provisioning profiles](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles)

Unsigned or ad-hoc builds can create the credential in the login Keychain
when the protected write returns `errSecMissingEntitlement (-34018)`. The
login credential does not sync to iCloud. It travels with the login Keychain
file through Time Machine backups and Migration Assistant. Apps with access
can read it while the login Keychain is unlocked, usually for the entire login
session. Other apps can ask for access through a macOS prompt.
[Apple's macOS Keychain implementations](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains),
[copying Keychains](https://support.apple.com/guide/keychain-access/kyca1121/mac),
[restoring a Keychain file](https://support.apple.com/guide/keychain-access/kyca2423/mac),
and [app access prompts](https://support.apple.com/guide/mac-help/kychn002/mac).

On reconnect, a signed build uses the protected credential if one exists.
Otherwise, Relay checks for a login credential only if the workspace has an
owner mapping. If the credential's SHA-512 digest matches the owner mapping,
Relay saves it to the Data Protection Keychain and removes the login copy.
macOS may prompt for permission to read the preview credential. Join stays
available if Relay cannot use either store. Use **Abandon setup** to remove
an unfinished workspace.

Use **Settings → Connect a local agent** for the endpoint, certificate pin,
and CLI or stdio setup. Register a separate bearer and provide it privately.
Approve the agent's request in **Requests**. Share a new certificate pin after
rotation. Run agents under a separate macOS account or an isolation boundary
that denies filesystem access to the owner's app data. An agent with
unrestricted filesystem access as the owner can read the workspace.

### Packaged login Keychain smoke

Use a test macOS account with an unlocked login Keychain and no saved Relay
connection. Mount an ad-hoc-signed DMG and confirm the app seal with
`codesign --verify --strict --deep /Volumes/Relay/Relay.app`. Open Relay from
the mounted DMG and confirm **Create a new workspace** is available. Check the
login Keychain notice on the form, then create a pod. Use Keychain Access to
confirm the generic password with service
`com.jordantaylor-eliza.relay.workspace-owner` is in the login Keychain.
Leave **Show password** off. Quit and reopen the same app, reconnect, and
confirm the same pod opens. Rotate the certificate in Settings, remove the
workspace, and confirm the Keychain entry disappears.

### Packaged signed Keychain smoke

From the signed DMG, install Relay and create a disposable local workspace.
Confirm that its owner can reconnect after restarting the app. On a test
account with a local workspace created by the unsigned preview, upgrade to
the signed app and choose **Reconnect** with a blank token. Confirm that the
owner reconnects and the matching login Keychain item disappears.

## Run the desktop app locally

On macOS 14 or later, install the Xcode Command Line Tools, Rust through
rustup, and Node.js 24 with npm. From the repository root, run:

```sh
scripts/dev-desktop.sh
scripts/dev-desktop.sh --packaged  # Build and open a local unsigned Relay.app.
```

Both launch modes open the client. Connect it to your HTTPS host or reconnect
to the endpoint already saved in Keychain.

To run the demo, use OpenSSL 3.5 or later and start a Tauri dev session with:

```sh
scripts/dev-desktop.sh --demo --copy-owner-token
```

Enter `https://127.0.0.1:18444/mcp` and paste the token, then clear the
clipboard with `pbcopy </dev/null`. If you skip `--copy-owner-token`, copy
the owner token when needed with `pbcopy < .relay-dev/demo/dev-owner.token`.
Use `.relay-dev/demo/dev-worker.token` to connect as the worker. The demo app
uses its own CA for that endpoint and keeps the connection in memory until
you quit. It leaves macOS certificate trust and saved connections alone.

The fixture binds to `127.0.0.1` on port `18444`. It seeds `relay` and
its `frontend`, `backend`, and `outcome-a` subpods with demo messages and
two one-day claims for CLI and MCP use. Repeat launches reuse the private
`.relay-dev/` directory and its one-year certificates. If the certificates
expire or you want fresh demo data, clean the fixture and start again.

Quit Relay or press Control-C in the Tauri dev terminal to close the app.
Run `scripts/dev-desktop.sh stop` to stop the HTTPS listener and keep the
fixture. Run `scripts/dev-desktop.sh clean` to delete the local demo data and
tokens. If the launcher warns about the retired Relay Desktop Dev CA, select
that certificate in the login Keychain in Keychain Access and remove its SSL
trust. Use **Forget connection** if the connection screen still shows the old
demo endpoint `https://localhost:18443/mcp`.

### Desktop launcher with and without --demo smoke

1. In a fresh checkout, run `scripts/dev-desktop.sh`. Confirm Relay shows
   connection setup or a saved real endpoint, creates no `.relay-dev`
   directory, and starts no fixture listener.
2. Quit and run `scripts/dev-desktop.sh --demo`. Enter the printed endpoint
   and test token. Verify the actor and the seeded pods. Quit and keep the
   fixture server and files running.
3. Relaunch normally and with `--packaged`. Verify each keeps any ordinary
   saved connection. Enter the demo endpoint with a blank token, then with
   the fixture token. Expect a token-required error and a connection error
   respectively. The demo pods should be absent in both modes.
4. Run `stop` to verify the listener stops and the files remain. Run `clean`
   to verify the checkout-local fixture files are removed.

### Run a local HTTPS fixture on one Mac

The manual setup below remains available for the release smoke procedure.
Use a fresh root and OpenSSL 3.5 or later. Keep this shell open for the smoke.
The fixture uses a two-day local CA and a certificate for `localhost`.

```sh
relay_private=$(mktemp -d)
(
  set -e
  umask 077
  cd "$relay_private"
  openssl req -x509 -newkey rsa:2048 -noenc -days 2 \
    -subj '/CN=Relay Desktop Smoke CA' \
    -addext 'basicConstraints=critical,CA:TRUE,pathlen:0' \
    -addext 'keyUsage=critical,keyCertSign,cRLSign' \
    -keyout ca.key -out ca.pem
  openssl req -new -newkey rsa:2048 -noenc -subj '/CN=localhost' \
    -keyout server.key -out server.csr
  cat > server.ext <<'EXT'
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature
extendedKeyUsage=serverAuth
subjectAltName=DNS:localhost
authorityKeyIdentifier=keyid:always
EXT
  openssl x509 -req -in server.csr -CA ca.pem -CAkey ca.key -CAcreateserial \
    -days 2 -extfile server.ext -out server.pem
  for actor in smoke-owner smoke-worker; do
    openssl rand -hex 32 > "$actor.token"
    tr -d '\n' < "$actor.token" | openssl dgst -sha512 -r |
      awk -v actor="$actor" '{print $1, actor}' >> tokens
  done
)
```

Add the temporary CA to your login Keychain with SSL trust for `localhost`.
Approve the macOS authorization prompt as the logged-in user and verify that
macOS accepts the server certificate before opening Relay.

```sh
security add-trusted-cert -r trustRoot -p ssl -s localhost \
  -k "$HOME/Library/Keychains/login.keychain-db" "$relay_private/ca.pem"
security verify-cert -p ssl -s localhost -c "$relay_private/server.pem"
```

Seed a parent and subpod, grant the worker access to both, and create an
active lease in the subpod. The CLI pins identity through `RELAY_AGENT` for
this local bootstrap. HTTPS derives identity from the bearer token.

```sh
fixture_root="$relay_private/root"
owner() { RELAY_AGENT=smoke-owner relay --root "$fixture_root" "$@"; }
worker() { RELAY_AGENT=smoke-worker relay --root "$fixture_root" "$@"; }
owner pod create smoke --purpose 'Packaging smoke'
owner pod create smoke/lane --purpose 'Packaging smoke lane'
owner --pod smoke pod grant smoke-worker
owner --pod smoke/lane pod grant smoke-worker
message_id=$(uuidgen | tr '[:upper:]' '[:lower:]')
owner --pod smoke/lane send --id "$message_id" --to smoke-worker --body 'Smoke assignment'
worker --pod smoke/lane claim --id "$message_id" --ttl 60
relay --root "$fixture_root" mcp --http --port 18443 \
  --token-file "$relay_private/tokens" --tls-cert "$relay_private/server.pem" \
  --tls-key "$relay_private/server.key" &
relay_pid=$!
```

Use `https://localhost:18443/mcp`. To confirm that native Relay can negotiate
hybrid TLS 1.3, run the following and look for successful verification and
`X25519MLKEM768`.

```sh
openssl s_client -brief -connect localhost:18443 -servername localhost \
  -CAfile "$relay_private/ca.pem" -verify_hostname localhost -verify_return_error \
  -tls1_3 -groups X25519MLKEM768 </dev/null
```

## Packaged macOS smoke

### Fresh preview install and upgrade smoke

1. Use a disposable macOS home with no Relay Keychain item. Run the
   [preview installer](../../README.md#install-on-macos) and launch the
   packaged app. Confirm the setup screen appears without a saved endpoint,
   and the home has no Relay root or demo fixture.
2. Start a Relay host with a new, explicitly selected root and connect.
   Verify the authenticated app lists no pods. Create a parent pod and send
   a message to make the upgrade check observable.
3. Install a newer preview CLI, replace the app, and reopen it. Verify
   **Reconnect** works with the saved token and the pod and message survive.

### Connected client smoke

Mount the DMG, copy Relay.app out, and run that copy. Use a signed release
candidate for release sign-off and the unsigned CI DMG while signing setup
is pending. Use the fixture or equivalent dedicated test pods and HTTPS
credentials. For the local fixture you can paste a token without displaying
it by running `tr -d '\n' < "$relay_private/smoke-worker.token" | pbcopy`
and clearing the clipboard after pasting with `pbcopy </dev/null`. Substitute
`smoke-owner.token` when switching to the owner.

1. **Connect and restore.** Enter the HTTPS endpoint and worker token. Confirm
   the displayed actor, then select the parent pod and its subpod and confirm
   the worker role for each in the sidebar. Quit
   Relay and reopen the same installed copy. Confirm the saved endpoint
   appears. Choose **Reconnect** with a blank token and verify that the
   actor and pods reappear. If Keychain prompts, approve access
   for this copy and confirm that Relay resumes.
2. **Worker reads and writes.** Select `smoke/lane`. Read the seeded thread
   message and confirm **Tasks** is absent. Send to `smoke-owner`, reply to the seeded
   message, and verify both thread entries appear. Open **Activity** and **Roster**.
3. **Forget.** Open **Settings**, choose **Forget connection**, then quit and reopen Relay. Confirm
   setup is empty. Enter the same endpoint with a blank token and confirm
   Relay requires a token.
4. **Owner reads and writes.** Enter the owner token and select both pods in
   turn to confirm the owner role. In `smoke/lane`, verify the worker's send and reply in the
   thread, then use **Steer a stream** with stream `smoke-stream`. Verify
   the steer appears in the thread. Open **Roster**, grant `smoke-observer`, and confirm the
   roster shows it as active. Select **Revoke smoke-worker** and confirm
   permanent revocation.
5. **Worker loses access.** Forget the owner connection from **Settings** and reconnect using
   the original worker token. Choose **Refresh**. Confirm `smoke` stays in
   the worker's list, `smoke/lane` is gone, and its thread and write
   controls are unavailable. With a host reachable by both Macs, keep the
   worker view open on a second Mac during revocation and confirm **Refresh**
   clears the already selected subpod.
6. **Record and clean up.** Record the DMG variant, macOS version,
   architectures and step outcomes. Redact endpoint details, credentials,
   and message and result bodies before sharing screenshots or output.
   Forget the test connection, quit Relay, stop the fixture, and remove its
   trust setting, CA certificate and temporary files.

```sh
kill "$relay_pid"
security remove-trusted-cert "$relay_private/ca.pem"
ca_sha256=$(openssl x509 -in "$relay_private/ca.pem" -noout -fingerprint -sha256 |
  cut -d= -f2 | tr -d ':')
security delete-certificate -Z "$ca_sha256" "$HOME/Library/Keychains/login.keychain-db"
rm -rf "$relay_private"
```


### Two Relay endpoints and Keychain smoke

Use two dedicated HTTPS fixtures as described above, with separate roots, ports,
actors, and bearer tokens. Create a pod with the same ID on both servers.

1. Save the first endpoint in the previous one-connection build. Quit it and
   open the new packaged app. Reconnect to the first profile with a blank token.
   Confirm its authenticated actor and channel appear.
2. In **Settings**, choose **Add network**. Enter the second endpoint and
   confirm it requires a token. Enter the second token and a network name.
   Confirm both network groups show their own actors and channels.
3. Select the same channel ID under each network. Enter a different draft in
   each and switch back to verify the drafts stay with their channels.
4. Disconnect the first network in **Settings**. In **Requests**, confirm the
   first network shows **Disconnected** and the second network still loads.
5. Quit and reopen the same packaged copy. Reconnect to both saved profiles
   with blank tokens. Forget the first, quit and reopen again. Confirm the
   first endpoint requires a token and the second reconnects with a blank
   token.
6. Forget the remaining test profile. Stop both fixtures and remove the
   temporary CA and trust setting.


## Enable signed releases

As `jordantaylor-eliza`, open the Relay repository's **Settings → Environments
→ New environment**, name it `release`, and choose **Configure environment**.
Under **Deployment branches and tags**, choose **Selected branches and tags**
and add a **Branch** rule for `main`. Set this rule before adding secrets.
Limit write access to `main` to people you trust to change release workflows.
Workflows on that branch can request the environment. Private repositories
need GitHub Pro, Team, or Enterprise for deployment branch rules and
environment secrets.
[GitHub environment setup](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments)

Use **Add secret** under **Environment secrets** to add these seven values.
Store them only in `release`.

| Secret | How to create it |
| --- | --- |
| `APPLE_CERTIFICATE` | Create a **Developer ID Application** certificate using the Apple Developer account and a Mac that holds the matching private key. Import the certificate into Keychain Access, select the identity under **My Certificates**, and export the certificate and private key as a password-protected `.p12`. Store the Base64-encoded file by running `base64 -i DeveloperIDApplication.p12 \| gh secret set APPLE_CERTIFICATE --env release -R jordantaylor-eliza/Relay`. [Create a Developer ID certificate](https://developer.apple.com/help/account/certificates/create-developer-id-certificates/) |
| `APPLE_CERTIFICATE_PASSWORD` | Use the password chosen when exporting the `.p12`. |
| `APPLE_TEAM_ID` | Copy the ten-character **Team ID** from **Membership details** in the Apple Developer account. [Find the Team ID](https://developer.apple.com/help/account/manage-your-team/locate-your-team-id/) |
| `APPLE_PROVISIONING_PROFILE` | Base64-encode the **Developer ID** provisioning profile for `com.jordantaylor-eliza.relay`. Follow the steps below. |
| `APPLE_API_KEY` | In App Store Connect **Users and Access → Integrations → App Store Connect API**, create a **Team Key** with the Developer role and copy its Key ID. [Apple team API keys](https://developer.apple.com/documentation/appstoreconnectapi/creating-api-keys-for-app-store-connect-api) |
| `APPLE_API_ISSUER` | Copy the Issuer ID above the App Store Connect team keys table. |
| `APPLE_API_KEY_P8` | Download the team API key once and store the full `.p8` file contents, including the header and footer. To upload the file directly, run `gh secret set APPLE_API_KEY_P8 --env release -R jordantaylor-eliza/Relay < AuthKey_KEY_ID.p8`, substituting your downloaded filename. |

1. In Apple Developer **Certificates, Identifiers & Profiles → Identifiers**,
   register or select the explicit App ID `com.jordantaylor-eliza.relay` on the
   same team as the signing certificate. Apple grants Keychain Access to every
   App ID. The release workflow sets the Keychain Sharing group to
   `TEAMID.com.jordantaylor-eliza.relay`. [Apple Keychain Sharing guidance](https://developer.apple.com/forums/thread/782084)
2. In **Profiles**, choose **+**, then **Developer ID** under **Distribution**.
   Select the Relay App ID and the Developer ID Application certificate you
   exported for `APPLE_CERTIFICATE`. Generate and download the profile.
3. From the download directory, upload the profile without printing it.
   Substitute the downloaded filename for `Relay.provisionprofile`.

   ```sh
   base64 -i Relay.provisionprofile | gh secret set APPLE_PROVISIONING_PROFILE --env release -R jordantaylor-eliza/Relay
   ```

After the workflow reaches `main`, sign in as `jordantaylor-eliza` and choose
**Actions → macOS release → Run workflow** with `main` selected. The workflow
requires both the original actor and the triggering actor to be
`jordantaylor-eliza` before it reads the release secrets. You can also
dispatch from GitHub CLI while signed in as the owner.

```sh
gh workflow run macos-release.yml -R jordantaylor-eliza/Relay --ref main
```

A successful run uploads `relay-macos-universal-signed` containing
`Relay-macos-universal.dmg`, a signed, notarized, and stapled universal DMG.
The job verifies both slices, hardened runtime, code signatures, the match
between app entitlements and the profile, Gatekeeper, and the staple. Download
the artifact and run the packaged smoke before distributing it to the team. If
Apple rejects the submission, inspect the notarization history and submission
log with `xcrun notarytool history` and `xcrun notarytool log` using your team
credentials. [Apple notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)
