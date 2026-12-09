mod hosted;
pub use hosted::{HostedTls, serve_hosted};
mod invite;
mod tokens;

use std::{
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener},
    path::Path,
    sync::Arc,
    time::Duration,
};

use axum::{
    Router,
    extract::{Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, post},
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
    app_managed: bool,
    invite_trusted_proxy: Option<IpAddr>,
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
            app_managed: false,
            invite_trusted_proxy: None,
        })
    }

    /// Trust one TLS proxy to overwrite X-Forwarded-For with the client IP.
    pub fn invite_trusted_proxy(mut self, address: IpAddr) -> Self {
        self.invite_trusted_proxy = Some(address.to_canonical());
        self
    }

    /// Use the desktop's exact loopback authority and stop when the parent closes stdin.
    pub fn app_managed(mut self) -> Result<Self, &'static str> {
        if !matches!(
            self.bind.ip(),
            IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
        ) || self.bind.port() == 0
            || self.tls.is_none()
        {
            return Err("app-managed MCP requires a fixed loopback HTTPS address");
        }
        self.app_managed = true;
        Ok(self)
    }

    /// Serve until the listener stops. Errors are safe to print to stderr.
    pub fn serve(self, relay: Relay<LocalDirStorage>) -> Result<(), &'static str> {
        let mcp = RelayMcp::new(relay, None);
        let config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(self.allowed_hosts.clone())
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
        let boundary = self.app_managed.then(|| {
            let host = self.bind.to_string();
            let origin = format!("https://{host}");
            (host, origin)
        });
        let exact_host = boundary.as_ref().map(|(host, _)| host.clone());
        let mut app = Router::new()
            .route(ENDPOINT, any(handle_mcp))
            .with_state(Arc::new((services, boundary)));
        if self.tls.is_some() {
            app = app.merge(
                Router::new()
                    .route(invite::PATH, post(invite::redeem))
                    .with_state(Arc::new(invite::InviteState {
                        relay: Arc::clone(&mcp.relay),
                        hosts: self.allowed_hosts,
                        exact_host,
                        trusted_proxy: self.invite_trusted_proxy,
                        sources: Default::default(),
                    })),
            );
        }

        serve_http(self.bind, self.tls, app, self.app_managed)
    }
}

fn serve_http(
    bind: SocketAddr,
    tls: Option<RustlsConfig>,
    app: Router,
    app_managed: bool,
) -> Result<(), &'static str> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "could not start the MCP HTTP runtime")?;
    runtime.block_on(async move {
        let listener = TcpListener::bind(bind).map_err(|_| "could not bind MCP HTTP listener")?;
        let addr = listener
            .local_addr()
            .map_err(|_| "could not read MCP HTTP listener address")?;
        let server =
            axum_server::from_tcp(listener).map_err(|_| "could not set up MCP HTTP listener")?;
        let mut server = server.http1_only();
        if app_managed {
            let handle = axum_server::Handle::new();
            server = server.handle(handle.clone());
            std::thread::Builder::new()
                .spawn(move || {
                    let _ = std::io::stdin().lock().read(&mut [0]);
                    handle.shutdown();
                })
                .map_err(|_| "could not watch the app-managed MCP server")?;
        }
        server
            .http_builder()
            .http1()
            .header_read_timeout(IO_TIMEOUT)
            .max_buf_size(MAX_HEADER_BUFFER_BYTES);
        let scheme = if tls.is_some() { "https" } else { "http" };
        eprintln!("Relay MCP listening at {scheme}://{addr}{ENDPOINT}");
        let app = app.into_make_service_with_connect_info::<SocketAddr>();
        let result = match tls {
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

type HttpState = (Tokens<ToolService>, Option<(String, String)>);

async fn handle_mcp(State(state): State<Arc<HttpState>>, mut request: Request) -> Response {
    let (tokens, boundary) = state.as_ref();
    let headers = request.headers();
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let origin = origins.next();
    if let Some((host, expected_origin)) = boundary {
        let mut hosts = headers.get_all(header::HOST).iter();
        if !hosts
            .next()
            .is_some_and(|value| value.as_bytes() == host.as_bytes())
            || hosts.next().is_some()
            || request.uri().authority().is_some()
            || origins.next().is_some()
            || origin.is_some_and(|value| value.as_bytes() != expected_origin.as_bytes())
        {
            return StatusCode::FORBIDDEN.into_response();
        }
        request.headers_mut().remove(header::ORIGIN);
    } else if origin.is_some() {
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
    certified_tls(certs, key)
}

fn certified_tls(
    certs: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<RustlsConfig, &'static str> {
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
