use std::{sync::Arc, time::Duration};

use relay_schema::{Identifier, Message};
use reqwest::{
    Client, StatusCode, Url,
    header::{self, HeaderValue},
};
use rustls::{
    CertificateError, ClientConfig, ConfigBuilder, DigitallySignedStruct, Error, SignatureScheme,
    WantsVerifier,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::aws_lc_rs::default_provider,
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use rustls_platform_verifier::Verifier;
use security_framework::certificate::SecCertificate;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{
    joins::JoinRequest,
    pin::Pin,
    views::{PodId, Roster, ThreadCursor, ThreadMessage},
};
use uuid::Uuid;

const PROTOCOL: &str = "2025-11-25";
const REQUIRED_TOOLS: &[&str] = &[
    "pod_list",
    "pod_show",
    "thread",
    "send",
    "reply",
    "steer",
    "handoff",
    "claim",
    "pod_grant",
    "pod_revoke",
    "pod_join_list",
    "pod_join_approve_project",
    "pod_join_request",
    "pod_join_withdraw",
    "pod_join_approve",
    "pod_join_deny",
];
const MAX_ENDPOINT_BYTES: usize = 2048;
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionError {
    InvalidEndpoint,
    InvalidProfileName,
    ProfileExists,
    TokenRequired,
    InvalidToken,
    InvalidPin,
    InvalidInvite,
    InviteRateLimited,
    Keychain,
    OwnerKeychain,
    Workspace,
    WorkspaceSignature,
    InvalidWorkspace,
    WorkspaceExists,
    AgentCredentialConflict,
    Authentication,
    Unreachable,
    Protocol,
    MissingTool,
    RequestTooLarge,
    ResponseTooLarge,
    Disconnected,
    AccessDenied,
    ProjectAccessDenied,
    ProjectChildUnavailable,
    InvalidWrite,
    RecipientsChanged,
    EmptyBroadcast,
    OwnerFixed,
    UnknownWorker,
    RevokedWorker,
    JoinConflict,
    JoinPending,
    JoinIneligible,
    ClaimUnavailable,
}

#[derive(Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Endpoint(String);

impl Endpoint {
    pub fn parse(input: &str) -> Result<Self, ConnectionError> {
        let input = input.trim();
        let invalid = ConnectionError::InvalidEndpoint;
        if input.len() > MAX_ENDPOINT_BYTES
            || input.contains('\\')
            || input.chars().any(char::is_control)
        {
            return Err(invalid);
        }
        let (_, rest) = input.split_once("://").ok_or(invalid)?;
        let authority = rest.split(['/', '?', '#']).next().ok_or(invalid)?;
        if authority.is_empty() || authority.contains('@') {
            return Err(invalid);
        }
        let url = Url::parse(input).map_err(|_| invalid)?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.as_str().len() > MAX_ENDPOINT_BYTES
        {
            return Err(invalid);
        }
        Ok(Self(url.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Deserialize, Serialize, Clone)]
pub struct PodList {
    pub actor: Identifier,
    pub pods: Vec<PodSummary>,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct PodSummary {
    pub id: PodId,
    pub role: PodRole,
    pub purpose: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::views::message_head"
    )]
    pub head: Option<ThreadCursor>,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum PodRole {
    Owner,
    Worker,
}

pub struct RelayClient {
    endpoint: Endpoint,
    authorization: HeaderValue,
    http: Client,
}

pub fn tls_builder() -> Result<ConfigBuilder<ClientConfig, WantsVerifier>, ConnectionError> {
    ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| ConnectionError::Protocol)
}

#[derive(Debug)]
struct WithoutDemo(Arc<dyn ServerCertVerifier>);

impl ServerCertVerifier for WithoutDemo {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let verified = self.0.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        )?;
        let cert = SecCertificate::from_der(end_entity)
            .map_err(|_| Error::InvalidCertificate(CertificateError::BadEncoding))?;
        let issuer = cert.issuer();
        // Older launchers put the Dev CA in the login Keychain with SSL trust.
        if issuer.ends_with(b"\x0c\x14Relay Desktop Dev CA")
            || issuer.ends_with(b"\x0c\x15Relay Desktop Demo CA")
        {
            return Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ));
        }
        Ok(verified)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.0.verify_tls12_signature(message, cert, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.0.verify_tls13_signature(message, cert, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

fn platform_tls() -> Result<ClientConfig, ConnectionError> {
    let builder = tls_builder()?;
    let verifier =
        Verifier::new(builder.crypto_provider().clone()).map_err(|_| ConnectionError::Protocol)?;
    Ok(builder
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(WithoutDemo(Arc::new(verifier))))
        .with_no_client_auth())
}

fn https_client(tls: ClientConfig) -> Result<Client, ConnectionError> {
    Client::builder()
        .tls_backend_preconfigured(tls)
        .https_only(true)
        .http1_only()
        .http1_max_headers(64)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|_| ConnectionError::Protocol)
}

pub async fn redeem_invite(
    endpoint: Endpoint,
    pin: Option<Pin>,
    pod: PodId,
    id: Uuid,
    secret: &str,
) -> Result<JoinRequest, ConnectionError> {
    if id.is_nil()
        || !secret.strip_prefix("relay-invite-").is_some_and(|hex| {
            hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
    {
        return Err(ConnectionError::InvalidInvite);
    }
    let mut url = Url::parse(endpoint.as_str()).map_err(|_| ConnectionError::InvalidEndpoint)?;
    let path = url.path().trim_end_matches('/');
    if !path.ends_with("/mcp") {
        return Err(ConnectionError::InvalidEndpoint);
    }
    url.set_path(&format!("{path}/invite"));
    let tls = match pin {
        Some(pin) => pin.tls()?,
        None => platform_tls()?,
    };
    let body = serde_json::to_vec(&json!({"pod":pod,"id":id,"secret":secret}))
        .map_err(|_| ConnectionError::Protocol)?;
    let response = https_client(tls)?
        .post(url)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|_| ConnectionError::Unreachable)?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::FORBIDDEN => return Err(ConnectionError::InvalidInvite),
        StatusCode::TOO_MANY_REQUESTS => return Err(ConnectionError::InviteRateLimited),
        _ => return Err(ConnectionError::Unreachable),
    }
    let join: JoinRequest = read_json(response, 4096).await?;
    if join.pod != pod || join.id != id {
        return Err(ConnectionError::Protocol);
    }
    Ok(join)
}

impl RelayClient {
    pub fn new(endpoint: Endpoint, token: &[u8]) -> Result<Self, ConnectionError> {
        Self::with_tls(endpoint, token, platform_tls()?)
    }

    pub fn with_tls(
        endpoint: Endpoint,
        token: &[u8],
        tls: ClientConfig,
    ) -> Result<Self, ConnectionError> {
        validate_token(token)?;
        let mut bearer = Zeroizing::new(Vec::with_capacity(7 + token.len()));
        bearer.extend_from_slice(b"Bearer ");
        bearer.extend_from_slice(token);
        let mut authorization =
            HeaderValue::from_bytes(&bearer).map_err(|_| ConnectionError::InvalidToken)?;
        authorization.set_sensitive(true);
        let http = https_client(tls)?;
        Ok(Self {
            endpoint,
            authorization,
            http,
        })
    }

    pub async fn initialize(&self) -> Result<(), ConnectionError> {
        tokio::time::timeout(Duration::from_secs(30), self.handshake())
            .await
            .map_err(|_| ConnectionError::Unreachable)?
    }

    async fn handshake(&self) -> Result<(), ConnectionError> {
        let init = self
            .rpc(
                1,
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL,
                    "capabilities": {},
                    "clientInfo": {"name": "relay-desktop", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
            .await?;
        if init["protocolVersion"] != PROTOCOL {
            return Err(ConnectionError::Protocol);
        }
        if !init["capabilities"]["tools"].is_object() {
            return Err(ConnectionError::MissingTool);
        }
        self.post(
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            None,
        )
        .await?;

        let mut params = json!({});
        let mut remaining = REQUIRED_TOOLS.to_vec();
        for id in 2..10 {
            let result = self.rpc(id, "tools/list", params).await?;
            let tools = result["tools"]
                .as_array()
                .ok_or(ConnectionError::Protocol)?;
            remaining.retain(|name| !tools.iter().any(|tool| tool["name"] == *name));
            if remaining.is_empty() {
                return Ok(());
            }
            match result.get("nextCursor") {
                None | Some(Value::Null) => return Err(ConnectionError::MissingTool),
                Some(Value::String(cursor)) => params = json!({"cursor": cursor}),
                _ => return Err(ConnectionError::Protocol),
            }
        }
        Err(ConnectionError::Protocol)
    }

    pub async fn list_pods(&self) -> Result<PodList, ConnectionError> {
        let listing: PodList = self.call_tool("pod_list", json!({})).await?;
        if listing.pods.windows(2).any(|pair| pair[0].id >= pair[1].id) {
            return Err(ConnectionError::Protocol);
        }
        Ok(listing)
    }

    pub async fn read_pod(&self, pod: &PodId) -> Result<Roster, ConnectionError> {
        let roster: Roster = self.call_tool("pod_show", json!({"pod": pod})).await?;
        if &roster.id != pod {
            return Err(ConnectionError::Protocol);
        }
        Ok(roster)
    }

    pub async fn read_thread(
        &self,
        pod: &PodId,
        after: Option<ThreadCursor>,
    ) -> Result<Vec<ThreadMessage>, ConnectionError> {
        let messages: Vec<Message> = self
            .call_tool("thread", thread_arguments(pod, after))
            .await?;
        if after.is_some_and(|cursor| messages.first().is_some_and(|m| m.seq <= cursor.0))
            || messages.windows(2).any(|pair| pair[0].seq >= pair[1].seq)
        {
            return Err(ConnectionError::Protocol);
        }
        Ok(messages.into_iter().map(ThreadMessage::from).collect())
    }

    pub(crate) async fn call_tool<T: DeserializeOwned>(
        &self,
        name: &str,
        arguments: Value,
    ) -> Result<T, ConnectionError> {
        let result = self
            .rpc(
                10,
                "tools/call",
                json!({"name": name, "arguments": arguments}),
            )
            .await?;
        decode_tool_result(result)
    }

    async fn rpc(&self, id: u64, method: &str, params: Value) -> Result<Value, ConnectionError> {
        self.post(
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
            Some(id),
        )
        .await
    }

    async fn post(&self, message: Value, id: Option<u64>) -> Result<Value, ConnectionError> {
        // A reviewed batch can contain 100 maximum-length pod IDs.
        let limit = if message["params"]["name"] == "pod_join_approve_project" {
            32 * 1024
        } else {
            MAX_REQUEST_BYTES
        };
        let body = serde_json::to_vec(&message).map_err(|_| ConnectionError::Protocol)?;
        if body.len() > limit {
            return Err(ConnectionError::RequestTooLarge);
        }
        let response = self
            .http
            .post(self.endpoint.as_str())
            .header(header::AUTHORIZATION, self.authorization.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL)
            .body(body)
            .send()
            .await
            .map_err(|_| ConnectionError::Unreachable)?;

        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err(ConnectionError::Authentication);
            }
            StatusCode::ACCEPTED
                if id.is_none() && !response.headers().contains_key("mcp-session-id") =>
            {
                return Ok(Value::Null);
            }
            StatusCode::OK if id.is_some() => {}
            _ => return Err(ConnectionError::Protocol),
        }

        if response.headers().contains_key("mcp-session-id") {
            return Err(ConnectionError::Protocol);
        }
        let mut envelope: Value = read_json(response, MAX_RESPONSE_BYTES).await?;
        if envelope["jsonrpc"] != "2.0"
            || envelope["id"].as_u64() != id
            || envelope.get("error").is_some()
        {
            return Err(ConnectionError::Protocol);
        }
        envelope
            .as_object_mut()
            .and_then(|object| object.remove("result"))
            .ok_or(ConnectionError::Protocol)
    }
}

async fn read_json<T: DeserializeOwned>(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<T, ConnectionError> {
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next());
    if !content_type.is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json")) {
        return Err(ConnectionError::Protocol);
    }
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(ConnectionError::ResponseTooLarge);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| ConnectionError::Unreachable)?
    {
        if chunk.len() > limit - bytes.len() {
            return Err(ConnectionError::ResponseTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| ConnectionError::Protocol)
}

fn decode_tool_result<T: DeserializeOwned>(result: Value) -> Result<T, ConnectionError> {
    let content = result["content"]
        .as_array()
        .ok_or(ConnectionError::Protocol)?;
    let [block] = content.as_slice() else {
        return Err(ConnectionError::Protocol);
    };
    if block["type"] != "text" {
        return Err(ConnectionError::Protocol);
    }
    let text = block["text"].as_str().ok_or(ConnectionError::Protocol)?;
    match result["isError"].as_bool() {
        Some(false) => serde_json::from_str(text).map_err(|_| ConnectionError::Protocol),
        Some(true) => Err(match text {
            "pod access denied" | "pod does not exist" => ConnectionError::AccessDenied,
            "pod recipients must be current members" => ConnectionError::RecipientsChanged,
            "broadcast requires at least one other current member" => {
                ConnectionError::EmptyBroadcast
            }
            "the pod owner is fixed" => ConnectionError::OwnerFixed,
            "unknown pod worker" => ConnectionError::UnknownWorker,
            "revoked worker IDs cannot be granted again" => ConnectionError::RevokedWorker,
            "pod join request conflicts with the current state"
            | "pod join request does not exist" => ConnectionError::JoinConflict,
            "agent is ineligible to request access to this pod" => ConnectionError::JoinIneligible,
            "inbox entry is already claimed" => ConnectionError::ClaimUnavailable,
            _ if text
                .strip_prefix("inbox message ")
                .and_then(|message| message.strip_suffix(" does not exist for this recipient"))
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()) =>
            {
                ConnectionError::ClaimUnavailable
            }
            _ if text
                .strip_prefix("a pod join request is already pending with ID ")
                .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()) =>
            {
                ConnectionError::JoinPending
            }
            _ => ConnectionError::Protocol,
        }),
        _ => Err(ConnectionError::Protocol),
    }
}

fn thread_arguments(pod: &PodId, after: Option<ThreadCursor>) -> Value {
    match after {
        Some(cursor) => json!({"pod": pod, "after": cursor.0}),
        None => json!({"pod": pod}),
    }
}

pub(crate) fn validate_token(token: &[u8]) -> Result<(), ConnectionError> {
    if token.len() == 64
        && token
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        Ok(())
    } else {
        Err(ConnectionError::InvalidToken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ticket 34 AC 2, unit
    #[test]
    fn ordinary_tls_denies_trusted_demo_issuers() {
        use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
        use rustls::{RootCertStore, client::WebPkiServerVerifier};

        for common_name in ["Relay Desktop Dev CA", "Relay Desktop Demo CA"] {
            let mut ca = CertificateParams::default();
            ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            ca.distinguished_name.push(DnType::CommonName, common_name);
            let key = KeyPair::generate().unwrap();
            let mut roots = RootCertStore::empty();
            roots
                .add(ca.self_signed(&key).unwrap().der().clone())
                .unwrap();
            let trusted = WebPkiServerVerifier::builder_with_provider(
                Arc::new(roots),
                Arc::new(default_provider()),
            )
            .build()
            .unwrap();
            let issuer = Issuer::new(ca, key);
            let leaf = CertificateParams::new(["localhost".to_owned()])
                .unwrap()
                .signed_by(&KeyPair::generate().unwrap(), &issuer)
                .unwrap();
            let error = WithoutDemo(trusted)
                .verify_server_cert(
                    leaf.der(),
                    &[],
                    &ServerName::try_from("localhost").unwrap(),
                    &[],
                    UnixTime::now(),
                )
                .unwrap_err();
            assert_eq!(
                error,
                Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)
            );
        }
    }

    // Ticket 17 AC 3, unit
    #[test]
    fn message_errors_omit_sensitive_content() {
        use crate::actions::{SendMessage, write_request};

        let tool_result = |text: &str| {
            json!({
                "isError": true, "content": [{"type":"text","text":text}]
            })
        };
        assert_eq!(
            decode_tool_result::<Message>(tool_result("pod access denied")),
            Err(ConnectionError::AccessDenied),
        );
        for server_text in [
            "could not access Relay storage",
            "pod access denied: secret message body",
            "failed with Authorization: Bearer secret credential",
        ] {
            let error = decode_tool_result::<Message>(tool_result(server_text)).unwrap_err();
            assert_eq!(serde_json::to_value(error).unwrap(), "protocol");
        }

        let invalid = write_request::<SendMessage>(json!({
            "sessionId":"297ce28a-269a-4d0d-9406-578856ec3f71",
            "input":{"pod":"project/child","id":"private input","to":["owner"],"body":"secret message body"}
        })).err().expect("invalid UUID");
        assert_eq!(serde_json::to_value(invalid).unwrap(), "invalidWrite");
    }

    // Ticket 16 AC 1, unit
    #[test]
    fn thread_cursor_round_trips_full_u64() {
        let pod = PodId::try_from("root/child".to_owned()).unwrap();
        for seq in [9_007_199_254_740_993, u64::MAX] {
            let wire = json!({
                "id": "ed2f7c1e-7c1e-4c53-a841-93365c514dd9",
                "thread": "child", "seq": seq, "timestamp": "2026-12-07T00:00:00Z",
                "from": "owner", "to": [], "content": {"type": "send", "body": "hello"}
            });
            let message = ThreadMessage::from(serde_json::from_value::<Message>(wire).unwrap());
            let ipc = serde_json::to_value(message).unwrap();
            assert_eq!(ipc["seq"], seq.to_string());
            let after = serde_json::from_value(ipc["seq"].clone()).unwrap();
            assert_eq!(
                thread_arguments(&pod, Some(after)),
                json!({"pod": "root/child", "after": seq})
            );
        }
        assert_eq!(thread_arguments(&pod, None), json!({"pod": "root/child"}));
        for invalid in [
            json!(9_007_199_254_740_993u64),
            json!("18446744073709551616"),
            json!("+1"),
        ] {
            assert!(serde_json::from_value::<ThreadCursor>(invalid).is_err());
        }
    }
}
