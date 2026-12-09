use std::{
    collections::HashMap,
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
    actions::{Claim, Handoff, Reply, SendMessage, Steer, WorkerTarget},
    connections::{ConnectionStatus, Connections, Keychain, Profile, Token},
    joins::{
        ApprovalOutcome, JoinAction, JoinRole, JoinSelection, JoinState, JoinWrite,
        ProjectApproval, ProjectJoin,
    },
    pin::Pin,
    transport::{RelayClient, redeem_invite, tls_builder},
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
use zeroize::Zeroizing;

const OWNER_TOKEN: &str = "d9b7c6a510f231a574f42d8de9fe8a1d02b80409b740fa3b00cb68c2bb38f4dd";
const EMPTY_TOKEN: &str = "65ab5b22dfcceaed444b10941562a235c3434e3c9352386132c0a8f2acf19be4";
const DELEGATE_TOKEN: &str = "289c1a7fec0698fcf524c26bd3309a1d25b75ecad63a54802845a0d4694d386c";
const OUTSIDER_TOKEN: &str = "b6ce35b7c976b55fb0dec8b7028733ad67113ccef1decf33e73c0b6e886a6f30";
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
    pin: Pin,
    _process: Child,
}

impl RelayPeer {
    fn connect_as(&self, token: &str) -> RelayClient {
        authenticated_client(self.endpoint.clone(), Some(self.ca.clone()), token)
    }
}

async fn serve(root: &Path) -> RelayPeer {
    serve_with_worker_token(root, TOKEN).await
}

async fn serve_with_worker_token(root: &Path, worker_token: &str) -> RelayPeer {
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
        (worker_token, "worker-1"),
        (OWNER_TOKEN, "owner"),
        (EMPTY_TOKEN, "without-pods"),
        (DELEGATE_TOKEN, "delegate"),
        (OUTSIDER_TOKEN, "outsider"),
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
        pin: Pin::for_leaf(cert.der()).unwrap(),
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

// Tickets 16 ACs 1–3 and 27 AC 4, integration through the CLI and Relay HTTPS server.
#[tokio::test]
async fn thread_and_roster_follow_the_token_actors_selected_pod() {
    const ID: &str = "08e7e094-1c1a-4b96-a7c5-211927c9d68d";
    let join = Uuid::new_v4().to_string();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    run(
        &root,
        "delegate",
        &["--pod", CHILD, "pod", "join", "request", "--id", &join],
    )
    .await;
    run(
        &root,
        "owner",
        &[
            "--pod",
            CHILD,
            "pod",
            "join",
            "approve",
            &join,
            "--role",
            "subpod_owner",
        ],
    )
    .await;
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

    let listing = serde_json::to_value(app.list_pods().await.unwrap()).unwrap();
    assert_eq!(listing["pods"][0]["head"], "0");
    assert_eq!(listing["pods"][1]["head"], "1");
    let roster = serde_json::to_value(app.read_pod(&child).await.unwrap()).unwrap();
    assert_eq!(
        roster,
        json!({
            "id": CHILD, "owner": "owner", "delegated_owners": ["delegate"],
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
    app.send(SendMessage {
        pod: child.clone(),
        id: Uuid::new_v4(),
        to: vec!["delegate".parse().unwrap()],
        body: "Review the frontend rollout".into(),
    })
    .await
    .unwrap();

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
    let remaining = serde_json::to_value(app.list_pods().await.unwrap()).unwrap();
    assert_eq!(
        remaining["pods"],
        json!([{"id": "project", "role": "worker", "purpose": null, "head": "0"}])
    );
}

async fn lose_first_ack(relay: &RelayPeer) -> (super::Peer, Arc<Mutex<Vec<Value>>>) {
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
    (proxy, requests)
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
    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let parent = Uuid::new_v4();
    let reply_id = Uuid::new_v4();

    let (proxy, requests) = lose_first_ack(&relay).await;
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
    let other = PodId::try_from("project".to_owned()).unwrap();
    assert!(worker.read_thread(&other, None).await.unwrap().is_empty());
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
}

// Ticket 28 AC 2, integration with the real TLS Relay server and desktop client.
#[tokio::test]
async fn relay_https_projects_join_requests_by_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let peer = serve(&root).await;
    let owner = peer.connect_as(OWNER_TOKEN);
    let delegate = peer.connect_as(DELEGATE_TOKEN);
    let requester = peer.connect_as(EMPTY_TOKEN);
    let worker = peer.connect_as(TOKEN);
    let outsider = peer.connect_as(OUTSIDER_TOKEN);
    let parent = PodId::try_from("project".to_owned()).unwrap();
    let child = PodId::try_from(CHILD.to_owned()).unwrap();
    let owner_actor = owner.list_pods().await.unwrap().actor;
    let delegate_actor = delegate.list_pods().await.unwrap().actor;
    let requester_actor = requester.list_pods().await.unwrap().actor;
    let worker_actor = worker.list_pods().await.unwrap().actor;
    let outsider_actor = outsider.list_pods().await.unwrap().actor;
    let delegate_id = Uuid::new_v4();
    delegate
        .write_join_request(
            &delegate_actor,
            JoinWrite {
                pod: child.clone(),
                id: delegate_id,
                action: JoinAction::Request {},
            },
        )
        .await
        .unwrap();
    owner
        .write_join_request(
            &owner_actor,
            JoinWrite {
                pod: child.clone(),
                id: delegate_id,
                action: JoinAction::Approve {
                    role: JoinRole::SubpodOwner,
                },
            },
        )
        .await
        .unwrap();

    let child_request = Uuid::new_v4();
    let parent_request = Uuid::new_v4();
    for (pod, id) in [
        (child.clone(), child_request),
        (parent.clone(), parent_request),
    ] {
        requester
            .write_join_request(
                &requester_actor,
                JoinWrite {
                    pod,
                    id,
                    action: JoinAction::Request {},
                },
            )
            .await
            .unwrap();
    }
    let ids = |records: Vec<relay_desktop::joins::JoinRequest>| {
        records
            .into_iter()
            .map(|request| request.id)
            .collect::<Vec<_>>()
    };
    assert!(requester.list_pods().await.unwrap().pods.is_empty());
    assert_eq!(
        ids(requester
            .list_join_requests(&requester_actor, None)
            .await
            .unwrap()),
        [parent_request, child_request]
    );
    assert_eq!(
        ids(owner
            .list_join_requests(&owner_actor, Some(&parent))
            .await
            .unwrap()),
        [parent_request]
    );
    for (client, actor) in [(&owner, &owner_actor), (&delegate, &delegate_actor)] {
        assert_eq!(
            ids(client
                .list_join_requests(actor, Some(&child))
                .await
                .unwrap()),
            [delegate_id, child_request]
        );
    }
    assert_eq!(
        delegate
            .list_join_requests(&delegate_actor, Some(&parent))
            .await
            .err(),
        Some(ConnectionError::AccessDenied)
    );
    for (client, actor) in [(&worker, &worker_actor), (&outsider, &outsider_actor)] {
        assert_eq!(
            client.list_join_requests(actor, Some(&child)).await.err(),
            Some(ConnectionError::AccessDenied)
        );
        assert!(
            client
                .list_join_requests(actor, None)
                .await
                .unwrap()
                .is_empty()
        );
    }
    assert_eq!(
        requester
            .list_join_requests(&requester_actor, Some(&child))
            .await
            .err(),
        Some(ConnectionError::AccessDenied)
    );
    assert!(owner.read_thread(&child, None).await.unwrap().is_empty());
}

// Ticket 28 AC 4, integration with the real TLS Relay server and desktop client.
#[tokio::test]
async fn relay_https_rechecks_owner_for_join_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let peer = serve(&root).await;
    let owner = peer.connect_as(OWNER_TOKEN);
    let delegate = peer.connect_as(DELEGATE_TOKEN);
    let requester = peer.connect_as(EMPTY_TOKEN);
    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let owner_actor = owner.list_pods().await.unwrap().actor;
    let delegate_actor = delegate.list_pods().await.unwrap().actor;
    let requester_actor = requester.list_pods().await.unwrap().actor;
    let delegate_id = Uuid::new_v4();
    let id = Uuid::new_v4();
    for (client, actor, id) in [
        (&delegate, &delegate_actor, delegate_id),
        (&requester, &requester_actor, id),
    ] {
        client
            .write_join_request(
                actor,
                JoinWrite {
                    pod: pod.clone(),
                    id,
                    action: JoinAction::Request {},
                },
            )
            .await
            .unwrap();
    }
    owner
        .write_join_request(
            &owner_actor,
            JoinWrite {
                pod: pod.clone(),
                id: delegate_id,
                action: JoinAction::Approve {
                    role: JoinRole::SubpodOwner,
                },
            },
        )
        .await
        .unwrap();

    let approve = |role| JoinWrite {
        pod: pod.clone(),
        id,
        action: JoinAction::Approve { role },
    };
    let deny = || JoinWrite {
        pod: pod.clone(),
        id,
        action: JoinAction::Deny {
            reason: Some("Private <reason>".into()),
        },
    };
    assert_eq!(
        delegate
            .write_join_request(&delegate_actor, approve(JoinRole::SubpodOwner))
            .await,
        Err(ConnectionError::AccessDenied)
    );
    delegate
        .write_join_request(&delegate_actor, deny())
        .await
        .unwrap();
    delegate
        .write_join_request(&delegate_actor, deny())
        .await
        .unwrap();
    assert_eq!(
        owner
            .write_join_request(&owner_actor, approve(JoinRole::Worker))
            .await,
        Err(ConnectionError::JoinConflict)
    );
    let own = serde_json::to_value(
        requester
            .list_join_requests(&requester_actor, None)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(own[0]["state"]["status"], "denied");
    assert_eq!(own[0]["state"]["actor"], "delegate");
    assert_eq!(own[0]["state"]["reason"], "Private <reason>");

    run(
        &root,
        "owner",
        &["--pod", CHILD, "pod", "revoke-owner", "delegate"],
    )
    .await;
    assert_eq!(
        delegate.write_join_request(&delegate_actor, deny()).await,
        Err(ConnectionError::AccessDenied)
    );
    assert_eq!(
        delegate
            .write_join_request(&delegate_actor, approve(JoinRole::Worker))
            .await,
        Err(ConnectionError::AccessDenied)
    );
    assert_eq!(
        delegate
            .list_join_requests(&delegate_actor, Some(&pod))
            .await
            .err(),
        Some(ConnectionError::AccessDenied)
    );
    assert_eq!(
        delegate
            .list_join_requests(&delegate_actor, None)
            .await
            .unwrap()
            .len(),
        1
    );
}

// Ticket 29 AC 3, integration through the real Relay HTTPS server.
#[tokio::test]
async fn relay_https_desktop_claim_uses_own_inbox() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    run(
        &root,
        "owner",
        &["--pod", "project", "pod", "grant", "worker-1"],
    )
    .await;
    run(
        &root,
        "owner",
        &["--pod", CHILD, "pod", "grant", "without-pods"],
    )
    .await;
    let id = Uuid::new_v4();
    let relay = serve(&root).await;
    let owner = relay.connect_as(OWNER_TOKEN);
    let worker = relay.connect_as(TOKEN);
    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let parent = PodId::try_from("project".to_owned()).unwrap();
    owner
        .handoff(Handoff {
            pod: pod.clone(),
            id,
            stream: "build".parse().unwrap(),
            to: None,
            all: true,
            body: "Build".into(),
        })
        .await
        .unwrap();

    let owner_actor = owner.list_pods().await.unwrap().actor;
    let worker_actor = worker.list_pods().await.unwrap().actor;
    assert!(matches!(
        owner
            .claim(
                &owner_actor,
                Claim {
                    pod: pod.clone(),
                    id
                }
            )
            .await,
        Err(ConnectionError::ClaimUnavailable)
    ));
    assert!(matches!(
        worker.claim(&worker_actor, Claim { pod: parent, id }).await,
        Err(ConnectionError::ClaimUnavailable)
    ));
    let now = time::UtcDateTime::now();
    let first = worker
        .claim(
            &worker_actor,
            Claim {
                pod: pod.clone(),
                id,
            },
        )
        .await
        .unwrap();
    let expiry = time::UtcDateTime::parse(
        &first.expires_at,
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert!(expiry >= now + time::Duration::minutes(15));
    assert!(expiry <= time::UtcDateTime::now() + time::Duration::minutes(15));
    let next = worker
        .claim(
            &worker_actor,
            Claim {
                pod: pod.clone(),
                id,
            },
        )
        .await
        .unwrap();
    assert_eq!(next.expires_at, first.expires_at);
    assert_eq!(next.epoch, first.epoch);
    let other = relay.connect_as(EMPTY_TOKEN);
    let other_actor = other.list_pods().await.unwrap().actor;
    let other_claim = other
        .claim(
            &other_actor,
            Claim {
                pod: pod.clone(),
                id,
            },
        )
        .await
        .unwrap();
    assert_eq!(other_claim.epoch, "1");
    assert_eq!(worker.read_thread(&pod, None).await.unwrap().len(), 1);
}

// Ticket 29 AC 4, integration with a lost HTTPS acknowledgment after commit.
#[tokio::test]
async fn relay_https_desktop_handoff_retries_once_in_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let relay = serve(&root).await;
    let worker = relay.connect_as(TOKEN);
    let owner = relay.connect_as(OWNER_TOKEN);
    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let parent = PodId::try_from("project".to_owned()).unwrap();
    let (proxy, requests) = lose_first_ack(&relay).await;
    let app = authenticated_client(proxy.endpoint.clone(), Some(proxy.root.clone()), TOKEN);
    let id = Uuid::new_v4();
    let handoff = Handoff {
        pod: pod.clone(),
        id,
        stream: "build".parse().unwrap(),
        to: Some(["owner".parse().unwrap()]),
        all: false,
        body: "Build".into(),
    };
    assert_eq!(
        app.handoff(handoff.clone()).await,
        Err(ConnectionError::Protocol)
    );
    assert_eq!(requests.lock().unwrap().len(), 1);
    app.handoff(handoff).await.unwrap();
    let args = json!({"pod": CHILD, "id": id, "to": ["owner"], "all": false, "stream": "build", "body": "Build"});
    assert_eq!(*requests.lock().unwrap(), [args.clone(), args]);
    let thread = serde_json::to_value(worker.read_thread(&pod, None).await.unwrap()).unwrap();
    assert_eq!(thread.as_array().unwrap().len(), 1);
    assert_eq!(thread[0]["id"], json!(id));
    assert_eq!(thread[0]["from"], "worker-1");
    assert_eq!(thread[0]["content"]["type"], "handoff");
    assert!(owner.read_thread(&parent, None).await.unwrap().is_empty());
}

// Ticket 32 AC 2, integration over the real Relay HTTPS endpoint.
#[tokio::test]
async fn relay_https_project_approval_reports_reviewed_items() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let relay = serve(&root).await;
    let owner = relay.connect_as(OWNER_TOKEN);
    let outsider = relay.connect_as(OUTSIDER_TOKEN);
    let other = relay.connect_as(EMPTY_TOKEN);
    let owner_id = "owner".parse().unwrap();
    let outsider_id = "outsider".parse().unwrap();
    let parent = PodId::try_from("project".to_owned()).unwrap();
    let child = PodId::try_from(CHILD.to_owned()).unwrap();
    let approved = Uuid::new_v4();
    let conflicting = Uuid::new_v4();
    let unreviewed = Uuid::new_v4();
    let missing = Uuid::new_v4();

    for (pod, id) in [(&child, approved), (&parent, conflicting)] {
        outsider
            .write_join_request(
                &outsider_id,
                JoinWrite {
                    pod: pod.clone(),
                    id,
                    action: JoinAction::Request {},
                },
            )
            .await
            .unwrap();
    }
    assert_eq!(
        serde_json::to_value(owner.owner_pending_counts().await.unwrap()).unwrap(),
        json!({"project":2})
    );
    assert!(outsider.owner_pending_counts().await.unwrap().is_empty());
    outsider
        .write_join_request(
            &outsider_id,
            JoinWrite {
                pod: parent.clone(),
                id: conflicting,
                action: JoinAction::Withdraw {},
            },
        )
        .await
        .unwrap();
    other
        .write_join_request(
            &"without-pods".parse().unwrap(),
            JoinWrite {
                pod: child.clone(),
                id: unreviewed,
                action: JoinAction::Request {},
            },
        )
        .await
        .unwrap();

    let batch = || ProjectApproval {
        parent: parent.clone(),
        requests: [
            (&child, approved),
            (&parent, conflicting),
            (&child, missing),
        ]
        .into_iter()
        .map(|(pod, id)| JoinSelection {
            pod: pod.clone(),
            id,
        })
        .collect(),
    };
    assert!(matches!(
        outsider.approve_project(&outsider_id, batch()).await,
        Err(ConnectionError::AccessDenied)
    ));
    let mut duplicate = batch();
    duplicate.requests.push(JoinSelection {
        pod: child.clone(),
        id: approved,
    });
    assert!(matches!(
        owner.approve_project(&owner_id, duplicate).await,
        Err(ConnectionError::InvalidWrite)
    ));
    for _ in 0..2 {
        let results = owner.approve_project(&owner_id, batch()).await.unwrap();
        assert_eq!(
            results.iter().map(|result| result.id).collect::<Vec<_>>(),
            [approved, conflicting, missing]
        );
        assert!(
            matches!(&results[0].outcome, ApprovalOutcome::Approved { request }
            if matches!(&request.state, JoinState::Approved { actor, role: JoinRole::Worker, .. } if actor == &owner_id))
        );
        assert!(matches!(results[1].outcome, ApprovalOutcome::Conflict));
        assert!(matches!(results[2].outcome, ApprovalOutcome::Stale));
    }
    assert_eq!(
        serde_json::to_value(owner.owner_pending_counts().await.unwrap()).unwrap(),
        json!({"project":1})
    );
    assert!(
        owner
            .list_join_requests(&owner_id, Some(&child))
            .await
            .unwrap()
            .iter()
            .any(|item| item.id == unreviewed && matches!(item.state, JoinState::Pending {}))
    );

    let long_parent = "p".repeat(128);
    let long_child = format!("{long_parent}/{}", "c".repeat(128));
    for name in [&long_parent, &long_child] {
        run(&root, "owner", &["pod", "create", name]).await;
    }
    let long_batch = |count| ProjectApproval {
        parent: PodId::try_from(long_parent.clone()).unwrap(),
        requests: (0..count)
            .map(|_| JoinSelection {
                pod: PodId::try_from(long_child.clone()).unwrap(),
                id: Uuid::new_v4(),
            })
            .collect(),
    };
    let results = owner
        .approve_project(&owner_id, long_batch(100))
        .await
        .unwrap();
    assert_eq!(results.len(), 100);
    assert!(
        results
            .iter()
            .all(|result| matches!(result.outcome, ApprovalOutcome::Stale))
    );
    assert!(matches!(
        owner.approve_project(&owner_id, long_batch(101)).await,
        Err(ConnectionError::InvalidWrite)
    ));
}

// Ticket 32 AC 3, integration at the desktop transport boundary.
#[tokio::test]
async fn relay_https_project_join_rechecks_parent_membership() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let relay = serve(&root).await;
    let worker = relay.connect_as(TOKEN);
    let owner = relay.connect_as(OWNER_TOKEN);
    let parent = PodId::try_from("project".to_owned()).unwrap();
    let child = PodId::try_from("project/another".to_owned()).unwrap();
    let actor: relay_schema::Identifier = "worker-1".parse().unwrap();
    let id = Uuid::new_v4();
    let join = || ProjectJoin {
        parent: parent.clone(),
        request: JoinSelection {
            pod: child.clone(),
            id,
        },
    };
    assert!(matches!(
        worker.project_join_targets(&parent).await,
        Err(ConnectionError::AccessDenied)
    ));
    run(&root, "owner", &["pod", "create", "project/another"]).await;
    owner
        .grant_worker(WorkerTarget {
            pod: parent.clone(),
            agent: actor.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(worker.project_join_targets(&parent).await.unwrap()).unwrap(),
        json!(["project/another", CHILD])
    );
    owner
        .revoke_worker(WorkerTarget {
            pod: parent.clone(),
            agent: actor.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        worker.request_project_join(&actor, join()).await,
        Err(ConnectionError::ProjectAccessDenied)
    );
    assert!(
        worker
            .list_join_requests(&actor, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[path = "onboarding.rs"]
mod onboarding;
pub use onboarding::{
    relay_https_bootstrap_keeps_credentials_private,
    relay_https_bootstrap_pins_named_leaf_and_rotates,
};

#[tokio::test]
#[ignore = "requires an unlocked macOS login Keychain and an ad-hoc test binary"]
async fn relay_https_login_keychain_create_reconnect_rotate_and_remove() {
    onboarding::relay_https_login_keychain_create_reconnect_rotate_and_remove().await;
}

#[tokio::test]
async fn relay_https_bootstrap_creates_one_parent_and_resumes() {
    onboarding::relay_https_bootstrap_creates_one_parent_and_resumes().await;
}

#[tokio::test]
async fn relay_https_failed_owner_save_allows_connect_and_remove() {
    onboarding::relay_https_failed_owner_save_allows_connect_and_remove().await;
}

#[tokio::test]
async fn relay_https_bootstrap_bounds_listener_headers_and_files() {
    onboarding::relay_https_bootstrap_bounds_listener_headers_and_files().await;
}

#[tokio::test]
async fn relay_https_onboarding_join_requires_approval() {
    onboarding::relay_https_onboarding_join_requires_approval().await;
}

// Ticket 37, native desktop transport with the real Relay HTTPS listener.
#[tokio::test]
async fn relay_invite_transport_uses_verified_https_without_bearer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let peer = serve(&root).await;
    let output = Command::new(relay_binary())
        .arg("--root")
        .arg(&root)
        .args([
            "--agent",
            "owner",
            "--pod",
            CHILD,
            "--json",
            "pod",
            "invite",
            "issue",
            "without-pods",
        ])
        .output()
        .await
        .unwrap();
    assert!(output.status.success());
    let issued: Value = serde_json::from_slice(&output.stdout).unwrap();
    let secret = issued["secret"].as_str().unwrap();
    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let id = Uuid::new_v4();
    let invalid_pin = Pin::parse(&"0".repeat(128)).unwrap();
    assert!(matches!(
        redeem_invite(
            peer.endpoint.clone(),
            Some(invalid_pin),
            pod.clone(),
            id,
            secret
        )
        .await,
        Err(ConnectionError::Unreachable)
    ));
    let pending = redeem_invite(
        peer.endpoint.clone(),
        Some(peer.pin),
        pod.clone(),
        id,
        secret,
    )
    .await
    .unwrap();
    assert_eq!(pending.id, id);
    assert_eq!(pending.requester.as_str(), "without-pods");
    assert!(matches!(pending.state, JoinState::Pending {}));
    let replay = redeem_invite(peer.endpoint.clone(), Some(peer.pin), pod, id, secret)
        .await
        .unwrap();
    assert_eq!(replay.id, pending.id);
    let bearer = peer.connect_as(EMPTY_TOKEN);
    bearer.initialize().await.unwrap();
    assert!(bearer.list_pods().await.unwrap().pods.is_empty());
}

#[derive(Default)]
struct FixtureKeychain(HashMap<Endpoint, (Profile, Token)>);

impl Keychain for FixtureKeychain {
    fn profiles(&self) -> Result<Vec<Profile>, ConnectionError> {
        Ok(self
            .0
            .values()
            .map(|(profile, _)| profile.clone())
            .collect())
    }

    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError> {
        Ok(self.0.get(endpoint).map(|(_, token)| token.clone()))
    }

    fn set(&mut self, profile: &Profile, token: &Token, _: bool) -> Result<(), ConnectionError> {
        self.0
            .insert(profile.endpoint.clone(), (profile.clone(), token.clone()));
        Ok(())
    }

    fn delete(&mut self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        self.0.remove(endpoint);
        Ok(())
    }
}

async fn fixture_network(worker_token: &str) -> (tempfile::TempDir, RelayPeer) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    create_pods(&root).await;
    let peer = serve_with_worker_token(&root, worker_token).await;
    (dir, peer)
}

async fn connect_network(
    connections: &Connections<FixtureKeychain>,
    peer: &RelayPeer,
    token: Option<&str>,
    name: Option<&str>,
) -> Result<Uuid, ConnectionError> {
    let status = connections
        .connect(
            peer.endpoint.clone(),
            token.map(|token| Zeroizing::new(token.as_bytes().to_vec())),
            name.map(str::to_owned),
            None,
            |endpoint, token, _| {
                Ok(authenticated_client(
                    endpoint,
                    Some(peer.ca.clone()),
                    std::str::from_utf8(token).unwrap(),
                ))
            },
        )
        .await?;
    let ConnectionStatus::Connected {
        session_id,
        listing,
        ..
    } = status
    else {
        panic!("expected authenticated session");
    };
    assert_eq!(listing.actor.as_str(), "worker-1");
    assert!(listing.pods[0].id == PodId::try_from(CHILD.to_owned()).unwrap());
    Ok(session_id)
}

// Ticket 33 AC 2, integration with separate Relay HTTPS servers.
#[tokio::test]
async fn relay_https_network_sessions_isolate_equal_pod_and_actor_ids() {
    let (_dir_a, a) = fixture_network(TOKEN).await;
    let (_dir_b, b) = fixture_network(UNKNOWN_TOKEN).await;
    let connections = Connections::new(FixtureKeychain::default());
    let a = connect_network(&connections, &a, Some(TOKEN), Some("Customer A"))
        .await
        .unwrap();
    let b = connect_network(&connections, &b, Some(UNKNOWN_TOKEN), Some("Customer B"))
        .await
        .unwrap();
    assert_ne!(a, b);

    let pod = PodId::try_from(CHILD.to_owned()).unwrap();
    let id = Uuid::new_v4();
    for (session, body) in [(a, "A only"), (b, "B only")] {
        connections
            .call(session, async |session| {
                session
                    .client
                    .send(SendMessage {
                        id,
                        pod: pod.clone(),
                        to: vec!["owner".parse().unwrap()],
                        body: body.into(),
                    })
                    .await
            })
            .await
            .unwrap();
    }
    for (session, body) in [(a, "A only"), (b, "B only")] {
        let messages = connections
            .call(session, async |session| {
                session.client.read_thread(&pod, None).await
            })
            .await
            .unwrap();
        let messages = serde_json::to_value(messages).unwrap();
        assert_eq!(messages.as_array().unwrap().len(), 1);
        assert_eq!(messages[0]["from"], "worker-1");
        assert_eq!(messages[0]["content"]["body"], body);
    }
}

// Ticket 33 AC 4, integration with separate Relay HTTPS servers.
#[tokio::test]
async fn relay_https_profiles_never_reuse_credentials_or_apply_late_responses() {
    let (_dir_a, a) = fixture_network(TOKEN).await;
    let (_dir_b, b) = fixture_network(UNKNOWN_TOKEN).await;
    let connections = Connections::new(FixtureKeychain::default());
    let old_a = connect_network(&connections, &a, Some(TOKEN), Some("Customer A"))
        .await
        .unwrap();
    assert_eq!(
        connect_network(&connections, &b, None, Some("Customer B")).await,
        Err(ConnectionError::TokenRequired)
    );
    assert_eq!(
        connect_network(&connections, &b, Some(TOKEN), Some("Customer B")).await,
        Err(ConnectionError::Authentication)
    );
    assert_eq!(connections.status().unwrap().len(), 1);
    let b = connect_network(&connections, &b, Some(UNKNOWN_TOKEN), Some("Customer B"))
        .await
        .unwrap();

    let ready = tokio::sync::Notify::new();
    let release = tokio::sync::Notify::new();
    let late = connections.call(old_a, async |session| {
        let listing = session.list_pods().await?;
        ready.notify_one();
        release.notified().await;
        Ok(listing)
    });
    let rotate = async {
        ready.notified().await;
        connections.disconnect(&a.endpoint);
        assert_eq!(
            connect_network(&connections, &a, Some(UNKNOWN_TOKEN), None).await,
            Err(ConnectionError::Authentication)
        );
        let replacement = connect_network(&connections, &a, None, None).await.unwrap();
        assert_ne!(old_a, replacement);
        assert!(
            connections
                .call(b, async |session| session.list_pods().await)
                .await
                .is_ok()
        );
        assert_eq!(
            connections
                .call(old_a, async |_| -> Result<(), ConnectionError> {
                    panic!("stale write reached a client")
                })
                .await,
            Err(ConnectionError::Disconnected)
        );
        release.notify_one();
    };
    let (late, ()) = tokio::join!(late, rotate);
    assert!(matches!(late, Err(ConnectionError::Disconnected)));
    connections.forget(&a.endpoint).unwrap();
    assert!(
        matches!(&connections.status().unwrap()[..], [ConnectionStatus::Connected { session_id, .. }] if *session_id == b)
    );
}
