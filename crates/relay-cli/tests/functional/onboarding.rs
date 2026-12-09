use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
    time::Duration,
};

use data_encoding::HEXLOWER;
use rcgen::{CertifiedKey, KeyPair, PublicKeyData, generate_simple_self_signed};
use rustls::{ServerConfig, ServerConnection, StreamOwned, crypto::aws_lc_rs::default_provider};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use tempfile::{TempDir, tempdir};

use super::{
    ID, SECOND_ID, at, fails,
    http::{ALICE, BOB, Server, UNKNOWN, initialize, start_with_certificate},
    mcp::Client,
    output, relay,
};

// Ticket 36 AC 1, functional
#[test]
fn init_prepares_empty_private_root_for_pinned_owner() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("root");
    fails(&mut at(&root), &["init"], 2, "pin an identity");
    assert!(!root.exists());
    let expected =
        json!({"root": temp.path().canonicalize().unwrap().join("root"), "agent":"owner"});
    assert_eq!(
        output(&mut at(&root), &["--agent", "owner", "init"]),
        expected
    );
    assert_eq!(root.metadata().unwrap().mode() & 0o7777, 0o700);
    assert_eq!(root.read_dir().unwrap().count(), 0);
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        output(
            relay().env("RELAY_AGENT", "owner").env("RELAY_ROOT", &root),
            &["init"]
        ),
        expected
    );
    assert_eq!(root.metadata().unwrap().mode() & 0o7777, 0o700);
    assert_eq!(root.read_dir().unwrap().count(), 0);
    let pod = output(
        &mut at(&root),
        &["--agent", "owner", "pod", "create", "work"],
    );
    assert_eq!(pod["owner"], "owner");
}

// Ticket 36 AC 1, functional
#[test]
fn init_refuses_populated_or_unsafe_root() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("root");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o750)).unwrap();
    fs::write(root.join(".existing"), "original").unwrap();
    let init = ["--agent", "owner", "init"];
    fails(&mut at(&root), &init, 2, "must be empty");
    assert_eq!(fs::read(root.join(".existing")).unwrap(), b"original");
    assert_eq!(root.metadata().unwrap().mode() & 0o7777, 0o750);

    let link = temp.path().join("link");
    symlink(&root, &link).unwrap();
    fails(&mut at(&link.join(".")), &init, 2, "without symlinks");
    assert!(link.symlink_metadata().unwrap().is_symlink());
    assert_eq!(root.metadata().unwrap().mode() & 0o7777, 0o750);

    let foreign = if rustix::process::geteuid().is_root() {
        use rustix::fs::{AtFlags, CWD, chownat};
        let path = temp.path().join("foreign");
        fs::create_dir(&path).unwrap();
        chownat(
            CWD,
            &path,
            Some(rustix::process::Uid::from_raw(65534)),
            None,
            AtFlags::empty(),
        )
        .unwrap();
        path
    } else {
        PathBuf::from("/usr")
    };
    let before = foreign.metadata().unwrap();
    assert_ne!(before.uid(), rustix::process::geteuid().as_raw());
    fails(&mut at(&foreign), &init, 2, "user-owned directory");
    assert_eq!(foreign.metadata().unwrap().mode(), before.mode());

    let parent = temp.path().join("parent");
    fs::create_dir(&parent).unwrap();
    for mode in [0o770, 0o702] {
        fs::set_permissions(&parent, fs::Permissions::from_mode(mode)).unwrap();
        fails(
            &mut at(&parent.join("new")),
            &init,
            2,
            "parent must not be writable",
        );
        assert!(!parent.join("new").exists());
    }
}

struct Workspace {
    server: Server,
    pin: String,
    root: PathBuf,
    bearer_file: PathBuf,
    temp: TempDir,
}

impl Workspace {
    fn start() -> Self {
        Self::with_certificate(
            &generate_simple_self_signed(vec!["localhost".into(), "127.0.0.1".into()]).unwrap(),
        )
    }

    fn with_certificate(cert: &CertifiedKey<KeyPair>) -> Self {
        let temp = tempdir().unwrap();
        let root = temp.path().join("root");
        output(&mut at(&root), &["--agent", "alice", "init"]);
        output(
            &mut at(&root),
            &["--agent", "alice", "pod", "create", "work"],
        );
        let bearer_file = write_bearer(temp.path());
        let server = start_with_certificate(&root, cert, "127.0.0.1");
        Self {
            server,
            pin: pin(cert),
            root,
            bearer_file,
            temp,
        }
    }
}

fn write_bearer(directory: &Path) -> PathBuf {
    let path = directory.join("agent.bearer");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    writeln!(file, "{BOB}").unwrap();
    path
}

fn pin(cert: &CertifiedKey<KeyPair>) -> String {
    HEXLOWER.encode(&Sha512::digest(cert.signing_key.subject_public_key_info()))
}

fn join_args(endpoint: &str) -> [&str; 7] {
    ["join", "work", "--id", ID, "--endpoint", endpoint, "--json"]
}

fn join(workspace: &Workspace) -> Value {
    output(
        relay()
            .env("RELAY_AGENT", "alice")
            .env("RELAY_ROOT", "unused-local-root")
            .write_stdin(format!("{BOB}\n"))
            .args([
                "join",
                "work",
                "--id",
                ID,
                "--endpoint",
                &workspace.server.url,
            ]),
        &["--spki-sha512", &workspace.pin],
    )
}

// Ticket 36 AC 2, functional and native HTTPS smoke
#[test]
fn join_https_replays_request_through_owner_approval() {
    let fixture = Workspace::start();
    let pending = join(&fixture);
    assert_eq!(pending["id"], ID);
    assert_eq!(pending["pod"], "work");
    assert_eq!(pending["requester"], "bob");
    assert_eq!(pending["state"]["status"], "pending");
    assert_eq!(join(&fixture), pending);
    let local = output(
        &mut at(&fixture.root),
        &[
            "--agent",
            "local-guest",
            "--pod",
            "work",
            "pod",
            "join",
            "request",
            "--id",
            SECOND_ID,
        ],
    );
    assert_eq!(local["requester"], "local-guest");
    let audit = output(
        &mut at(&fixture.root),
        &["--agent", "alice", "--pod", "work", "pod", "join", "list"],
    );
    assert_eq!(audit["requests"], json!([pending, local]));
    let approved = output(
        &mut at(&fixture.root),
        &[
            "--agent", "alice", "--pod", "work", "pod", "join", "approve", ID,
        ],
    );
    assert_eq!(approved["state"]["status"], "approved");
    assert_eq!(approved["state"]["actor"], "alice");
    assert_eq!(join(&fixture), approved);
}

fn assert_redacted(result: assert_cmd::assert::Assert) {
    let stderr = String::from_utf8_lossy(&result.get_output().stderr);
    for secret in [ALICE, BOB, UNKNOWN, "sensitive-text", "Bearer "] {
        assert!(!stderr.contains(secret));
    }
}

// Ticket 36 AC 3, functional
#[test]
fn join_https_rejects_untrusted_endpoints_and_redacts_secrets() {
    let fixture = Workspace::start();
    for endpoint in [
        "http://127.0.0.1/mcp",
        "https://sensitive-text@127.0.0.1/mcp",
        "https://@127.0.0.1/mcp",
        "https://127.0.0.1/mcp?sensitive-text",
        "https://127.0.0.1/mcp#sensitive-text",
    ] {
        assert_redacted(fails(&mut relay(), &join_args(endpoint), 2, "HTTPS URL"));
    }
    let args = join_args(&fixture.server.url);
    assert_redacted(fails(
        relay().write_stdin(BOB),
        &args,
        1,
        "could not reach or verify",
    ));
    for flag in ["--actor", "--requester", "--agent", "--bearer"] {
        assert_redacted(fails(
            relay().args([flag, "sensitive-text"]),
            &args,
            2,
            if flag == "--agent" {
                "identity bound to the credential"
            } else {
                "unknown argument"
            },
        ));
    }
    assert_redacted(fails(
        relay().write_stdin(UNKNOWN).args([
            "join",
            "work",
            "--id",
            ID,
            "--endpoint",
            &fixture.server.url,
            "--spki-sha512",
            &fixture.pin,
        ]),
        &[],
        1,
        "authentication failed",
    ));
    assert_redacted(fails(
        relay().write_stdin("sensitive-text").args([
            "join",
            "work",
            "--id",
            ID,
            "--endpoint",
            &fixture.server.url,
            "--spki-sha512",
            &fixture.pin,
        ]),
        &[],
        2,
        "hexadecimal digits",
    ));
    fails(
        &mut relay(),
        &["join", "work", "--endpoint", &fixture.server.url],
        2,
        "--id",
    );
    let peer = HttpsPeer::start([Reply::Http(http_reply(
        307,
        &format!("Location: {}\r\n", fixture.server.url),
        "",
    ))]);
    assert_redacted(fails(
        relay().write_stdin(BOB).args([
            "--json",
            "join",
            "work",
            "--id",
            ID,
            "--endpoint",
            &peer.url,
            "--spki-sha512",
            &peer.pin,
        ]),
        &[],
        1,
        "redirects are refused",
    ));
    assert_eq!(peer.finish(&[json!(1)]), rustls::NamedGroup::X25519MLKEM768);

    let audit = output(
        &mut at(&fixture.root),
        &["--agent", "alice", "--pod", "work", "pod", "join", "list"],
    );
    assert_eq!(audit["requests"], json!([]));
}

enum Reply {
    Disconnect,
    Stall,
    Http(String),
}

fn http_reply(status: u16, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} Fixture\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{headers}\r\n{body}",
        body.len()
    )
}

struct HttpsPeer {
    url: String,
    pin: String,
    server: thread::JoinHandle<(TcpListener, Vec<Value>, rustls::NamedGroup)>,
}

impl HttpsPeer {
    fn start<const N: usize>(replies: [Reply; N]) -> Self {
        let cert = generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let pin = pin(&cert);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}/mcp", listener.local_addr().unwrap());
        let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.cert.der().clone()],
                cert.signing_key.serialize_der().try_into().unwrap(),
            )
            .unwrap();
        let config = Arc::new(config);
        let server = thread::spawn(move || {
            let mut ids = Vec::new();
            let mut group = None;
            for reply in replies {
                let (socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(20)))
                    .unwrap();
                let conn = ServerConnection::new(config.clone()).unwrap();
                let mut stream = BufReader::new(StreamOwned::new(conn, socket));
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                assert_eq!(line, "POST /mcp HTTP/1.1\r\n");
                let mut length = 0;
                loop {
                    line.clear();
                    assert_ne!(stream.read_line(&mut line).unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("content-length: ") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let request: Value = serde_json::from_slice(&body).unwrap();
                ids.push(request["id"].clone());
                let tls = stream.get_mut();
                group = tls
                    .conn
                    .negotiated_key_exchange_group()
                    .map(|group| group.name());
                match reply {
                    Reply::Disconnect => {}
                    Reply::Stall => match stream.read(&mut [0]) {
                        Ok(0) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {}
                        result => panic!("expected the timed-out client to close: {result:?}"),
                    },
                    Reply::Http(response) => {
                        tls.write_all(response.as_bytes()).unwrap();
                        tls.flush().unwrap();
                    }
                }
            }
            (listener, ids, group.unwrap())
        });
        Self { url, pin, server }
    }

    fn finish(self, expected_ids: &[Value]) -> rustls::NamedGroup {
        let (listener, ids, group) = self.server.join().unwrap();
        assert_eq!(ids, expected_ids);
        listener.set_nonblocking(true).unwrap();
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        group
    }
}

fn bridge_command(url: &str, bearer_file: &Path) -> assert_cmd::Command {
    let mut command = relay();
    command
        .args(["mcp", "--connect", url, "--bearer-file"])
        .arg(bearer_file)
        .timeout(Duration::from_secs(25));
    command
}

// Ticket 38 AC 1, functional
#[test]
fn mcp_bridge_continues_after_failed_posts() {
    let temp = tempdir().unwrap();
    let ids = [
        json!(1),
        json!("drop"),
        json!(3),
        json!(4),
        json!(5),
        json!(6),
        Value::Null,
        json!(7),
    ];
    let success = json!({"jsonrpc":"2.0", "id":7, "result":{"tools":[]}});
    let peer = HttpsPeer::start([
        Reply::Stall,
        Reply::Disconnect,
        Reply::Http("invalid HTTP sensitive-text\r\n\r\n".into()),
        Reply::Http(http_reply(
            200,
            "",
            r#"{"jsonrpc":"2.0","id":99,"result":{"text":"sensitive-text"}}"#,
        )),
        Reply::Http(http_reply(307, "Location: /redirect\r\n", "sensitive-text")),
        Reply::Http(http_reply(
            200,
            "",
            r#"{"jsonrpc":"2.0","id":6,"error":"sensitive-text"}"#,
        )),
        Reply::Disconnect,
        Reply::Http(http_reply(200, "", &success.to_string())),
    ]);
    let mut input = String::new();
    for id in &ids {
        let message = if id.is_null() {
            json!({"jsonrpc":"2.0", "method":"notifications/initialized"})
        } else {
            json!({"jsonrpc":"2.0", "id":id, "method":"tools/list"})
        };
        input.push_str(&format!("{message}\n"));
    }
    let result = bridge_command(&peer.url, &write_bearer(temp.path()))
        .args(["--spki-sha512", &peer.pin])
        .write_stdin(input)
        .assert()
        .success()
        .stderr("");
    let stdout = std::str::from_utf8(&result.get_output().stdout).unwrap();
    assert!(!stdout.contains(BOB));
    let responses: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut expected: Vec<_> = ids[..6]
        .iter()
        .map(|id| json!({"jsonrpc":"2.0", "id":id, "error":{"code":-32000, "message":"Relay HTTPS POST failed"}}))
        .collect();
    expected.push(success);
    assert_eq!(responses, expected);
    peer.finish(&ids);
}

// Ticket 38 AC 1, functional
#[test]
fn mcp_bridge_uses_fixed_json_rpc_error_messages() {
    let cases = [
        (-32700, "Parse error"),
        (-32600, "Invalid Request"),
        (-32601, "Method not found"),
        (-32602, "Invalid params"),
        (-32603, "Internal error"),
        (-32000, "Relay MCP request failed"),
    ];
    let mut input = String::new();
    let mut expected = String::new();
    let peer = HttpsPeer::start(cases.map(|(code, message)| {
        input.push_str(&format!("{}\n", json!({"jsonrpc":"2.0", "id":code, "method":"tools/list"})));
        expected.push_str(&format!("{}\n", json!({"jsonrpc":"2.0", "id":code, "error":{"code":code, "message":message}})));
        let reply = json!({"jsonrpc":"2.0", "id":code, "error":{"code":code, "message":"sensitive-text", "data":"private-data"}});
        Reply::Http(http_reply(200, "", &reply.to_string()))
    }));
    let temp = tempdir().unwrap();
    bridge_command(&peer.url, &write_bearer(temp.path()))
        .args(["--spki-sha512", &peer.pin])
        .write_stdin(input)
        .assert()
        .success()
        .stdout(expected)
        .stderr("");
    peer.finish(&cases.map(|(code, _)| json!(code)));
}

// Ticket 38 AC 2, functional
#[test]
fn mcp_bridge_exits_on_http_auth_failure() {
    let temp = tempdir().unwrap();
    let bearer_file = write_bearer(temp.path());
    for status in [401, 403] {
        let peer = HttpsPeer::start([Reply::Http(http_reply(
            status,
            "mcp-session-id: sensitive-text\r\n",
            &format!("Bearer {BOB} sensitive-text"),
        ))]);
        assert_redacted(fails(
            bridge_command(&peer.url, &bearer_file)
                .args(["--spki-sha512", &peer.pin])
                .write_stdin(format!("{0}\n{0}\n", initialize())),
            &[],
            1,
            "authentication failed",
        ));
        peer.finish(&[json!(1)]);
    }
}

// Ticket 38 AC 2, functional
#[test]
fn mcp_bridge_exits_on_untrusted_certificate() {
    let fixture = Workspace::start();
    assert_redacted(fails(
        bridge_command(&fixture.server.url, &fixture.bearer_file)
            .write_stdin(format!("{}\n", initialize())),
        &[],
        1,
        "could not reach or verify",
    ));
}

fn wrong_pin_and_wrong_name(mut attempt: impl FnMut(&Workspace, &str, &str)) {
    let cert = generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let fixture = Workspace::with_certificate(&cert);
    let dns = format!("https://localhost:{}/mcp", fixture.server.addr.port());
    #[cfg(target_os = "macos")]
    {
        use rustls::{ClientConfig, ClientConnection, pki_types::ServerName};
        use std::net::TcpStream;
        let provider = Arc::new(default_provider());
        let verifier = rustls_platform_verifier::Verifier::new_with_extra_roots(
            [cert.cert.der().clone()],
            provider.clone(),
        )
        .unwrap();
        let config = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        let mut conn =
            ClientConnection::new(Arc::new(config), ServerName::try_from("localhost").unwrap())
                .unwrap();
        let mut socket = TcpStream::connect(fixture.server.addr).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        conn.complete_io(&mut socket)
            .expect("macOS trust with a fixture-only anchor");
    }
    attempt(&fixture, &dns, &"00".repeat(64));
    attempt(&fixture, &fixture.server.url, &fixture.pin);
    let mut expired = rcgen::CertificateParams::new(vec!["127.0.0.1".into()]).unwrap();
    expired.not_before = rcgen::date_time_ymd(2000, 1, 1);
    expired.not_after = rcgen::date_time_ymd(2001, 1, 1);
    let signing_key = KeyPair::generate().unwrap();
    let cert = expired.self_signed(&signing_key).unwrap();
    let fixture = Workspace::with_certificate(&CertifiedKey { cert, signing_key });
    attempt(&fixture, &fixture.server.url, &fixture.pin);
}

// Ticket 36 AC 4, functional
#[test]
fn join_https_rejects_wrong_pin_and_name() {
    wrong_pin_and_wrong_name(|_, url, pin| {
        assert_redacted(fails(
            relay().write_stdin(BOB).args(join_args(url)),
            &["--spki-sha512", pin],
            1,
            "could not reach or verify",
        ));
    });
}

// Ticket 36 AC 4 and ticket 38 AC 2, functional
#[test]
fn mcp_bridge_rejects_wrong_pin_and_name() {
    wrong_pin_and_wrong_name(|fixture, url, pin| {
        assert_redacted(fails(
            bridge_command(url, &fixture.bearer_file)
                .args(["--spki-sha512", pin])
                .write_stdin(format!("{}\n", initialize())),
            &[],
            1,
            "could not reach or verify",
        ));
    });
}

// Ticket 36 AC 4, functional
#[test]
fn https_clients_reject_malformed_spki_pins() {
    let fixture = Workspace::start();
    let endpoint = &fixture.server.url;
    let pin_file = fixture.temp.path().join("endpoint.pin");
    let message = "SPKI pin must contain 128 hexadecimal digits";
    for pin in ["a".repeat(64), "a".repeat(127), "a".repeat(128) + "xx"] {
        fs::write(&pin_file, format!("{pin}\n")).unwrap();
        for args in [
            &join_args(endpoint)[..],
            &[
                "mcp",
                "--connect",
                endpoint,
                "--bearer-file",
                fixture.bearer_file.to_str().unwrap(),
            ],
        ] {
            fails(relay().args(args), &["--spki-sha512", &pin], 2, message);
            fails(
                relay().args(args).arg("--spki-sha512-file").arg(&pin_file),
                &[],
                2,
                message,
            );
        }
    }
}

// Ticket 36 AC 5, functional
#[test]
fn mcp_bridge_round_trips_stdio_to_pinned_https() {
    let fixture = Workspace::start();
    let pin_file = fixture.temp.path().join("endpoint.pin");
    fs::write(&pin_file, format!("{}\n", fixture.pin)).unwrap();
    let mut bridge = Command::new(assert_cmd::cargo::cargo_bin!("relay"));
    bridge
        .env_remove("RELAY_ROOT")
        .env_remove("RELAY_AGENT")
        .env("RELAY_BEARER", ALICE)
        .args([
            "mcp",
            "--connect",
            &fixture.server.url,
            "--spki-sha512-file",
        ])
        .arg(pin_file)
        .arg("--bearer-file")
        .arg(&fixture.bearer_file);
    let mut client = Client::connect(bridge);
    assert_eq!(
        client.call("pod_list", json!({})),
        json!({"actor":"bob","pods":[]})
    );
    client.tool_error(
        "pod_join_request",
        json!({"pod":"work","id":ID,"actor":"sensitive-text"}),
        "invalid arguments",
    );
    let pending = client.call("pod_join_request", json!({"pod":"work","id":ID}));
    assert_eq!(pending["requester"], "bob");
    assert_eq!(pending["state"]["status"], "pending");
    client.finish();
}

// Ticket 36 AC 6, functional
#[test]
fn mcp_bridge_rejects_unsafe_bearer_files_and_inline_bearers() {
    let fixture = Workspace::start();
    let args = [
        "mcp",
        "--connect",
        &fixture.server.url,
        "--spki-sha512",
        &fixture.pin,
    ];
    let link = fixture.temp.path().join("link.bearer");
    symlink(&fixture.bearer_file, &link).unwrap();
    let fifo = fixture.temp.path().join("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    for path in [&link, &fifo, &fixture.root] {
        assert_redacted(fails(
            relay()
                .args(args)
                .arg("--bearer-file")
                .arg(path)
                .timeout(Duration::from_secs(5)),
            &[],
            2,
            "mode 0600",
        ));
    }
    for mode in [0o400, 0o604, 0o660, 0o700] {
        fs::set_permissions(&fixture.bearer_file, fs::Permissions::from_mode(mode)).unwrap();
        assert_redacted(fails(
            relay()
                .args(args)
                .arg("--bearer-file")
                .arg(&fixture.bearer_file),
            &[],
            2,
            "mode 0600",
        ));
    }
    assert_redacted(fails(
        relay().args(args).args(["--bearer", BOB]),
        &[],
        2,
        "unknown argument",
    ));
    assert_redacted(fails(
        relay().args(args).env("RELAY_BEARER", BOB),
        &[],
        2,
        "--bearer-file",
    ));
    assert_redacted(fails(
        relay().args(args).write_stdin(BOB),
        &[],
        2,
        "--bearer-file",
    ));
}
