use super::{
    ALICE, MCP_PROTOCOL, Server, connect_tls, fails, fs, initialize, json, mapping, mcp_message,
    send_args, tempdir, tls_post, tls_response,
};
use rustls::RootCertStore;
use serde_json::Value;
use std::{
    io::{BufReader, Read, Write},
    path::Path,
    process::Command,
};

const HOSTED_VERSION: &str = "2026-07-28";
const HOSTED_ACCEPT: &str = "Accept: application/json, text/event-stream\r\n";

fn hosted(root: &Path) -> (Server, RootCertStore) {
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let cert = root.with_file_name("cert.pem");
    let key = root.with_file_name("key.pem");
    fs::write(&cert, generated.cert.pem()).unwrap();
    fs::write(&key, generated.signing_key.serialize_pem()).unwrap();
    let server = Server::spawn(
        Command::new(assert_cmd::cargo::cargo_bin!("relay"))
            .env("RELAY_ROOT", root)
            .env("RELAY_AGENT", "alice")
            .args(["mcp", "--hosted", "--hostname", "localhost", "--port", "0"])
            .arg("--tls-cert")
            .arg(cert)
            .arg("--tls-key")
            .arg(key),
    );
    let mut roots = RootCertStore::empty();
    roots.add(generated.cert.der().clone()).unwrap();
    (server, roots)
}

fn modern_call() -> Value {
    mcp_message(
        "tools/call",
        json!({
            "name":"send", "arguments":send_args(),
            "_meta":{
                "io.modelcontextprotocol/protocolVersion": HOSTED_VERSION,
                "io.modelcontextprotocol/clientCapabilities": {}
            }
        }),
    )
}

fn hosted_post(
    server: &Server,
    roots: &RootCertStore,
    headers: &str,
    body: &Value,
) -> (u16, String) {
    tls_response(tls_post(
        server,
        roots,
        "/mcp",
        &format!("{HOSTED_ACCEPT}{headers}"),
        body,
    ))
}

#[test]
fn hosted_http_validates_both_protocol_revisions() {
    let temp = tempdir().unwrap();
    let (server, roots) = hosted(&temp.path().join("relay"));
    let modern = "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\nMcp-Name: send\r\n";
    let call = modern_call();
    assert_eq!(hosted_post(&server, &roots, modern, &call).0, 401);
    assert_eq!(hosted_post(&server, &roots, "", &initialize()).0, 401);
    let followup = mcp_message("tools/list", json!({}));
    let legacy = "MCP-Protocol-Version: 2025-11-25\r\n";
    assert_eq!(hosted_post(&server, &roots, legacy, &followup).0, 401);

    for headers in [
        "",
        "MCP-Protocol-Version: 2026-07-28\r\n",
        "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\n",
        "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/list\r\nMcp-Name: send\r\n",
        "MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\nMcp-Name: reply\r\n",
        "MCP-Protocol-Version: 2026-07-28\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/call\r\nMcp-Name: send\r\n",
        legacy,
    ] {
        let (status, body) = hosted_post(&server, &roots, headers, &call);
        assert_eq!(status, 400, "{headers}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error"]["code"],
            -32020
        );
    }
    assert_eq!(
        hosted_post(
            &server,
            &roots,
            "MCP-Protocol-Version: 2025-06-18\r\n",
            &initialize()
        )
        .0,
        400
    );
    for (origin, expected) in [
        ("Origin: https://localhost\r\n", 401),
        ("Origin: https://elsewhere.example\r\n", 403),
        (
            "Origin: https://localhost\r\nOrigin: https://localhost\r\n",
            403,
        ),
    ] {
        assert_eq!(
            hosted_post(&server, &roots, origin, &initialize()).0,
            expected
        );
    }

    let large = mcp_message("initialize", json!({"body":"x".repeat(1024 * 1024)}));
    assert_eq!(hosted_post(&server, &roots, "", &large).0, 413);
    let mut tls = connect_tls(&server, roots, &[&rustls::version::TLS13]);
    write!(
        tls,
        "GET /healthz HTTP/1.1\r\nHost: 10.0.1.2:8443\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    assert_eq!(tls_response(BufReader::new(tls)), (200, String::new()));
}

#[test]
fn hosted_http_refuses_to_start_without_tls() {
    fails(
        &mut super::super::relay(),
        &["mcp", "--hosted", "--hostname", "localhost"],
        2,
        "hosted MCP requires TLS",
    );
}

#[test]
fn hosted_http_without_auth_exposes_no_relay_tools() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("relay");
    fs::create_dir(&root).unwrap();
    let tokens = mapping(&root);
    fails(
        &mut super::super::relay(),
        &[
            "mcp",
            "--hosted",
            "--hostname",
            "localhost",
            "--token-file",
            tokens.to_str().unwrap(),
        ],
        2,
        "conflicting arguments",
    );
    let (server, roots) = hosted(&root);
    for method in ["tools/list", "server/discover", "initialize"] {
        let (headers, body) = match method {
            "initialize" => (String::new(), initialize()),
            "server/discover" => (
                format!("MCP-Protocol-Version: {HOSTED_VERSION}\r\nMcp-Method: {method}\r\n"),
                mcp_message(
                    method,
                    json!({"_meta":{
                        "io.modelcontextprotocol/protocolVersion": HOSTED_VERSION,
                        "io.modelcontextprotocol/clientCapabilities": {}
                    }}),
                ),
            ),
            _ => (
                format!("MCP-Protocol-Version: {MCP_PROTOCOL}\r\n"),
                mcp_message(method, json!({})),
            ),
        };
        assert_eq!(
            hosted_post(
                &server,
                &roots,
                &format!("{headers}Authorization: Bearer {ALICE}\r\n"),
                &body
            ),
            (401, String::new())
        );
    }
    assert_eq!(
        tls_response(tls_post(&server, &roots, "/mcp/invite", "", &json!({}))).0,
        404
    );
}

#[test]
fn hosted_unauthenticated_requests_never_write() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("relay");
    let (server, roots) = hosted(&root);
    for _ in 0..16 {
        let (status, _) = hosted_post(
            &server,
            &roots,
            "MCP-Protocol-Version: 2025-11-25\r\n",
            &mcp_message("tools/call", json!({"name":"send","arguments":send_args()})),
        );
        assert_eq!(status, 401);
    }
    assert!(!root.exists(), "hosted MCP initialized local storage");
}

#[test]
fn hosted_logs_and_errors_omit_request_secrets() {
    let temp = tempdir().unwrap();
    let (mut server, roots) = hosted(&temp.path().join("relay"));
    let secrets = [
        "auth-header-marker",
        "bearer-marker",
        "oauth-code-marker",
        "access-token-marker",
        "refresh-token-marker",
        "message-body-marker",
        "request-id-marker",
    ];
    let request = json!({
        "jsonrpc":"2.0", "id":secrets[6], "method":"tools/call",
        "params":{"name":"send","arguments":{"code":secrets[2],"access_token":secrets[3],
            "refresh_token":secrets[4],"body":secrets[5]}}
    });
    let authorization = format!("Authorization: {} {}\r\n", secrets[0], secrets[1]);
    let (status, denied) = hosted_post(
        &server,
        &roots,
        &format!("{authorization}MCP-Protocol-Version: {MCP_PROTOCOL}\r\n"),
        &request,
    );
    assert_eq!(status, 401);
    let (status, invalid) = hosted_post(
        &server,
        &roots,
        &format!(
            "Authorization: Bearer {}\r\nMCP-Protocol-Version: {}\r\n",
            secrets[1], secrets[2]
        ),
        &request,
    );
    assert_eq!(status, 400);
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    let mut observed = format!("{}\n{denied}\n{invalid}", server.startup_log);
    for line in &server.stderr {
        observed.push_str(&line);
    }
    server
        .child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut observed)
        .unwrap();
    assert!(observed.contains("Relay MCP listening at https://"));
    for secret in secrets {
        assert!(!observed.contains(secret), "request data leaked");
    }
}
