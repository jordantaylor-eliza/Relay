use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
};

use axum::{
    Json,
    body::to_bytes,
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, Uri, header, uri::Authority},
    response::{IntoResponse, Response},
};
use relay_core::{Error, PodId, Relay};
use relay_storage::LocalDirStorage;
use serde::Deserialize;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::REQUEST_TIMEOUT;

pub(super) const PATH: &str = "/mcp/invite";

pub(super) struct InviteState {
    pub relay: Arc<Relay<LocalDirStorage>>,
    pub hosts: Vec<String>,
    pub exact_host: Option<String>,
    pub trusted_proxy: Option<IpAddr>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redemption {
    pod: PodId,
    id: Uuid,
    secret: Zeroizing<String>,
}

pub(super) async fn redeem(
    State(state): State<Arc<InviteState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    let invalid = || {
        (
            StatusCode::FORBIDDEN,
            "pod invite is invalid or unavailable",
        )
            .into_response()
    };
    let headers = request.headers();
    let mut hosts = headers.get_all(header::HOST).iter();
    let allowed = hosts
        .next()
        .and_then(|value| value.to_str().ok())
        .is_some_and(|host| {
            if let Some(exact) = &state.exact_host {
                return host == exact;
            }
            let Ok(host) = host.parse::<Authority>() else {
                return false;
            };
            state
                .hosts
                .iter()
                .any(|allowed| host_matches(&host, allowed))
        });
    if !allowed
        || hosts.next().is_some()
        || !path_only(request.uri())
        || headers.contains_key(header::ORIGIN)
        || headers.contains_key(header::AUTHORIZATION)
    {
        return invalid();
    }
    let source = peer.ip().to_canonical();
    let source = if state.trusted_proxy == Some(source) {
        let mut forwarded = headers.get_all("x-forwarded-for").iter();
        let Some(address) = forwarded
            .next()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<IpAddr>().ok())
        else {
            return invalid();
        };
        if forwarded.next().is_some() {
            return invalid();
        }
        address
    } else {
        source
    };
    let Ok(Ok(bytes)) =
        tokio::time::timeout(REQUEST_TIMEOUT, to_bytes(request.into_body(), 1024)).await
    else {
        return invalid();
    };
    let Ok(Redemption { pod, id, secret }) = serde_json::from_slice(&bytes) else {
        return invalid();
    };
    let result = tokio::task::spawn_blocking(move || {
        state.relay.redeem_pod_invite(&pod, source, &secret, id)
    })
    .await;
    match result {
        Ok(Ok(join)) => ([(header::CACHE_CONTROL, "no-store")], Json(join)).into_response(),
        Ok(Err(Error::PodInviteRateLimited)) => (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, "60")],
            "pod invite redemption is rate limited",
        )
            .into_response(),
        Ok(Err(Error::PodInviteInvalid | Error::PodNotFound)) => invalid(),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            "pod invite redemption unavailable",
        )
            .into_response(),
    }
}

fn path_only(uri: &Uri) -> bool {
    uri.authority().is_none() && uri.query().is_none()
}

fn host_matches(host: &Authority, allowed: &str) -> bool {
    if let Ok(allowed) = allowed.parse::<Authority>() {
        return host.host().eq_ignore_ascii_case(allowed.host())
            && allowed
                .port_u16()
                .is_none_or(|port| Some(port) == host.port_u16());
    }
    host.host()
        .trim_matches(['[', ']'])
        .eq_ignore_ascii_case(allowed)
}
