use std::{net::SocketAddr, path::Path};

use axum::{
    Json, Router,
    body::to_bytes,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use data_encoding::BASE64;
use rmcp::model::{ErrorCode, ErrorData};
use rustls::pki_types::{DnsName, PrivatePkcs8KeyDer};
use serde_json::{Value, json};

use super::{ENDPOINT, MAX_BODY_BYTES, REQUEST_TIMEOUT, certified_tls, serve_http, tls_config};

const LEGACY: &str = "2025-11-25";
const MODERN: &str = "2026-07-28";
const VERSION: &str = "mcp-protocol-version";
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";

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
    if !["application/json", "text/event-stream"]
        .into_iter()
        .all(|required| {
            headers.get_all(header::ACCEPT).iter().any(|value| {
                value
                    .to_str()
                    .is_ok_and(|value| value.split(',').any(|value| is_media_type(value, required)))
            })
        })
    {
        return StatusCode::NOT_ACCEPTABLE.into_response();
    }
    let bytes = match tokio::time::timeout(REQUEST_TIMEOUT, to_bytes(body, MAX_BODY_BYTES)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
    };
    let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
        return protocol_error(ErrorData::parse_error("Parse error", None));
    };
    let Some(method) = message["method"].as_str().filter(|name| !name.is_empty()) else {
        return protocol_error(ErrorData::invalid_request("Invalid request", None));
    };
    if message["jsonrpc"] != "2.0"
        || message.get("result").is_some()
        || message.get("error").is_some()
        || message
            .get("id")
            .is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64())
        || message
            .get("params")
            .is_some_and(|params| !params.is_object())
    {
        return protocol_error(ErrorData::invalid_request("Invalid request", None));
    }
    if let Err(error) = validate_protocol(headers, &message["params"], method) {
        return protocol_error(error);
    }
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

fn validate_protocol(headers: &HeaderMap, params: &Value, method: &str) -> Result<(), ErrorData> {
    let mismatch = || ErrorData::header_mismatch("Invalid MCP request headers", None);
    let version = single_header(headers, VERSION).map_err(|()| mismatch())?;
    if version.is_some_and(|value| value != LEGACY && value != MODERN) {
        return Err(unsupported_version());
    }
    let meta = &params["_meta"];
    if method == "initialize" {
        if params["protocolVersion"] != LEGACY {
            return Err(unsupported_version());
        }
        if version == Some(MODERN) || meta.get(META_VERSION).is_some() {
            return Err(mismatch());
        }
        if !params["capabilities"].is_object()
            || !params["clientInfo"]["name"].is_string()
            || !params["clientInfo"]["version"].is_string()
        {
            return Err(ErrorData::invalid_params(
                "Invalid initialize parameters",
                None,
            ));
        }
        return Ok(());
    }
    if version == Some(LEGACY) && meta.get(META_VERSION).is_none() && method != "server/discover" {
        return Ok(());
    }
    if version != Some(MODERN)
        || meta[META_VERSION] != MODERN
        || single_header(headers, "mcp-method") != Ok(Some(method))
    {
        return Err(mismatch());
    }
    let name = single_header(headers, "mcp-name").map_err(|()| mismatch())?;
    let key = match method {
        "tools/call" | "prompts/get" => Some("name"),
        "resources/read" => Some("uri"),
        _ => None,
    };
    if let Some(key) = key
        && !matches!((name, params[key].as_str()), (Some(name), Some(expected)) if matches_name(name, expected))
    {
        return Err(mismatch());
    }
    if !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
        return Err(ErrorData::invalid_params(
            "Invalid client capabilities",
            None,
        ));
    }
    Ok(())
}

fn matches_name(header: &str, expected: &str) -> bool {
    if let Some(base64) = header
        .strip_prefix("=?base64?")
        .and_then(|value| value.strip_suffix("?="))
    {
        return BASE64
            .decode(base64.as_bytes())
            .is_ok_and(|value| value == expected.as_bytes());
    }
    header == expected
}

fn protocol_error(error: ErrorData) -> Response {
    // Request IDs and details may contain secrets in unauthenticated traffic.
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"jsonrpc": "2.0", "error": error})),
    )
        .into_response()
}

fn unsupported_version() -> ErrorData {
    ErrorData::new(
        ErrorCode::UNSUPPORTED_PROTOCOL_VERSION,
        "Unsupported protocol version",
        Some(json!({"supported": [MODERN, LEGACY]})),
    )
}
