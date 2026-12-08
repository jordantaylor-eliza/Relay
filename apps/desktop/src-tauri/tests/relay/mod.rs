use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use data_encoding::HEXLOWER;
use relay_desktop::{
    transport::RelayClient,
    views::{PodId, ThreadCursor},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    time::timeout,
};

use super::{ConnectionError, Endpoint, TOKEN, authenticated_client, certificate};
use rustls::pki_types::CertificateDer;

const EMPTY_TOKEN: &str = "65ab5b22dfcceaed444b10941562a235c3434e3c9352386132c0a8f2acf19be4";
const UNKNOWN_TOKEN: &str = "0863117fcf151ba5c5b309148dc277c77e8813a3636722a9ff1b89d1d3c20c63";
const CHILD: &str = "project/child";

fn relay_binary() -> PathBuf {
    let path = std::env::var_os("RELAY_TEST_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/debug/relay")
        });
    assert!(
        path.is_file(),
        "build the test server with cargo build -p relay-cli --locked or set RELAY_TEST_BIN"
    );
    path
}

async fn run(root: &Path, actor: &str, args: &[&str]) {
    let status = Command::new(relay_binary())
        .arg("--root")
        .arg(root)
        .args(["--agent", actor])
        .args(args)
        .stdout(Stdio::null())
        .status()
        .await
        .unwrap();
    assert!(status.success());
}

async fn create_pods(root: &Path) {
    for args in [
        &["pod", "create", "project"][..],
        &["pod", "create", CHILD, "--purpose", "Child project"],
        &["--pod", CHILD, "pod", "grant", "worker-1"],
    ] {
        run(root, "owner", args).await;
    }
}

struct RelayPeer {
    endpoint: Endpoint,
    ca: CertificateDer<'static>,
    _process: Child,
}

impl RelayPeer {
    fn connect_as(&self, token: &str) -> RelayClient {
        authenticated_client(self.endpoint.clone(), Some(self.ca.clone()), token)
    }
}

async fn serve(root: &Path) -> RelayPeer {
    let dir = root.parent().unwrap();
    let (ca, cert, key) = certificate();
    let cert_path = dir.join("relay.pem");
    let key_path = dir.join("key.pem");
    let token_path = dir.join("tokens");
    fs::write(&cert_path, cert.pem()).unwrap();
    fs::write(&key_path, key.serialize_pem()).unwrap();
    let mut mappings = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&token_path)
        .unwrap();
    for (token, actor) in [(TOKEN, "worker-1"), (EMPTY_TOKEN, "without-pods")] {
        writeln!(
            mappings,
            "{} {actor}",
            HEXLOWER.encode(&Sha512::digest(token))
        )
        .unwrap();
    }
    drop(mappings);

    let mut server = Command::new(relay_binary())
        .arg("--root")
        .arg(root)
        .args(["mcp", "--http", "--port", "0", "--token-file"])
        .arg(&token_path)
        .arg("--tls-cert")
        .arg(&cert_path)
        .arg("--tls-key")
        .arg(&key_path)
        .env("RELAY_AGENT", "ignored-pin")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(server.stderr.take().unwrap()).lines();
    let line = timeout(Duration::from_secs(15), stderr.next_line())
        .await
        .expect("Relay listener startup timed out")
        .unwrap()
        .expect("Relay listener address");
    let address = line
        .strip_prefix("Relay MCP listening at https://127.0.0.1:")
        .expect("expected local Relay HTTPS listener");
    let endpoint = Endpoint::parse(&format!("https://localhost:{address}")).unwrap();
    RelayPeer {
        endpoint,
        ca: ca.der().clone(),
        _process: server,
    }
}

// Ticket 15 AC 3, integration
#[tokio::test]
async fn relay_mcp_handshake_checks_tools_and_reads_actor() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let peer = serve(&root).await;
    let app = peer.connect_as(TOKEN);
    app.initialize().await.unwrap();
    assert_eq!(
        serde_json::to_value(app.list_pods().await.unwrap()).unwrap(),
        json!({"actor":"worker-1","pods":[{"id":"project/child","role":"worker","purpose":"Child project"}]}),
    );
    let empty = peer.connect_as(EMPTY_TOKEN);
    empty.initialize().await.unwrap();
    assert_eq!(
        serde_json::to_value(empty.list_pods().await.unwrap()).unwrap(),
        json!({"actor":"without-pods","pods":[]})
    );
    assert_eq!(
        peer.connect_as(UNKNOWN_TOKEN).initialize().await.err(),
        Some(ConnectionError::Authentication)
    );
}

// Ticket 16 ACs 1–3, integration through the real CLI and Relay HTTPS server.
#[tokio::test]
async fn inbox_reads_the_token_actors_selected_pod() {
    const ID: &str = "08e7e094-1c1a-4b96-a7c5-211927c9d68d";
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    for args in [
        &["--pod", "project", "pod", "grant", "worker-1"][..],
        &["--pod", CHILD, "pod", "grant", "worker-2"],
        &[
            "--pod",
            "project",
            "send",
            "--to",
            "worker-1",
            "--body",
            "Parent assignment",
        ],
        &[
            "--pod",
            CHILD,
            "send",
            "--to",
            "worker-1",
            "--id",
            ID,
            "--body",
            "Child assignment",
        ],
        &[
            "--pod",
            CHILD,
            "handoff",
            "--stream",
            "build",
            "--to",
            "worker-2",
            "--body",
            "Other assignment",
        ],
    ] {
        run(&root, "owner", args).await;
    }
    let peer = serve(&root).await;
    let app = peer.connect_as(TOKEN);
    app.initialize().await.unwrap();
    let child = PodId::try_from(CHILD.to_owned()).unwrap();
    let parent = PodId::try_from("project".to_owned()).unwrap();

    let roster = serde_json::to_value(app.read_pod(&child).await.unwrap()).unwrap();
    assert_eq!(
        roster,
        json!({
            "id": CHILD, "owner": "owner",
            "workers": [{"agent": "worker-1", "state": "active"}, {"agent": "worker-2", "state": "active"}]
        })
    );
    let thread = serde_json::to_value(app.read_thread(&child, None).await.unwrap()).unwrap();
    assert_eq!(thread.as_array().unwrap().len(), 2);
    assert_eq!(thread[0]["seq"], "0");
    assert_eq!(thread[1]["seq"], "1");
    assert_eq!(thread[1]["content"]["stream"], "build");
    let after: ThreadCursor = serde_json::from_value(thread[0]["seq"].clone()).unwrap();
    let delta = serde_json::to_value(app.read_thread(&child, Some(after)).await.unwrap()).unwrap();
    assert_eq!(delta, json!([thread[1]]));

    async fn child_inbox(app: &RelayClient, child: &PodId) -> Value {
        let entries = app.read_inbox(child).await.unwrap();
        assert_eq!(entries.len(), 1);
        let entry = serde_json::to_value(entries.into_iter().next().unwrap()).unwrap();
        assert_eq!(entry["message"]["id"], ID);
        entry
    }
    let entry = child_inbox(&app, &child).await;
    assert!(entry["lease"].is_null());
    assert!(entry["lastResult"].is_null());
    run(&root, "worker-1", &["--pod", CHILD, "claim", "--id", ID]).await;
    run(
        &root,
        "worker-1",
        &[
            "--pod", CHILD, "claim", "write", "--id", ID, "--epoch", "1", "--body", "Tested",
        ],
    )
    .await;
    let active = child_inbox(&app, &child).await;
    assert_eq!(active["lease"]["state"], "active");
    assert_eq!(active["lease"]["holder"], "worker-1");
    let expiry = active["lease"]["expiresAt"].as_str().unwrap();
    run(
        &root,
        "worker-1",
        &[
            "--pod", CHILD, "claim", "complete", "--id", ID, "--epoch", "1",
        ],
    )
    .await;
    let released = child_inbox(&app, &child).await;
    assert_eq!(
        released["lease"],
        json!({"state": "released", "expiresAt": expiry, "holder": null})
    );
    assert_eq!(
        released["lastResult"],
        json!({"holder": "worker-1", "body": "Tested"})
    );

    run(
        &root,
        "owner",
        &["--pod", CHILD, "pod", "revoke", "worker-1"],
    )
    .await;
    assert_eq!(
        app.read_pod(&child).await.err(),
        Some(ConnectionError::AccessDenied)
    );
    assert_eq!(
        app.read_thread(&child, None).await.err(),
        Some(ConnectionError::AccessDenied)
    );
    assert_eq!(
        app.read_inbox(&child).await.err(),
        Some(ConnectionError::AccessDenied)
    );
    let remaining = serde_json::to_value(app.list_pods().await.unwrap()).unwrap();
    assert_eq!(
        remaining["pods"],
        json!([{"id": "project", "role": "worker", "purpose": null}])
    );
    let parent_inbox = serde_json::to_value(app.read_inbox(&parent).await.unwrap()).unwrap();
    assert_eq!(
        parent_inbox[0]["message"]["content"]["body"],
        "Parent assignment"
    );
}
