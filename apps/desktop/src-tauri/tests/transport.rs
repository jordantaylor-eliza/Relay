use std::{
    convert::Infallible,
    future::ready,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::{StreamExt, stream};
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::{
    Request, Response, StatusCode,
    body::{Body, Bytes, Frame, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use rcgen::{BasicConstraints, Certificate, CertificateParams, IsCa, Issuer, KeyPair};
use relay_desktop::transport::{ConnectionError, Endpoint, RelayClient, tls_builder};
use rustls::{
    NamedGroup, ProtocolVersion, RootCertStore, ServerConfig, SupportedProtocolVersion,
    crypto::aws_lc_rs::{default_provider, kx_group},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};
use serde_json::{Value, json};
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_rustls::TlsAcceptor;

const TOKEN: &str = "19e7bdbb19b678b42e99bb97a2ebf2e76c56179deadaf00f28a6b58546daed72";
const PROTOCOL: &str = "2025-11-25";

mod relay;

struct Peer {
    endpoint: Endpoint,
    root: CertificateDer<'static>,
    connections: Arc<Mutex<Vec<(ProtocolVersion, NamedGroup)>>>,
    listener: JoinHandle<()>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

fn certificate() -> (Certificate, Certificate, KeyPair) {
    let mut ca = CertificateParams::default();
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_key = KeyPair::generate().unwrap();
    let ca_cert = ca.self_signed(&ca_key).unwrap();
    let issuer = Issuer::new(ca, ca_key);
    let key = KeyPair::generate().unwrap();
    let cert = CertificateParams::new(["localhost".to_owned()])
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
    (ca_cert, cert, key)
}

async fn peer<B: Body<Data = Bytes, Error = Infallible> + Send + 'static>(
    version: &'static SupportedProtocolVersion,
    classical_only: bool,
    respond: impl Fn(Value) -> Response<B> + Send + Sync + 'static,
) -> Peer {
    async_peer(version, classical_only, move |request| {
        ready(respond(request))
    })
    .await
}

async fn async_peer<B, F>(
    version: &'static SupportedProtocolVersion,
    classical_only: bool,
    respond: impl Fn(Value) -> F + Send + Sync + 'static,
) -> Peer
where
    B: Body<Data = Bytes, Error = Infallible> + Send + 'static,
    F: Future<Output = Response<B>> + Send + 'static,
{
    let (ca_cert, cert, key) = certificate();
    let mut provider = default_provider();
    if classical_only {
        provider.kx_groups = vec![kx_group::X25519];
    }
    let server = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(server));
    let tcp = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = Endpoint::parse(&format!(
        "https://localhost:{}/mcp",
        tcp.local_addr().unwrap().port()
    ))
    .unwrap();
    let connections = Arc::new(Mutex::new(vec![]));
    let observed = Arc::clone(&connections);
    let respond = Arc::new(respond);
    let listener = tokio::spawn(async move {
        while let Ok((stream, _)) = tcp.accept().await {
            let (acceptor, observed, respond) =
                (acceptor.clone(), observed.clone(), respond.clone());
            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(stream).await else {
                    return;
                };
                let (_, session) = tls.get_ref();
                observed.lock().unwrap().push((
                    session.protocol_version().unwrap(),
                    session.negotiated_key_exchange_group().unwrap().name(),
                ));
                let service = service_fn(|request: Request<Incoming>| {
                    let respond = respond.clone();
                    async move {
                        assert_eq!(request.method(), "POST");
                        assert_eq!(request.uri().path(), "/mcp");
                        assert!(request.headers()["authorization"] == format!("Bearer {TOKEN}"));
                        assert_eq!(request.headers()["mcp-protocol-version"], PROTOCOL);
                        assert_eq!(
                            request.headers()["accept"],
                            "application/json, text/event-stream"
                        );
                        let bytes = request.into_body().collect().await.unwrap().to_bytes();
                        let body = serde_json::from_slice(&bytes).unwrap();
                        Ok::<_, Infallible>(respond(body).await)
                    }
                });
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(tls), service)
                    .await;
            });
        }
    });
    Peer {
        endpoint,
        root: ca_cert.der().clone(),
        connections,
        listener,
    }
}

fn client(endpoint: Endpoint, root: Option<CertificateDer<'static>>) -> RelayClient {
    authenticated_client(endpoint, root, TOKEN)
}

fn authenticated_client(
    endpoint: Endpoint,
    root: Option<CertificateDer<'static>>,
    token: &str,
) -> RelayClient {
    let mut roots = RootCertStore::empty();
    if let Some(root) = root {
        roots.add(root).unwrap();
    }
    RelayClient::with_tls(
        endpoint,
        token.as_bytes(),
        tls_builder()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
    .unwrap()
}

fn response(request: &Value, result: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            json!({
                "jsonrpc":"2.0", "id":request["id"], "result":result
            })
            .to_string(),
        )))
        .unwrap()
}

fn init(request: &Value, version: &str) -> Response<Full<Bytes>> {
    assert_eq!(request["params"]["protocolVersion"], PROTOCOL);
    response(
        request,
        json!({"protocolVersion":version,"capabilities":{"tools":{}}}),
    )
}

fn fixture(request: Value) -> Response<Full<Bytes>> {
    match request["method"].as_str().unwrap() {
        "initialize" => init(&request, PROTOCOL),
        "notifications/initialized" => {
            assert!(request.get("id").is_none());
            Response::builder()
                .status(StatusCode::ACCEPTED)
                .body(Full::default())
                .unwrap()
        }
        "tools/list" => response(
            &request,
            json!({"tools":[
                {"name":"pod_list"}, {"name":"pod_show"}, {"name":"thread"},
                {"name":"send"}, {"name":"reply"}, {"name":"steer"}, {"name":"pod_grant"},
                {"name":"pod_revoke"}, {"name":"pod_join_list"}, {"name":"pod_join_approve_project"}, {"name":"pod_join_request"},
                {"name":"pod_join_withdraw"}, {"name":"pod_join_approve"}, {"name":"pod_join_deny"},
                {"name":"handoff"}, {"name":"claim"}
            ]}),
        ),
        _ => panic!("unexpected MCP method"),
    }
}

// Ticket 29 AC 3, integration at the HTTPS response boundary.
#[tokio::test]
async fn relay_https_desktop_claim_handles_redacted_conflict() {
    let id = uuid::Uuid::new_v4();
    let server = peer(&rustls::version::TLS13, false, move |request| {
        assert_eq!(request["params"], json!({
            "name": "claim", "arguments": {"action": "claim", "pod": "project/child", "id": id}
        }));
        response(&request, json!({
            "content": [{"type": "text", "text": "inbox entry is already claimed"}], "isError": true
        }))
    }).await;
    let app = client(server.endpoint.clone(), Some(server.root.clone()));
    let input = relay_desktop::actions::Claim {
        pod: "project/child".to_owned().try_into().unwrap(),
        id,
    };
    assert_eq!(
        app.claim(&"worker-2".parse().unwrap(), input).await.err(),
        Some(ConnectionError::ClaimUnavailable)
    );
}

// Ticket 27 AC 2, integration
#[tokio::test]
async fn discovery_head_crosses_ipc_as_a_lossless_decimal() {
    let server = peer(&rustls::version::TLS13, false, |request| {
        assert_eq!(
            request["params"],
            json!({"name":"pod_list", "arguments":{}})
        );
        let listing = json!({
            "actor": "worker",
            "pods": [{"id": "parent/child", "role": "worker", "head": u64::MAX}]
        });
        response(
            &request,
            json!({"content":[{"type":"text", "text": listing.to_string()}], "isError":false}),
        )
    })
    .await;
    let app = client(server.endpoint.clone(), Some(server.root.clone()));
    let listing = serde_json::to_value(app.list_pods().await.unwrap()).unwrap();
    assert_eq!(listing["pods"][0]["head"], "18446744073709551615");
}

// Ticket 15 AC 1, integration
#[tokio::test]
async fn relay_https_prefers_hybrid_and_allows_classical_fallback() {
    for (classical_only, expected) in [
        (false, NamedGroup::X25519MLKEM768),
        (true, NamedGroup::X25519),
    ] {
        let peer = peer(&rustls::version::TLS13, classical_only, fixture).await;
        let app = client(peer.endpoint.clone(), Some(peer.root.clone()));
        assert!(app.initialize().await.is_ok());
        let observed = peer.connections.lock().unwrap();
        assert!(!observed.is_empty());
        assert!(
            observed
                .iter()
                .all(|group| *group == (ProtocolVersion::TLSv1_3, expected))
        );
    }
}

// Ticket 15 AC 1, integration
#[tokio::test]
async fn relay_https_rejects_invalid_endpoints_peers_and_responses() {
    for input in [
        "http://localhost/mcp",
        "https://user:credential@localhost/mcp",
        "https://@localhost/mcp",
        "https://localhost/mcp?",
        "https://localhost/mcp#",
        "https:///localhost/mcp",
        "https://elsewhere\\@localhost/mcp",
        &format!("https://localhost/{}", "x".repeat(2048)),
    ] {
        assert_eq!(
            Endpoint::parse(input).err(),
            Some(ConnectionError::InvalidEndpoint)
        );
    }
    let trusted = peer(
        &rustls::version::TLS13,
        false,
        |_| -> Response<Full<Bytes>> { panic!("unexpected HTTP request") },
    )
    .await;
    let wrong_name =
        Endpoint::parse(&trusted.endpoint.as_str().replace("localhost", "127.0.0.1")).unwrap();
    for app in [
        client(trusted.endpoint.clone(), None),
        client(wrong_name, Some(trusted.root.clone())),
    ] {
        assert_eq!(
            app.initialize().await.err(),
            Some(ConnectionError::Unreachable)
        );
    }

    let old = peer(
        &rustls::version::TLS12,
        true,
        |_| -> Response<Full<Bytes>> { panic!("TLS 1.2 request") },
    )
    .await;
    assert_eq!(
        client(old.endpoint.clone(), Some(old.root.clone()))
            .initialize()
            .await
            .err(),
        Some(ConnectionError::Unreachable)
    );

    let redirected = peer(&rustls::version::TLS13, false, |_| {
        Response::builder()
            .status(StatusCode::TEMPORARY_REDIRECT)
            .header("location", "/other")
            .body(Full::default())
            .unwrap()
    })
    .await;
    assert_eq!(
        client(redirected.endpoint.clone(), Some(redirected.root.clone()))
            .initialize()
            .await
            .err(),
        Some(ConnectionError::Protocol)
    );

    let oversized = peer(&rustls::version::TLS13, false, |_| {
        let chunks = (0..17).map(|_| Ok(Frame::data(Bytes::from(vec![b'x'; 64 * 1024]))));
        Response::builder()
            .header("content-type", "application/json")
            .body(StreamBody::new(stream::iter(chunks)))
            .unwrap()
    })
    .await;
    assert_eq!(
        client(oversized.endpoint.clone(), Some(oversized.root.clone()))
            .initialize()
            .await
            .err(),
        Some(ConnectionError::ResponseTooLarge)
    );

    let excessive_cursor = peer(&rustls::version::TLS13, false, |request| {
        if request["method"] == "tools/list" {
            assert!(request["params"].get("cursor").is_none());
            response(
                &request,
                json!({"tools": [], "nextCursor": "x".repeat(16 * 1024)}),
            )
        } else {
            fixture(request)
        }
    })
    .await;
    assert_eq!(
        client(
            excessive_cursor.endpoint.clone(),
            Some(excessive_cursor.root.clone())
        )
        .initialize()
        .await
        .err(),
        Some(ConnectionError::RequestTooLarge)
    );
}

// Ticket 15 AC 1, integration
#[tokio::test]
async fn relay_https_times_out_while_reading_a_response() {
    let stalled = peer(&rustls::version::TLS13, false, |_| {
        let body =
            stream::iter([Ok(Frame::data(Bytes::from_static(b"{")))]).chain(stream::pending());
        Response::builder()
            .header("content-type", "application/json")
            .body(StreamBody::new(body))
            .unwrap()
    })
    .await;
    let app = client(stalled.endpoint.clone(), Some(stalled.root.clone()));
    let result = tokio::time::timeout(Duration::from_secs(15), app.initialize())
        .await
        .expect("request exceeded the desktop timeout");
    assert_eq!(result.err(), Some(ConnectionError::Unreachable));
}

// Ticket 15 AC 3, integration
#[tokio::test]
async fn relay_mcp_rejects_incompatible_peers_and_redacts_errors() {
    type Respond = fn(Value) -> Response<Full<Bytes>>;
    let cases: [(Respond, ConnectionError); 3] = [
        (
            |request| init(&request, "2025-03-26"),
            ConnectionError::Protocol,
        ),
        (
            |_| {
                Response::builder()
                    .status(401)
                    .body(Full::new(Bytes::from_static(b"private body")))
                    .unwrap()
            },
            ConnectionError::Authentication,
        ),
        (
            |request| match request["method"].as_str().unwrap() {
                "tools/list" => response(&request, json!({"tools":[{"name":"pod_list"}]})),
                _ => fixture(request),
            },
            ConnectionError::MissingTool,
        ),
    ];
    for (respond, expected) in cases {
        let peer = peer(&rustls::version::TLS13, false, respond).await;
        let result = client(peer.endpoint.clone(), Some(peer.root.clone()))
            .initialize()
            .await;
        assert_eq!(result.err(), Some(expected));
    }
}

#[tokio::test]
async fn relay_https_bootstrap_keeps_credentials_private() {
    relay::relay_https_bootstrap_keeps_credentials_private().await;
}

#[tokio::test]
async fn relay_https_bootstrap_pins_named_leaf_and_rotates() {
    relay::relay_https_bootstrap_pins_named_leaf_and_rotates().await;
}
