use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Cursor, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use data_encoding::HEXLOWER;
use rcgen::PublicKeyData;
use rustls::{
    ClientConfig, ClientConnection, NamedGroup, ProtocolVersion, RootCertStore, StreamOwned,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use tempfile::tempdir;
use ureq::{
    Agent, Body, SendBody,
    http::{Request, Response, StatusCode, request::Builder},
};

use super::{ID, at, fails, output};

#[path = "hosted.rs"]
mod hosted;

pub(super) const ALICE: &str = "19e7bdbb19b678b42e99bb97a2ebf2e76c56179deadaf00f28a6b58546daed72";
pub(super) const BOB: &str = "65ab5b22dfcceaed444b10941562a235c3434e3c9352386132c0a8f2acf19be4";
pub(super) const UNKNOWN: &str = "0863117fcf151ba5c5b309148dc277c77e8813a3636722a9ff1b89d1d3c20c63";
const MCP_PROTOCOL: &str = "2025-11-25";
const ACCEPT: &str = "application/json, text/event-stream";
const TEST_TIMEOUT: Duration = Duration::from_secs(25);

pub(super) struct Server {
    child: Child,
    stderr: mpsc::Receiver<String>,
    startup_log: String,
    pub(super) url: String,
    pub(super) addr: SocketAddr,
}

impl Server {
    fn start(root: &Path, token_file: &Path, args: &[&str]) -> Self {
        Self::spawn(
            Command::new(assert_cmd::cargo::cargo_bin!("relay"))
                .env_remove("RELAY_ROOT")
                .env("RELAY_AGENT", "inherited-agent")
                .arg("--root")
                .arg(root)
                .args(["mcp", "--http", "--port", "0", "--token-file"])
                .arg(token_file)
                .args(args),
        )
    }

    fn spawn(command: &mut Command) -> Self {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (send, stderr) = mpsc::channel();
        let pipe = child.stderr.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(pipe).lines() {
                if send.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut server = Self {
            child,
            stderr,
            startup_log: String::new(),
            url: String::new(),
            addr: "127.0.0.1:0".parse().unwrap(),
        };
        let line = server
            .stderr
            .recv_timeout(TEST_TIMEOUT)
            .expect("MCP listener status");
        server.url = line
            .strip_prefix("Relay MCP listening at ")
            .unwrap_or_else(|| panic!("{line}"))
            .to_owned();
        server.addr = server
            .url
            .split_once("://")
            .unwrap()
            .1
            .strip_suffix("/mcp")
            .unwrap()
            .parse()
            .unwrap();
        server.startup_log = line;
        server
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn mapping(root: &Path) -> PathBuf {
    let path = root.join("tokens");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    writeln!(file, "{} alice\n{} bob", digest(ALICE), digest(BOB)).unwrap();
    path
}

fn digest(token: &str) -> String {
    HEXLOWER.encode(&Sha512::digest(token.as_bytes()))
}

fn client() -> Agent {
    Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(TEST_TIMEOUT))
        .build()
        .into()
}

fn mcp_message(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":1, "method":method, "params":params})
}

pub(super) fn initialize() -> Value {
    mcp_message(
        "initialize",
        json!({
            "protocolVersion": MCP_PROTOCOL, "capabilities": {},
            "clientInfo": {"name":"relay-http-test", "version":"0.1.0"}
        }),
    )
}

fn post(url: &str) -> Builder {
    Request::post(url)
        .header("accept", ACCEPT)
        .header("content-type", "application/json")
        .header("mcp-protocol-version", MCP_PROTOCOL)
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

fn send(client: &Agent, url: &str, token: &str, body: Value) -> Response<Body> {
    client
        .run(
            post(url)
                .header("authorization", bearer(token))
                .body(body.to_string())
                .unwrap(),
        )
        .unwrap()
}

fn result(mut response: Response<Body>) -> Value {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/json");
    assert!(!response.headers().contains_key("mcp-session-id"));
    let response: Value =
        serde_json::from_str(&response.body_mut().read_to_string().unwrap()).unwrap();
    assert_eq!(response["jsonrpc"], "2.0");
    assert_eq!(response["id"], 1);
    assert!(response.get("error").is_none(), "{response}");
    response["result"].clone()
}

fn call(client: &Agent, url: &str, token: &str, name: &str, args: Value) -> Value {
    result(send(
        client,
        url,
        token,
        mcp_message("tools/call", json!({"name":name, "arguments":args})),
    ))
}

fn tool_output(result: Value) -> Value {
    assert_eq!(result["isError"], false, "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn send_args() -> Value {
    json!({"thread":"work", "to":["bob"], "id":ID, "body":"sensitive-text"})
}

pub(super) fn assert_pod_scope(root: &Path) {
    let credentials = tempdir().unwrap();
    let server = Server::start(root, &mapping(credentials.path()), &[]);
    let client = client();
    super::pods::probe_mcp_pod_scope(|name, args| call(&client, &server.url, ALICE, name, args));
}

// Ticket 11 AC 1, functional
#[test]
fn pod_http_token_enforces_actor_and_scope() {
    use super::pods::{exercise_mcp_pod_access, pod_mcp_denied, pod_mcp_output, seed_pod_scope};

    let root = tempdir().unwrap();
    let credentials = tempdir().unwrap();
    let token_file = mapping(credentials.path());
    writeln!(
        OpenOptions::new().append(true).open(&token_file).unwrap(),
        "{} carol",
        digest(UNKNOWN)
    )
    .unwrap();
    seed_pod_scope(root.path());
    let server = Server::start(root.path(), &token_file, &[]);
    let client = client();
    let call_as = |actor: &str, tool: &str, args: Value| {
        let token = match actor {
            "alice" => ALICE,
            "bob" => BOB,
            "carol" => UNKNOWN,
            _ => panic!("unexpected test identity"),
        };
        call(&client, &server.url, token, tool, args)
    };
    exercise_mcp_pod_access(call_as);
    let pod = "work/work";
    pod_mcp_denied(
        call_as("carol", "pod_grant", json!({"pod":pod,"agent":"carol"})),
        "access denied",
    );
    pod_mcp_output(call_as(
        "alice",
        "pod_grant",
        json!({"pod":pod,"agent":"carol"}),
    ));
    let steer = pod_mcp_output(call_as(
        "alice",
        "steer",
        json!({"pod":pod,"stream":"build","body":"New work"}),
    ));
    assert_eq!(steer["from"], "alice");
    assert_eq!(steer["to"], json!(["carol"]));
    assert_eq!(
        pod_mcp_output(call_as("carol", "inbox", json!({"pod":pod}))),
        json!([{"message":steer}])
    );
}

#[test]
fn http_defaults_to_loopback() {
    let root = tempdir().unwrap();
    let server = Server::start(root.path(), &mapping(root.path()), &[]);
    assert_eq!(server.addr.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
    assert!(server.url.starts_with("http://"));
    assert_eq!(
        result(send(&client(), &server.url, ALICE, initialize()))["serverInfo"]["name"],
        "relay"
    );
}

#[test]
fn http_requires_explicit_non_loopback_bind() {
    let root = tempdir().unwrap();
    let tokens = mapping(root.path());
    for ip in ["0.0.0.0", "::"] {
        fails(&mut at(root.path()), &["mcp", "--bind", ip], 2, "--http");
        fails(
            at(root.path())
                .args(["mcp", "--http", "--token-file"])
                .arg(&tokens),
            &["--bind", ip],
            2,
            "non-loopback HTTP binds require --tls-cert and --tls-key",
        );
    }
}

#[test]
fn http_rejects_missing_or_invalid_token() {
    let root = tempdir().unwrap();
    let tokens = mapping(root.path());
    // Register a weak token digest to prove the token format policy is enforced at login.
    let weak = "0".repeat(64);
    let short = "0123456789abcdef";
    writeln!(
        OpenOptions::new().append(true).open(&tokens).unwrap(),
        "{} eve\n{} eve",
        digest(&weak),
        digest(short)
    )
    .unwrap();
    let server = Server::start(root.path(), &tokens, &[]);
    let client = client();
    let request = || post(&server.url);
    let mut missing = client
        .run(request().body(initialize().to_string()).unwrap())
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(missing.headers()["www-authenticate"], "Bearer");
    let error = missing.body_mut().read_to_string().unwrap();
    let invalid = [
        request().header("authorization", bearer(UNKNOWN)),
        request().header("authorization", bearer(short)),
        request().header("authorization", bearer(&weak)),
        request().header("authorization", "Basic YWxpY2U6cGFzcw=="),
        request()
            .header("authorization", bearer(ALICE))
            .header("authorization", bearer(BOB)),
        Request::get(&server.url),
        Request::delete(&server.url).header("authorization", bearer(UNKNOWN)),
    ];
    for request in invalid {
        let mut response = client.run(request.body(String::new()).unwrap()).unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
        assert_eq!(response.body_mut().read_to_string().unwrap(), error);
    }
}

#[test]
fn http_token_pins_write_identity_and_rejects_impersonation() {
    let root = tempdir().unwrap();
    let server = Server::start(root.path(), &mapping(root.path()), &[]);
    let client = client();
    let mut forged = send_args();
    forged["from"] = json!("bob");
    let forbidden = |token, tool, args| {
        let reply = call(&client, &server.url, token, tool, args);
        assert_eq!(reply["isError"], true, "{reply}");
        assert!(
            reply
                .to_string()
                .contains("conflicts with the pinned identity")
        );
        assert!(!reply.to_string().contains("sensitive-text"));
    };
    forbidden(ALICE, "send", forged);
    assert_eq!(
        output(&mut at(root.path()), &["thread", "--thread", "work"]),
        json!([])
    );
    let sent = tool_output(call(&client, &server.url, ALICE, "send", send_args()));
    assert_eq!(sent["from"], "alice");
    forbidden(
        BOB,
        "reply",
        json!({"parent":ID, "from":"alice", "body":"sensitive-text"}),
    );
    forbidden(
        BOB,
        "handoff",
        json!({"thread":"work", "stream":"build", "to":["alice"], "from":"alice", "body":"sensitive-text"}),
    );
    assert_eq!(
        output(&mut at(root.path()), &["thread", "--thread", "work"]),
        json!([sent])
    );
    for action in ["claim", "renew", "complete", "write"] {
        let mut args = json!({"action":action, "recipient":"bob", "id":ID, "claimer":"alice"});
        if action != "claim" {
            args["epoch"] = json!(1);
        }
        if action == "write" {
            args["body"] = json!("sensitive-text");
        }
        forbidden(BOB, "claim", args);
    }
    assert_eq!(
        output(&mut at(root.path()), &["inbox", "--recipient", "bob"]),
        json!([{"message":sent}])
    );
    assert_eq!(
        tool_output(call(
            &client,
            &server.url,
            BOB,
            "claim",
            json!({"action":"claim", "recipient":"bob", "id":ID})
        ))["holder"],
        "bob"
    );
    assert_eq!(
        tool_output(call(
            &client,
            &server.url,
            ALICE,
            "inbox",
            json!({"recipient":"bob"})
        ))[0]["message"],
        sent
    );
    assert!(server.stderr.try_recv().is_err());
}

#[test]
fn http_initializes_lists_tools_sends_and_claims() {
    let root = tempdir().unwrap();
    let server = Server::start(root.path(), &mapping(root.path()), &[]);
    let client = client();
    let info = result(send(&client, &server.url, ALICE, initialize()));
    assert_eq!(info["protocolVersion"], MCP_PROTOCOL);
    assert_eq!(info["serverInfo"]["name"], "relay");
    assert!(info["capabilities"]["tools"].is_object());
    let mut ready = send(
        &client,
        &server.url,
        ALICE,
        json!({"jsonrpc":"2.0", "method":"notifications/initialized"}),
    );
    assert_eq!(ready.status(), StatusCode::ACCEPTED);
    assert!(ready.body_mut().read_to_string().unwrap().is_empty());
    let listed = result(send(
        &client,
        &server.url,
        ALICE,
        mcp_message("tools/list", json!({})),
    ));
    let mut names: Vec<_> = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "claim",
            "handoff",
            "inbox",
            "pod_grant",
            "pod_inboxes",
            "pod_invite_issue",
            "pod_invite_revoke",
            "pod_join_approve",
            "pod_join_approve_project",
            "pod_join_deny",
            "pod_join_list",
            "pod_join_request",
            "pod_join_withdraw",
            "pod_list",
            "pod_revoke",
            "pod_revoke_owner",
            "pod_show",
            "reply",
            "send",
            "steer",
            "thread"
        ]
    );

    let sent = tool_output(call(&client, &server.url, ALICE, "send", send_args()));
    assert_eq!(sent["id"], ID);
    assert_eq!(sent["from"], "alice");
    let lease = tool_output(call(
        &client,
        &server.url,
        ALICE,
        "claim",
        json!({"action":"claim", "recipient":"bob", "id":ID}),
    ));
    assert_eq!(lease["holder"], "alice");
    assert_eq!(lease["epoch"], 1);
    assert_eq!(
        output(&mut at(root.path()), &["thread", "--thread", "work"]),
        json!([sent])
    );
    assert_eq!(
        output(&mut at(root.path()), &["inbox", "--recipient", "bob"]),
        json!([{"message":sent, "lease":lease}])
    );
}

// Ticket 14 AC 2, functional
#[test]
fn http_pod_list_uses_bearer_actor() {
    let root = tempdir().unwrap();
    let root = root.path();
    output(
        &mut at(root),
        &["--agent", "alice", "pod", "create", "work"],
    );
    let server = Server::start(root, &mapping(root), &[]);
    let client = client();
    let list_as = |token| tool_output(call(&client, &server.url, token, "pod_list", json!({})));
    assert_eq!(list_as(BOB), json!({"actor":"bob", "pods":[]}));
    assert_eq!(
        list_as(ALICE),
        json!({"actor":"alice", "pods":[{"id":"work", "role":"owner"}]})
    );
    for args in [json!({"agent":"alice"}), json!({"pod":null})] {
        super::pods::pod_mcp_denied(
            call(&client, &server.url, BOB, "pod_list", args),
            "invalid arguments",
        );
    }

    let body = mcp_message("tools/call", json!({"name":"pod_list", "arguments":{}}));
    let missing = client
        .run(post(&server.url).body(body.to_string()).unwrap())
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        send(&client, &server.url, UNKNOWN, body).status(),
        StatusCode::UNAUTHORIZED
    );
}

// Tickets 30 and 39, functional. Also covers ticket 27 AC 2 through scoped discovery.
#[test]
fn mcp_project_inbox_snapshots_reauthorize_and_redact() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for pod in ["work", "work/child"] {
        output(at(root).args(["--agent", "alice"]), &["pod", "create", pod]);
        output(
            at(root).args(["--agent", "alice", "--pod", pod]),
            &["pod", "grant", "bob"],
        );
    }
    let send_entry = |pod| {
        output(
            at(root).args(["--agent", "alice", "--pod", pod]),
            &["send", "--to", "bob", "--body", "sensitive-text"],
        )
    };
    let parent = json!({"pod":"work","entries":[{"message":send_entry("work")}]});
    let mut oldest = None;
    for seq in 0..=100 {
        let message = send_entry("work/child");
        let path = root.join(format!(
            "pods/work/subpods/child/agents/bob/inbox/{}.json",
            message["id"].as_str().unwrap()
        ));
        let mut entry: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        entry["message"]["timestamp"] = json!(match seq {
            99 => "2024-01-01T00:00:00Z",
            0 => "2026-01-01T00:00:00Z",
            _ => "2025-01-01T00:00:00Z",
        });
        fs::write(&path, serde_json::to_vec(&entry).unwrap()).unwrap();
        if seq == 99 {
            oldest = Some(path);
        }
    }
    let server = Server::start(root, &mapping(root), &[]);
    let client = client();
    let args = json!({"scope":"work/*"});
    for listing_args in [json!({}), args.clone()] {
        let listing = tool_output(call(&client, &server.url, BOB, "pod_list", listing_args));
        assert_eq!(
            listing["pods"][1],
            json!({"id":"work/child","role":"worker","head":100})
        );
    }
    let snapshot = |token| call(&client, &server.url, token, "pod_inboxes", args.clone());
    let alice = tool_output(snapshot(ALICE));
    assert_eq!(
        alice,
        json!([{"pod":"work","entries":[]},{"pod":"work/child","entries":[]}])
    );
    let bob = tool_output(snapshot(BOB));
    assert_eq!(bob[0], parent);
    assert_eq!(bob[1]["pod"], "work/child");
    let entries = bob[1]["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .map(|entry| entry["message"]["seq"].as_u64().unwrap())
            .eq((1..99).chain([100, 0]))
    );

    fs::write(oldest.unwrap(), br#"{"message":"sensitive-text"}"#).unwrap();
    let rejected = snapshot(BOB);
    assert_eq!(rejected["isError"], true);
    assert_eq!(
        rejected["content"],
        json!([{"type":"text","text":"invalid or inconsistent record in Relay storage"}])
    );
    for secret in [ALICE, BOB, "sensitive-text", "Authorization"] {
        assert!(!rejected.to_string().contains(secret));
    }
    output(
        at(root).args(["--agent", "alice", "--pod", "work/child"]),
        &["pod", "revoke", "bob"],
    );
    assert_eq!(tool_output(snapshot(BOB)), json!([parent]));
    assert!(server.stderr.try_recv().is_err());
}

// Ticket 14 AC 3, functional
#[test]
fn http_pod_list_redacts_storage_errors() {
    let root = tempdir().unwrap();
    let root = root.path();
    output(
        &mut at(root),
        &["--agent", "alice", "pod", "create", "work"],
    );
    let record = root.join("pods/work/pod.json");
    let server = Server::start(root, &mapping(root), &[]);
    let client = client();

    fs::write(&record, br#"{"sensitive-text":true}"#).unwrap();
    let invalid = call(&client, &server.url, BOB, "pod_list", json!({}));
    assert_eq!(invalid["isError"], true);
    assert_eq!(
        invalid["content"],
        json!([{"type":"text", "text":"invalid or inconsistent record in Relay storage"}])
    );

    fs::remove_file(&record).unwrap();
    fs::create_dir(&record).unwrap();
    let unsafe_path = call(&client, &server.url, BOB, "pod_list", json!({}));
    assert_eq!(unsafe_path["isError"], true);
    assert_eq!(
        unsafe_path["content"],
        json!([{"type":"text", "text":"could not access Relay storage"}])
    );
    assert!(server.stderr.try_recv().is_err());
}

#[test]
fn http_refuses_unsafe_token_files() {
    let root = tempdir().unwrap();
    let tokens = mapping(root.path());
    for mode in [0o640, 0o604] {
        fs::set_permissions(&tokens, fs::Permissions::from_mode(mode)).unwrap();
        fails(
            at(root.path())
                .args(["mcp", "--http", "--token-file"])
                .arg(&tokens),
            &[],
            2,
            "must be a private regular file",
        );
    }
    fs::set_permissions(&tokens, fs::Permissions::from_mode(0o600)).unwrap();
    #[cfg(target_os = "macos")]
    {
        assert!(
            Command::new("chmod")
                .args(["+a", "everyone allow read"])
                .arg(&tokens)
                .status()
                .unwrap()
                .success()
        );
        fails(
            at(root.path())
                .args(["mcp", "--http", "--token-file"])
                .arg(&tokens),
            &[],
            2,
            "must have no extended access control list",
        );
        assert!(
            Command::new("chmod")
                .arg("-N")
                .arg(&tokens)
                .status()
                .unwrap()
                .success()
        );
    }
    fs::write(
        &tokens,
        format!("{hash} alice\n{hash} bob\n", hash = digest(ALICE)),
    )
    .unwrap();
    fails(
        at(root.path())
            .args(["mcp", "--http", "--token-file"])
            .arg(&tokens),
        &[],
        2,
        "duplicate SHA-512 token digest",
    );
    fs::write(&tokens, format!("{ALICE} alice\n")).unwrap();
    let failure = fails(
        at(root.path())
            .args(["mcp", "--http", "--token-file"])
            .arg(&tokens),
        &[],
        2,
        "invalid SHA-512 hex digest",
    );
    assert!(!String::from_utf8_lossy(&failure.get_output().stderr).contains(ALICE));
}

#[test]
fn http_rejects_disallowed_origin_and_host() {
    let root = tempdir().unwrap();
    let server = Server::start(
        root.path(),
        &mapping(root.path()),
        &["--allow-host", "relay.example:443"],
    );
    let client = client();
    for (header, value, expected) in [
        ("origin", "https://relay.example", StatusCode::FORBIDDEN),
        ("host", "foreign.example", StatusCode::FORBIDDEN),
        ("host", "relay.example", StatusCode::FORBIDDEN),
        ("host", "relay.example:443", StatusCode::OK),
    ] {
        let request = post(&server.url)
            .header("authorization", bearer(ALICE))
            .header(header, value)
            .body(initialize().to_string())
            .unwrap();
        assert_eq!(client.run(request).unwrap().status(), expected);
    }
}

#[test]
fn http_limits_request_size_and_time() {
    let root = tempdir().unwrap();
    let server = Server::start(root.path(), &mapping(root.path()), &[]);
    let client = client();
    let oversized = "x".repeat(1024 * 1024 + 1);
    let request = || post(&server.url).header("authorization", bearer(ALICE));
    let fixed = client.run(request().body(&oversized).unwrap()).unwrap();
    assert_eq!(fixed.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let mut reader = Cursor::new(oversized);
    let chunked = client
        .run(request().body(SendBody::from_reader(&mut reader)).unwrap())
        .unwrap();
    assert_eq!(chunked.status(), StatusCode::PAYLOAD_TOO_LARGE);

    let mut stream = TcpStream::connect(server.addr).unwrap();
    stream.set_read_timeout(Some(TEST_TIMEOUT)).unwrap();
    write!(stream, "POST /mcp HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {ALICE}\r\nAccept: {ACCEPT}\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{{", server.addr).unwrap();
    let mut status = String::new();
    BufReader::new(stream).read_line(&mut status).unwrap();
    assert!(status.starts_with("HTTP/1.1 408 "), "{status}");
}

fn native_tls(root: &Path) -> (Server, RootCertStore) {
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let server = start_with_certificate(root, &generated, "0.0.0.0");
    assert!(server.addr.ip().is_unspecified());
    let mut roots = RootCertStore::empty();
    roots.add(generated.cert.der().clone()).unwrap();
    (server, roots)
}

pub(super) fn start_with_certificate(
    root: &Path,
    generated: &rcgen::CertifiedKey<rcgen::KeyPair>,
    bind: &str,
) -> Server {
    let tokens = mapping(root);
    let cert = root.join("cert.pem");
    let key = root.join("key.pem");
    fs::write(&cert, generated.cert.pem()).unwrap();
    fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
    let server = Server::start(
        root,
        &tokens,
        &[
            "--bind",
            bind,
            "--tls-cert",
            cert.to_str().unwrap(),
            "--tls-key",
            key.to_str().unwrap(),
        ],
    );
    assert!(server.url.starts_with("https://"));
    server
}

fn connect_tls(
    server: &Server,
    roots: RootCertStore,
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> StreamOwned<ClientConnection, TcpStream> {
    let config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(versions)
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    let conn = ClientConnection::new(Arc::new(config), "localhost".try_into().unwrap()).unwrap();
    let socket = TcpStream::connect((Ipv4Addr::LOCALHOST, server.addr.port())).unwrap();
    socket.set_read_timeout(Some(TEST_TIMEOUT)).unwrap();
    StreamOwned::new(conn, socket)
}

fn assert_hybrid(tls: &mut StreamOwned<ClientConnection, TcpStream>) {
    tls.conn.complete_io(&mut tls.sock).unwrap();
    assert_eq!(tls.conn.protocol_version(), Some(ProtocolVersion::TLSv1_3));
    assert_eq!(
        tls.conn.negotiated_key_exchange_group().unwrap().name(),
        NamedGroup::X25519MLKEM768
    );
}

#[test]
fn http_tls_negotiates_x25519mlkem768_and_requires_tls13() {
    let root = tempdir().unwrap();
    let (server, roots) = native_tls(root.path());
    let mut tls = connect_tls(&server, roots.clone(), &[&rustls::version::TLS13]);
    assert_hybrid(&mut tls);
    let body = initialize().to_string();
    write!(tls, "POST /mcp HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {ALICE}\r\nAccept: {ACCEPT}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut status = String::new();
    BufReader::new(tls).read_line(&mut status).unwrap();
    assert!(status.starts_with("HTTP/1.1 200 "), "{status}");

    let mut tls12 = connect_tls(&server, roots, &[&rustls::version::TLS12]);
    let error = tls12.conn.complete_io(&mut tls12.sock).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData, "{error}");
}

// Ticket 26 AC 3, functional
#[test]
fn pod_join_https_rejects_spoofing_and_redacts_errors() {
    let root = tempdir().unwrap();
    let root = root.path();
    for pod in ["work", "work/child", "work/sibling"] {
        output(&mut at(root), &["--agent", "alice", "pod", "create", pod]);
    }
    let (server, roots) = native_tls(root);
    let request = |token, tool, arguments: Value, status| {
        let mut tls = connect_tls(&server, roots.clone(), &[&rustls::version::TLS13]);
        assert_hybrid(&mut tls);
        let body =
            mcp_message("tools/call", json!({"name":tool, "arguments":arguments})).to_string();
        write!(tls, "POST /mcp HTTP/1.1\r\nHost: localhost\r\nAccept: {ACCEPT}\r\nContent-Type: application/json\r\nMCP-Protocol-Version: {MCP_PROTOCOL}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len()).unwrap();
        if let Some(token) = token {
            write!(tls, "Authorization: Bearer {token}\r\n").unwrap();
        }
        write!(tls, "\r\n{body}").unwrap();
        let mut reader = BufReader::new(tls);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.starts_with(&format!("HTTP/1.1 {status} ")), "{line}");
        let mut headers = String::new();
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            headers.push_str(&line);
        }
        let length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap_or(0);
        let mut response = vec![0; length];
        reader.read_exact(&mut response).unwrap();
        let response = String::from_utf8(response).unwrap();
        for secret in [ALICE, BOB, UNKNOWN, "authorization:", "Bearer "] {
            assert!(!headers.contains(secret) && !response.contains(secret));
        }
        if status == 200 {
            serde_json::from_str::<Value>(&response).unwrap()["result"].clone()
        } else {
            assert!(!response.contains("sensitive-text"));
            Value::Null
        }
    };
    let call = |token, tool, args| request(Some(token), tool, args, 200);
    let child = json!({"pod": "work/child", "id": ID});
    for token in [None, Some(UNKNOWN)] {
        request(token, "pod_join_request", child.clone(), 401);
    }
    let pending = tool_output(call(BOB, "pod_join_request", child.clone()));
    assert_eq!(pending["requester"], "bob");
    assert_eq!(pending["state"]["status"], "pending");
    for (token, tool, args, message) in [
        (
            BOB,
            "pod_join_request",
            json!({"pod": "work/child", "id": ID, "requester": "sensitive-text"}),
            "invalid arguments",
        ),
        (
            BOB,
            "pod_join_approve",
            json!({"pod": "work/child", "id": ID, "actor": "alice"}),
            "invalid arguments",
        ),
        (BOB, "pod_join_approve", child.clone(), "pod access denied"),
        (
            BOB,
            "pod_join_list",
            json!({"pod": "work/child"}),
            "pod access denied",
        ),
        (
            ALICE,
            "pod_join_approve",
            json!({"pod": "work/sibling", "id": ID}),
            "pod join request does not exist",
        ),
        (
            ALICE,
            "pod_join_deny",
            json!({"pod": "work/child", "id": ID, "reason": "sensitive-text\n"}),
            "invalid arguments",
        ),
        (
            ALICE,
            "pod_join_deny",
            json!({"pod": "work/child", "id": ID, "body": "sensitive-text"}),
            "invalid arguments",
        ),
    ] {
        let result = call(token, tool, args);
        super::pods::pod_mcp_denied(result.clone(), message);
        assert!(!result.to_string().contains("sensitive-text"));
    }
    let denied = tool_output(call(
        ALICE,
        "pod_join_deny",
        json!({"pod": "work/child", "id": ID, "reason": "sensitive-text"}),
    ));
    assert_eq!(denied["state"]["reason"], "sensitive-text");
    assert_eq!(
        tool_output(call(BOB, "pod_join_list", json!({})))["requests"],
        json!([denied])
    );
    let conflict = call(ALICE, "pod_join_approve", child);
    assert_eq!(conflict["isError"], true);
    assert!(!conflict.to_string().contains("sensitive-text"));

    fs::write(
        root.join("pods/work/subpods/child/pod.json"),
        "sensitive-text",
    )
    .unwrap();
    let corrupt = call(ALICE, "pod_join_list", json!({"pod": "work/child"}));
    super::pods::pod_mcp_denied(corrupt.clone(), "invalid or inconsistent record");
    assert!(!corrupt.to_string().contains("sensitive-text"));
    assert!(matches!(
        server.stderr.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
}

// Ticket 31 AC 1, functional
#[test]
fn project_owner_queue_cli_and_mcp_use_authenticated_owner() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    for pod in ["work", "work/child", "other"] {
        output(&mut at(root), &["--agent", "alice", "pod", "create", pod]);
    }
    output(
        &mut at(root),
        &[
            "--agent",
            "bob",
            "--pod",
            "work/child",
            "pod",
            "join",
            "request",
            "--id",
            ID,
        ],
    );
    output(
        &mut at(root),
        &[
            "--agent",
            "alice",
            "--pod",
            "work/child",
            "pod",
            "join",
            "approve",
            ID,
            "--role",
            "subpod_owner",
        ],
    );
    for pod in ["work", "work/child", "other"] {
        output(
            &mut at(root),
            &[
                "--agent",
                "guest",
                "--pod",
                pod,
                "pod",
                "join",
                "request",
                "--id",
                super::SECOND_ID,
            ],
        );
    }

    let creds = tempdir().unwrap();
    let server = Server::start(root, &mapping(creds.path()), &[]);
    let client = client();
    let queue = |token, args| call(&client, &server.url, token, "pod_join_list", args);
    let args = json!({"view": "owner_pending", "scope": "work/*"});
    let list = &[
        "pod",
        "join",
        "list",
        "--owner-pending",
        "--scope",
        "work/*",
    ];
    fails(&mut at(root), list, 2, "pin an identity");
    for (actor, token, count) in [("alice", ALICE, 2), ("bob", BOB, 1)] {
        let cli = output(at(root).args(["--agent", actor]), list);
        assert_eq!(tool_output(queue(token, args.clone())), cli);
        assert_eq!(cli["project_counts"], json!({"work": count}));
        let requests = cli["requests"].as_array().unwrap();
        assert_eq!(requests.len(), count);
        assert_eq!(requests.last().unwrap()["pod"], "work/child");
        assert_eq!(requests.last().unwrap()["requester"], "guest");
    }
    for invalid in [
        json!({"view":"owner_pending","scope":"work/*","actor":"alice"}),
        json!({"view":"owner_pending","pod":"work"}),
        json!({"scope":"work/*"}),
        json!({"view":"owner_pending","scope":"work/child/*"}),
        json!({"view":null}),
    ] {
        assert_eq!(queue(BOB, invalid)["isError"], true);
    }
    assert_eq!(
        tool_output(queue(
            BOB,
            json!({"view": "owner_pending", "scope": "other/*"})
        )),
        json!({"requests": [], "project_counts": {}, "next": null})
    );
}

fn invite_pods(root: &Path) {
    for pod in ["work", "work/child", "other"] {
        output(&mut at(root), &["--agent", "alice", "pod", "create", pod]);
    }
}

fn issue_invite(root: &Path, pod: &str, agent: &str) -> Value {
    output(
        &mut at(root),
        &[
            "--agent", "alice", "--pod", pod, "pod", "invite", "issue", agent,
        ],
    )
}

fn tls_post(
    server: &Server,
    roots: &RootCertStore,
    path: &str,
    headers: &str,
    body: &Value,
) -> BufReader<StreamOwned<ClientConnection, TcpStream>> {
    let mut tls = connect_tls(server, roots.clone(), &[&rustls::version::TLS13]);
    let body = body.to_string();
    write!(tls, "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}", body.len()).unwrap();
    BufReader::new(tls)
}

fn tls_response(mut socket: impl BufRead) -> (u16, String) {
    let mut line = String::new();
    socket.read_line(&mut line).unwrap();
    let status = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    let mut length = 0;
    loop {
        line.clear();
        assert_ne!(socket.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut bytes = vec![0; length];
    socket.read_exact(&mut bytes).unwrap();
    (status, String::from_utf8(bytes).unwrap())
}

fn redemption(pod: &str, id: &str, secret: &Value) -> Value {
    json!({"pod": pod, "id": id, "secret": secret})
}

#[test]
fn invite_redemption_rejects_actor_overrides_and_secret_leaks() {
    let root = tempdir().unwrap();
    let root = root.path();
    invite_pods(root);
    let issued = issue_invite(root, "work/child", "bob");
    let secret = issued["secret"].as_str().unwrap();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let pin = digest_bytes(&cert.signing_key.subject_public_key_info());
    let server = start_with_certificate(root, &cert, "127.0.0.1");
    let url = format!("https://localhost:{}/mcp", server.addr.port());
    let mut roots = RootCertStore::empty();
    roots.add(cert.cert.der().clone()).unwrap();
    let attempt = redemption("work/child", ID, &issued["secret"]);
    for field in ["actor", "agent", "requester", "token", "method"] {
        let mut overridden = attempt.clone();
        overridden[field] = json!("alice");
        let (status, body) =
            tls_response(tls_post(&server, &roots, "/mcp/invite", "", &overridden));
        assert_eq!(status, 403);
        assert!(!body.contains(secret));
    }
    let too_large =
        json!({"pod":"work/child","id":ID,"secret":format!("{secret}{}", "x".repeat(1024))});
    assert_eq!(
        tls_response(tls_post(&server, &roots, "/mcp/invite", "", &too_large)).0,
        403
    );
    let via_url = format!("/mcp/invite?secret={secret}");
    assert_eq!(
        tls_response(tls_post(&server, &roots, &via_url, "", &attempt)).0,
        403
    );
    let plain = Server::start(root, &root.join("tokens"), &[]);
    let response = client()
        .run(
            Request::post(format!("{}/invite", plain.url))
                .body(attempt.to_string())
                .unwrap(),
        )
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let args = [
        "join",
        "--invite",
        "--endpoint",
        &url,
        "--id",
        ID,
        "--spki-sha512",
        &pin,
        "work/child",
    ];
    let mut wrong_host = args;
    let wrong_url = format!("https://127.0.0.1:{}/mcp", server.addr.port());
    wrong_host[3] = &wrong_url;
    let override_actor = [&["--agent", "alice"][..], &args[..]].concat();
    for attempt in [&wrong_host[..], &override_actor[..]] {
        let result = super::relay()
            .args(attempt)
            .write_stdin(secret.to_owned())
            .assert()
            .failure()
            .stdout("");
        assert!(!String::from_utf8_lossy(&result.get_output().stderr).contains(secret));
    }
    let result = super::relay()
        .args(args)
        .arg(secret)
        .assert()
        .failure()
        .stdout("");
    assert!(!String::from_utf8_lossy(&result.get_output().stderr).contains(secret));
    super::relay()
        .args(args)
        .write_stdin(format!("relay-invite-{}\n", "0".repeat(64)))
        .assert()
        .failure()
        .stdout("")
        .stderr(concat!(
            "error: pod invite is invalid or unavailable. A temporary limit may apply. ",
            "Retry after a minute before asking for a new invite.\n",
        ));
    let result = super::relay()
        .args(args)
        .arg("--json")
        .write_stdin(format!("{secret}\n"))
        .assert()
        .success()
        .stderr("");
    let stdout = &result.get_output().stdout;
    assert!(!String::from_utf8_lossy(stdout).contains(secret));
    let join: Value = serde_json::from_slice(stdout).unwrap();
    assert_eq!(join["requester"], "bob");
    assert_eq!(join["pod"], "work/child");
    assert_eq!(join["state"]["status"], "pending");
    assert!(matches!(
        server.stderr.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
}

fn digest_bytes(bytes: &[u8]) -> String {
    HEXLOWER.encode(&Sha512::digest(bytes))
}

#[test]
fn invite_redemption_rate_limits_by_source_and_pod() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    invite_pods(root);
    let work_invite = issue_invite(root, "work", "bob");
    let other_invite = issue_invite(root, "other", "bob");
    let unknown = json!(format!("relay-invite-{}", "0".repeat(64)));
    let (server, roots) = native_tls(root);
    let status = |server: &Server, forwarded: &str, body: &Value| {
        tls_response(tls_post(server, &roots, "/mcp/invite", forwarded, body)).0
    };
    let invalid = redemption("work", ID, &unknown);
    let valid = redemption("work", ID, &work_invite["secret"]);
    for tick in 1..=10 {
        let forwarded = format!("X-Forwarded-For: 192.0.2.{tick}\r\n");
        assert_eq!(status(&server, &forwarded, &invalid), 403);
    }
    assert_eq!(
        status(&server, "X-Forwarded-For: 192.0.2.11\r\n", &valid),
        403
    );
    drop(server);

    let server = Server::start(
        root,
        &root.join("tokens"),
        &[
            "--tls-cert",
            root.join("cert.pem").to_str().unwrap(),
            "--tls-key",
            root.join("key.pem").to_str().unwrap(),
            "--invite-trusted-proxy",
            "127.0.0.1",
        ],
    );
    // The earlier direct attempts still occupy ten slots after restart.
    for last in 1..=5 {
        let forwarded = format!("X-Forwarded-For: 192.0.2.{last}\r\n");
        for _ in 0..10 {
            assert_eq!(status(&server, &forwarded, &invalid), 403);
        }
        assert_eq!(status(&server, &forwarded, &valid), 403);
    }
    let forwarded = "X-Forwarded-For: 192.0.2.6\r\n";
    assert_eq!(status(&server, forwarded, &valid), 403);
    assert_eq!(
        status(
            &server,
            forwarded,
            &redemption("other", ID, &other_invite["secret"])
        ),
        200
    );
}

#[test]
fn invite_redemption_rate_limit_does_not_disclose_pod_existence() {
    let dir = tempdir().unwrap();
    invite_pods(dir.path());
    let (server, roots) = native_tls(dir.path());
    let unknown = json!(format!("relay-invite-{}", "0".repeat(64)));
    for pair in 0..31 {
        let expected = if pair < 30 { 403 } else { 429 };
        for pod in ["work/child", "work/missing"] {
            let (status, _) = tls_response(tls_post(
                &server,
                &roots,
                "/mcp/invite",
                "",
                &redemption(pod, ID, &unknown),
            ));
            assert_eq!(status, expected);
        }
    }
}

#[test]
fn invite_redemption_errors_are_uniform() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    invite_pods(root);
    let live = issue_invite(root, "work/child", "bob");
    let revoked = issue_invite(root, "work/child", "carol");
    let expired = issue_invite(root, "work/child", "dave");
    output(
        &mut at(root),
        &[
            "--agent",
            "alice",
            "--pod",
            "work/child",
            "pod",
            "invite",
            "revoke",
            revoked["id"].as_str().unwrap(),
        ],
    );
    let path = root.join("pods/work/subpods/child/pod.json");
    let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    record["invites"][digest(expired["secret"].as_str().unwrap())]["expires_at"] =
        json!("2000-01-01T00:00:00Z");
    fs::write(path, record.to_string()).unwrap();
    let (server, roots) = native_tls(root);
    let redeem = |body| tls_response(tls_post(&server, &roots, "/mcp/invite", "", &body));
    let forged =
        json!({"pod":"work/child","id": ID,"secret":live["secret"],"agent":"someone-else"});
    let unknown = json!(format!("relay-invite-{}", "0".repeat(64)));
    for attempt in [
        redemption("work/child", ID, &unknown),
        redemption("work/child", ID, &expired["secret"]),
        redemption("work/child", ID, &revoked["secret"]),
        redemption("other", ID, &live["secret"]),
        redemption("missing", ID, &live["secret"]),
        forged,
    ] {
        assert_eq!(
            redeem(attempt),
            (403, "pod invite is invalid or unavailable".into())
        );
    }
    assert_eq!(redeem(redemption("work/child", ID, &live["secret"])).0, 200);
    assert_eq!(
        redeem(redemption("work/child", super::SECOND_ID, &live["secret"])),
        (403, "pod invite is invalid or unavailable".into())
    );
}

#[test]
fn invite_redemption_retries_dropped_response_with_original_id() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    invite_pods(root);
    let invite = issue_invite(root, "work/child", "bob");
    let (server, roots) = native_tls(root);
    let body = redemption("work/child", ID, &invite["secret"]);
    let mut first = tls_post(&server, &roots, "/mcp/invite", "", &body);
    let mut status_line = String::new();
    first.read_line(&mut status_line).unwrap();
    assert!(status_line.starts_with("HTTP/1.1 200 "));
    drop(first);
    let history = output(&mut at(root), &["--agent", "bob", "pod", "join", "list"]);
    let replay = tls_response(tls_post(&server, &roots, "/mcp/invite", "", &body));
    assert_eq!(replay.0, 200);
    assert_eq!(
        json!([serde_json::from_str::<Value>(&replay.1).unwrap()]),
        history["requests"]
    );
    assert_eq!(history["requests"].as_array().unwrap().len(), 1);
}

#[test]
fn invite_cannot_authenticate_or_grant_pod_access() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    invite_pods(root);
    let (server, roots) = native_tls(root);
    let mcp = |token, tool, args| {
        let headers = format!(
            "Authorization: Bearer {token}\r\nAccept: {ACCEPT}\r\nMCP-Protocol-Version: {MCP_PROTOCOL}\r\n"
        );
        tls_response(tls_post(
            &server,
            &roots,
            "/mcp",
            &headers,
            &mcp_message("tools/call", json!({"name":tool,"arguments":args})),
        ))
    };
    let args = json!({"pod":"work/child","agent":"bob"});
    let unauthorized = mcp(BOB, "pod_invite_issue", args.clone());
    assert_eq!(
        serde_json::from_str::<Value>(&unauthorized.1).unwrap()["result"]["isError"],
        true
    );
    let issued = mcp(ALICE, "pod_invite_issue", args);
    let result = serde_json::from_str::<Value>(&issued.1).unwrap();
    let invite = tool_output(result["result"].clone());
    let body = redemption("work/child", ID, &invite["secret"]);
    assert_eq!(
        tls_response(tls_post(&server, &roots, "/mcp/invite", "", &body)).0,
        200
    );
    assert_eq!(
        mcp(invite["secret"].as_str().unwrap(), "pod_list", json!({})).0,
        401
    );
    let pods = mcp(BOB, "pod_list", json!({}));
    assert_eq!(
        tool_output(serde_json::from_str::<Value>(&pods.1).unwrap()["result"].clone())["pods"],
        json!([])
    );
    let pending = output(
        &mut at(root),
        &[
            "--agent",
            "alice",
            "--pod",
            "work/child",
            "pod",
            "join",
            "list",
        ],
    );
    assert_eq!(pending["requests"][0]["state"]["status"], "pending");
    output(
        &mut at(root),
        &[
            "--agent",
            "alice",
            "--pod",
            "work/child",
            "pod",
            "join",
            "approve",
            ID,
        ],
    );
    let pods = mcp(BOB, "pod_list", json!({}));
    assert_eq!(
        tool_output(serde_json::from_str::<Value>(&pods.1).unwrap()["result"].clone())["pods"][0]["id"],
        "work/child"
    );
    assert_eq!(
        mcp(invite["secret"].as_str().unwrap(), "pod_list", json!({})).0,
        401
    );
}
