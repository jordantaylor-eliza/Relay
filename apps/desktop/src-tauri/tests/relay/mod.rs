use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use data_encoding::HEXLOWER;
use serde_json::json;
use sha2::{Digest, Sha512};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::timeout,
};

use super::{ConnectionError, Endpoint, TOKEN, authenticated_client, certificate};

const EMPTY_TOKEN: &str = "65ab5b22dfcceaed444b10941562a235c3434e3c9352386132c0a8f2acf19be4";
const UNKNOWN_TOKEN: &str = "0863117fcf151ba5c5b309148dc277c77e8813a3636722a9ff1b89d1d3c20c63";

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

// Ticket 15 AC 3, integration
#[tokio::test]
async fn relay_mcp_handshake_checks_tools_and_reads_actor() {
    let relay = relay_binary();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    for args in [
        &["pod", "create", "project"][..],
        &[
            "pod",
            "create",
            "project/child",
            "--purpose",
            "Child project",
        ],
        &["--pod", "project/child", "pod", "grant", "worker-1"],
    ] {
        let status = Command::new(&relay)
            .arg("--root")
            .arg(&root)
            .args(["--agent", "owner"])
            .args(args)
            .stdout(Stdio::null())
            .status()
            .await
            .unwrap();
        assert!(status.success());
    }

    let (ca, cert, key) = certificate();
    let cert_path = dir.path().join("relay.pem");
    let key_path = dir.path().join("key.pem");
    let token_path = dir.path().join("tokens");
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

    let mut server = Command::new(&relay)
        .arg("--root")
        .arg(&root)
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
    let connect_as = |token| authenticated_client(endpoint.clone(), Some(ca.der().clone()), token);

    let app = connect_as(TOKEN);
    app.initialize().await.unwrap();
    assert_eq!(
        serde_json::to_value(app.list_pods().await.unwrap()).unwrap(),
        json!({"actor":"worker-1","pods":[{"id":"project/child","role":"worker","purpose":"Child project"}]}),
    );
    let empty = connect_as(EMPTY_TOKEN);
    empty.initialize().await.unwrap();
    assert_eq!(
        serde_json::to_value(empty.list_pods().await.unwrap()).unwrap(),
        json!({"actor":"without-pods","pods":[]})
    );
    assert_eq!(
        connect_as(UNKNOWN_TOKEN).initialize().await.err(),
        Some(ConnectionError::Authentication)
    );
    server.kill().await.unwrap();
}
