use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use data_encoding::HEXLOWER;
use http_body_util::Full;
use hyper::{Response, body::Bytes};
use relay_desktop::{
    actions::{Reply, SendMessage, Steer, WorkerTarget},
    transport::{RelayClient, tls_builder},
    views::{PodId, ThreadCursor},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    time::timeout,
};

use super::{
    ConnectionError, Endpoint, PROTOCOL, TOKEN, async_peer, authenticated_client, certificate,
};
use rustls::{RootCertStore, pki_types::CertificateDer};
use uuid::Uuid;

const OWNER_TOKEN: &str = "d9b7c6a510f231a574f42d8de9fe8a1d02b80409b740fa3b00cb68c2bb38f4dd";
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
    for (token, actor) in [
        (TOKEN, "worker-1"),
        (OWNER_TOKEN, "owner"),
        (EMPTY_TOKEN, "without-pods"),
    ] {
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

// Ticket 17 AC 1, integration
#[tokio::test]
async fn message_retry_reuses_uuid_and_preserves_reply_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    run(
        &root,
        "owner",
        &["--pod", "project", "pod", "grant", "worker-1"],
    )
    .await;
    let relay = serve(&root).await;
    let worker = relay.connect_as(TOKEN);
    let owner = relay.connect_as(OWNER_TOKEN);
    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let parent = Uuid::new_v4();
    let reply_id = Uuid::new_v4();

    let mut roots = RootCertStore::empty();
    roots.add(relay.ca.clone()).unwrap();
    let forward = reqwest::Client::builder()
        .tls_backend_preconfigured(
            tls_builder()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
        .https_only(true)
        .no_proxy()
        .build()
        .unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let observed = Arc::clone(&requests);
    let endpoint = relay.endpoint.clone();
    let proxy = async_peer(&rustls::version::TLS13, false, move |request| {
        let forward = forward.clone();
        let endpoint = endpoint.clone();
        let observed = Arc::clone(&observed);
        async move {
            let first_attempt = {
                let mut observed = observed.lock().unwrap();
                let args = &request["params"]["arguments"];
                let first = !observed
                    .iter()
                    .any(|previous: &Value| previous["id"] == args["id"]);
                observed.push(args.clone());
                first
            };
            let result = forward
                .post(endpoint.as_str())
                .bearer_auth(TOKEN)
                .header("mcp-protocol-version", PROTOCOL)
                .header("accept", "application/json, text/event-stream")
                .header("content-type", "application/json")
                .body(request.to_string())
                .send()
                .await
                .unwrap();
            assert_eq!(result.status(), 200);
            let reply = result.bytes().await.unwrap();
            let envelope: Value = serde_json::from_slice(&reply).unwrap();
            assert_eq!(envelope["result"]["isError"], false);
            // Relay accepted the write, but the client cannot decode the acknowledgement.
            let body = if first_attempt {
                Bytes::from_static(b"{")
            } else {
                reply
            };
            Response::builder()
                .header("content-type", "application/json")
                .body(Full::new(body))
                .unwrap()
        }
    })
    .await;
    let app = authenticated_client(proxy.endpoint.clone(), Some(proxy.root.clone()), TOKEN);

    let send = SendMessage {
        pod: pod.clone(),
        id: parent,
        to: vec!["owner".parse().unwrap()],
        body: "First in the child".to_owned(),
    };
    assert_eq!(app.send(send.clone()).await, Err(ConnectionError::Protocol));
    app.send(send).await.unwrap();
    let reply = Reply {
        pod: pod.clone(),
        id: reply_id,
        parent,
        to: vec!["owner".parse().unwrap()],
        body: "Reply in the child".to_owned(),
    };
    assert_eq!(
        app.reply(reply.clone()).await,
        Err(ConnectionError::Protocol)
    );
    app.reply(reply).await.unwrap();

    let requests = requests.lock().unwrap().clone();
    assert_eq!(
        requests,
        [
            json!({"pod": CHILD, "id": parent, "to": ["owner"], "body": "First in the child"}),
            json!({"pod": CHILD, "id": parent, "to": ["owner"], "body": "First in the child"}),
            json!({"pod": CHILD, "id": reply_id, "parent": parent, "to": ["owner"], "body": "Reply in the child"}),
            json!({"pod": CHILD, "id": reply_id, "parent": parent, "to": ["owner"], "body": "Reply in the child"}),
        ]
    );
    let thread = serde_json::to_value(worker.read_thread(&pod, None).await.unwrap()).unwrap();
    assert_eq!(thread.as_array().unwrap().len(), 2);
    assert_eq!(thread[0]["id"], json!(parent));
    assert_eq!(thread[0]["from"], "worker-1");
    assert_eq!(thread[1]["id"], json!(reply_id));
    assert_eq!(thread[1]["content"]["replyTo"], json!(parent));
    assert_eq!(owner.read_inbox(&pod).await.unwrap().len(), 2);
    let other = PodId::try_from("project".to_owned()).unwrap();
    assert!(worker.read_thread(&other, None).await.unwrap().is_empty());
    assert!(owner.read_inbox(&other).await.unwrap().is_empty());
}

// Ticket 17 AC 2, integration
#[tokio::test]
async fn relay_enforces_owner_actions_after_roster_change() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let relay = serve(&root).await;
    let owner = relay.connect_as(OWNER_TOKEN);
    let worker = relay.connect_as(TOKEN);
    let replacement = relay.connect_as(EMPTY_TOKEN);
    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let target = |agent: &str| WorkerTarget {
        pod: pod.clone(),
        agent: agent.parse().unwrap(),
    };
    let steer = || Steer {
        pod: pod.clone(),
        id: Uuid::new_v4(),
        stream: "build".parse().unwrap(),
        body: "Hold the build".to_owned(),
    };

    assert!(replacement.list_pods().await.unwrap().pods.is_empty());
    assert_eq!(worker.list_pods().await.unwrap().pods.len(), 1);
    assert_eq!(
        worker.grant_worker(target("without-pods")).await,
        Err(ConnectionError::AccessDenied)
    );
    assert_eq!(
        worker.revoke_worker(target("worker-1")).await,
        Err(ConnectionError::AccessDenied)
    );
    assert_eq!(
        worker.steer(steer()).await,
        Err(ConnectionError::AccessDenied)
    );

    owner.grant_worker(target("without-pods")).await.unwrap();
    owner.revoke_worker(target("worker-1")).await.unwrap();
    owner.steer(steer()).await.unwrap();
    assert_eq!(
        worker.steer(steer()).await,
        Err(ConnectionError::AccessDenied)
    );
    assert_eq!(
        worker
            .send(SendMessage {
                pod: pod.clone(),
                id: Uuid::new_v4(),
                to: vec!["owner".parse().unwrap()],
                body: "Stale membership".to_owned(),
            })
            .await,
        Err(ConnectionError::AccessDenied),
    );
    let roster = serde_json::to_value(owner.read_pod(&pod).await.unwrap()).unwrap();
    assert_eq!(
        roster["workers"],
        json!([
            {"agent": "worker-1", "state": "revoked"},
            {"agent": "without-pods", "state": "active"}
        ])
    );
    let thread = serde_json::to_value(owner.read_thread(&pod, None).await.unwrap()).unwrap();
    assert_eq!(thread.as_array().unwrap().len(), 1);
    assert_eq!(thread[0]["from"], "owner");
    assert_eq!(thread[0]["content"]["stream"], "build");
    assert_eq!(thread[0]["content"]["type"], "steer");
    assert_eq!(replacement.read_inbox(&pod).await.unwrap().len(), 1);
    assert!(owner.read_inbox(&pod).await.unwrap().is_empty());
}
