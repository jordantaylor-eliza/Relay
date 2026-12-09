use std::{net::SocketAddr, path::Path};

use axum::{
    Router,
    body::to_bytes,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rustls::pki_types::{DnsName, PrivatePkcs8KeyDer};

use super::{ENDPOINT, MAX_BODY_BYTES, REQUEST_TIMEOUT, certified_tls, serve_http, tls_config};

pub enum HostedTls<'a> {
    Files(&'a Path, &'a Path),
    SelfSigned,
}

/// Serve the hosted transport without constructing a local MCP service or storage.
pub fn serve_hosted(
    bind: SocketAddr,
    hostname: String,
    tls: HostedTls<'_>,
) -> Result<(), &'static str> {
    DnsName::try_from(hostname.as_str()).map_err(|_| "--hostname requires a DNS name")?;
    let tls = match tls {
        HostedTls::Files(cert, key) => tls_config(cert, key)?,
        HostedTls::SelfSigned => {
            // The ALB authenticates the public endpoint and uses this certificate only for target encryption.
            let cert = rcgen::generate_simple_self_signed(vec![hostname.clone()])
                .map_err(|_| "could not generate a hosted TLS certificate")?;
            certified_tls(
                vec![cert.cert.der().clone()],
                PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
            )?
        }
    };
    let origin = format!("https://{hostname}");
    let app = Router::new()
        .route(ENDPOINT, post(mcp))
        .route("/healthz", get(|| async { StatusCode::OK }))
        .with_state((hostname, origin));
    serve_http(bind, Some(tls), app, false)
}

async fn mcp(State((hostname, origin)): State<(String, String)>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let headers = &parts.headers;
    let host = single_header(headers, "host");
    if parts.uri.authority().is_some()
        || !matches!(host, Ok(Some(host)) if host.strip_suffix(":443").unwrap_or(host).eq_ignore_ascii_case(&hostname))
        || !matches!(single_header(headers, "origin"), Ok(value) if value.is_none_or(|value| value == origin))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !matches!(single_header(headers, "content-type"), Ok(Some(value)) if is_media_type(value, "application/json"))
    {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }
    match tokio::time::timeout(REQUEST_TIMEOUT, to_bytes(body, MAX_BODY_BYTES)).await {
        Ok(Ok(_)) => {}
        Ok(Err(_)) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
    };
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
    )
        .into_response()
}

fn is_media_type(value: &str, expected: &str) -> bool {
    value
        .split(';')
        .next()
        .is_some_and(|media| media.trim().eq_ignore_ascii_case(expected))
}

fn single_header<'a>(headers: &'a HeaderMap, name: &str) -> Result<Option<&'a str>, ()> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .map(|value| value.to_str())
        .transpose()
        .map_err(|_| ())?;
    if values.next().is_some() {
        return Err(());
    }
    Ok(value)
}
