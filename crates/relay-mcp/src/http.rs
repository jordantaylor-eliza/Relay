mod tokens;

use std::{
    net::{SocketAddr, TcpListener},
    path::Path,
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::any,
};
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use relay_core::Relay;
use relay_schema::Identifier;
use relay_storage::LocalDirStorage;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rustls::{
    ServerConfig,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
};

use crate::RelayMcp;
use tokens::Tokens;

const IO_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_HEADER_BUFFER_BYTES: usize = 32 * 1024;
const ENDPOINT: &str = "/mcp";

type ToolService = StreamableHttpService<RelayMcp, LocalSessionManager>;

/// Validated configuration for Relay's authenticated Streamable HTTP server.
pub struct HttpServer {
    bind: SocketAddr,
    tokens: Tokens<Identifier>,
    tls: Option<RustlsConfig>,
    allowed_hosts: Vec<String>,
}

impl HttpServer {
    /// Load credentials and validate the transport configuration before listening.
    pub fn load(
        bind: SocketAddr,
        token_file: &Path,
        tls_files: Option<(&Path, &Path)>,
        extra_hosts: Vec<String>,
    ) -> Result<Self, &'static str> {
        if !bind.ip().is_loopback() && tls_files.is_none() {
            return Err("non-loopback HTTP binds require --tls-cert and --tls-key");
        }
        let mut allowed_hosts = StreamableHttpServerConfig::default().allowed_hosts;
        allowed_hosts.push(bind.ip().to_string());
        for host in extra_hosts {
            let authority = host
                .parse::<axum::http::uri::Authority>()
                .map_err(|_| "--allow-host requires a hostname or IP with an optional port")?;
            if authority.host().contains('*') || host.contains('@') || authority.host().is_empty() {
                return Err("--allow-host requires a hostname or IP with an optional port");
            }
            allowed_hosts.push(host);
        }
        Ok(Self {
            bind,
            tokens: Tokens::load(token_file)?,
            tls: tls_files
                .map(|(cert, key)| tls_config(cert, key))
                .transpose()?,
            allowed_hosts,
        })
    }

    /// Serve until the listener stops. Errors are safe to print to stderr.
    pub fn serve(self, relay: Relay<LocalDirStorage>) -> Result<(), &'static str> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "could not start the MCP HTTP runtime")?;
        let mcp = RelayMcp::new(relay, None);
        let config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(self.allowed_hosts)
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(MAX_BODY_BYTES);
        let services = self.tokens.map(|agent| {
            let mcp = RelayMcp {
                agent: Some(agent),
                ..mcp.clone()
            };
            StreamableHttpService::new(move || Ok(mcp.clone()), Arc::default(), config.clone())
        });
        let app = Router::new()
            .route(ENDPOINT, any(handle_mcp))
            .with_state(Arc::new(services));

        runtime.block_on(async move {
            let listener =
                TcpListener::bind(self.bind).map_err(|_| "could not bind MCP HTTP listener")?;
            let addr = listener
                .local_addr()
                .map_err(|_| "could not read MCP HTTP listener address")?;
            let server = axum_server::from_tcp(listener)
                .map_err(|_| "could not set up MCP HTTP listener")?;
            let mut server = server.http1_only();
            server
                .http_builder()
                .http1()
                .header_read_timeout(IO_TIMEOUT)
                .max_buf_size(MAX_HEADER_BUFFER_BYTES);
            let scheme = if self.tls.is_some() { "https" } else { "http" };
            eprintln!("Relay MCP listening at {scheme}://{addr}{ENDPOINT}");
            let app = app.into_make_service();
            let result = match self.tls {
                Some(tls) => {
                    server
                        .acceptor(RustlsAcceptor::new(tls).handshake_timeout(IO_TIMEOUT))
                        .serve(app)
                        .await
                }
                None => server.serve(app).await,
            };
            result.map_err(|_| "MCP HTTP server failed")
        })
    }
}

async fn handle_mcp(
    State(tokens): State<Arc<Tokens<ToolService>>>,
    mut request: Request,
) -> Response {
    if request.headers().contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(service) = tokens.authenticate(request.headers()) else {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
        )
            .into_response();
    };
    request.headers_mut().remove(header::AUTHORIZATION);
    match tokio::time::timeout(REQUEST_TIMEOUT, service.handle(request)).await {
        Ok(response) => response.into_response(),
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

fn tls_config(cert: &Path, key: &Path) -> Result<RustlsConfig, &'static str> {
    let certs = CertificateDer::pem_file_iter(cert)
        .and_then(Iterator::collect)
        .map_err(|_| "could not read TLS certificates from --tls-cert")?;
    let key = PrivateKeyDer::from_pem_file(key)
        .map_err(|_| "could not read the TLS private key from --tls-key")?;
    let mut config = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .map_err(|_| "could not configure TLS 1.3")?
    .with_no_client_auth()
    .with_single_cert(certs, key)
    .map_err(|_| "could not configure TLS with the supplied certificate and key")?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(RustlsConfig::from_config(Arc::new(config)))
}
