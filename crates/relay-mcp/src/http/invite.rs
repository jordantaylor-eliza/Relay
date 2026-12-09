use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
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
const SOURCE_WINDOW: Duration = Duration::from_secs(60);
const SOURCE_ATTEMPTS: u8 = 60;
const MAX_SOURCES: usize = 1024;

#[derive(Default)]
pub(super) struct SourceLimiter(HashMap<IpAddr, (Instant, u8)>);

impl SourceLimiter {
    fn admit(&mut self, source: IpAddr, now: Instant) -> bool {
        let source = match source.to_canonical() {
            IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & (u128::MAX << 64))),
            ipv4 => ipv4,
        };
        if self.0.len() == MAX_SOURCES && !self.0.contains_key(&source) {
            self.0
                .retain(|_, (start, _)| now.duration_since(*start) < SOURCE_WINDOW);
            if self.0.len() == MAX_SOURCES {
                return false;
            }
        }
        let (start, count) = self.0.entry(source).or_insert((now, 0));
        if now.duration_since(*start) >= SOURCE_WINDOW {
            (*start, *count) = (now, 0);
        }
        if *count == SOURCE_ATTEMPTS {
            return false;
        }
        *count += 1;
        true
    }
}

pub(super) struct InviteState {
    pub relay: Arc<Relay<LocalDirStorage>>,
    pub hosts: Vec<String>,
    pub exact_host: Option<String>,
    pub trusted_proxy: Option<IpAddr>,
    pub sources: Mutex<SourceLimiter>,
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
    // The public rate limit depends only on the source and runs before any pod storage access.
    match state
        .sources
        .lock()
        .map(|mut limiter| limiter.admit(source, Instant::now()))
    {
        Ok(true) => {}
        Ok(false) => {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "60")],
                "pod invite redemption is rate limited",
            )
                .into_response();
        }
        Err(_) => return unavailable(),
    }
    let result = tokio::task::spawn_blocking(move || {
        state.relay.redeem_pod_invite(&pod, source, &secret, id)
    })
    .await;
    match result {
        Ok(Ok(join)) => ([(header::CACHE_CONTROL, "no-store")], Json(join)).into_response(),
        Ok(Err(Error::PodInviteInvalid | Error::PodNotFound)) => invalid(),
        _ => unavailable(),
    }
}

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "pod invite redemption unavailable",
    )
        .into_response()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_source_limiter_shares_ipv6_prefix_budget() {
        let mut limiter = SourceLimiter::default();
        let now = Instant::now();
        let first = "2001:db8:0:1::a".parse().unwrap();
        let second = "2001:db8:0:1:ffff::b".parse().unwrap();
        let other = "2001:db8:0:2::a".parse().unwrap();
        for _ in 1..SOURCE_ATTEMPTS {
            assert!(limiter.admit(first, now));
        }
        assert!(limiter.admit(second, now));
        assert!(!limiter.admit(second, now));
        assert!(limiter.admit(other, now));
        assert!(limiter.admit(second, now + SOURCE_WINDOW));
    }

    #[test]
    fn invite_source_limiter_keeps_its_state_bounded() {
        let mut limiter = SourceLimiter::default();
        let now = Instant::now();
        let source = |last: usize| IpAddr::from((last as u32).to_be_bytes());
        for index in 0..MAX_SOURCES {
            assert!(limiter.admit(source(index), now));
        }
        assert!(!limiter.admit(source(MAX_SOURCES), now));
        for _ in 1..SOURCE_ATTEMPTS {
            assert!(limiter.admit(source(0), now));
        }
        assert!(!limiter.admit(source(0), now));
        assert!(limiter.admit(source(MAX_SOURCES), now + SOURCE_WINDOW));
        assert_eq!(limiter.0.len(), 1);
    }
}
