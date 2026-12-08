use std::{sync::Arc, time::Duration};

use relay_schema::Identifier;
use reqwest::{
    Client, StatusCode, Url,
    header::{self, HeaderValue},
};
use rustls::{ClientConfig, ConfigBuilder, WantsVerifier, crypto::aws_lc_rs::default_provider};
use rustls_platform_verifier::BuilderVerifierExt;
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::{Value, json};
use zeroize::Zeroizing;

const PROTOCOL: &str = "2025-11-25";
const REQUIRED_TOOL: &str = "pod_list";
const MAX_ENDPOINT_BYTES: usize = 2048;
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionError {
    InvalidEndpoint,
    TokenRequired,
    InvalidToken,
    Keychain,
    Authentication,
    Unreachable,
    Protocol,
    MissingTool,
    RequestTooLarge,
    ResponseTooLarge,
    Disconnected,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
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
    #[serde(deserialize_with = "pod_id")]
    pub id: String,
    pub role: PodRole,
    pub purpose: Option<String>,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "lowercase")]
pub enum PodRole {
    Owner,
    Worker,
}

fn pod_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let id = String::deserialize(deserializer)?;
    let (parent, child) = id
        .split_once('/')
        .map_or((id.as_str(), None), |(parent, child)| (parent, Some(child)));
    if parent.parse::<Identifier>().is_err()
        || child.is_some_and(|part| part.parse::<Identifier>().is_err())
    {
        return Err(de::Error::custom("invalid pod ID"));
    }
    Ok(id)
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

impl RelayClient {
    pub fn new(endpoint: Endpoint, token: &[u8]) -> Result<Self, ConnectionError> {
        let tls = tls_builder()?
            .with_platform_verifier()
            .map_err(|_| ConnectionError::Protocol)?
            .with_no_client_auth();
        Self::with_tls(endpoint, token, tls)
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
        let http = Client::builder()
            .tls_backend_preconfigured(tls)
            .https_only(true)
            .http1_only()
            .http1_max_headers(64)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| ConnectionError::Protocol)?;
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
        for id in 2..10 {
            let result = self.rpc(id, "tools/list", params).await?;
            let tools = result["tools"]
                .as_array()
                .ok_or(ConnectionError::Protocol)?;
            if tools.iter().any(|tool| tool["name"] == REQUIRED_TOOL) {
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
        let result = self
            .rpc(
                10,
                "tools/call",
                json!({
                    "name": REQUIRED_TOOL, "arguments": {}
                }),
            )
            .await?;
        if result["isError"] != false {
            return Err(ConnectionError::Protocol);
        }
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
        let listing: PodList = serde_json::from_str(text).map_err(|_| ConnectionError::Protocol)?;
        if listing.pods.windows(2).any(|pair| pair[0].id >= pair[1].id) {
            return Err(ConnectionError::Protocol);
        }
        Ok(listing)
    }

    async fn rpc(&self, id: u64, method: &str, params: Value) -> Result<Value, ConnectionError> {
        self.post(
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
            Some(id),
        )
        .await
    }

    async fn post(&self, message: Value, id: Option<u64>) -> Result<Value, ConnectionError> {
        let body = serde_json::to_vec(&message).map_err(|_| ConnectionError::Protocol)?;
        if body.len() > MAX_REQUEST_BYTES {
            return Err(ConnectionError::RequestTooLarge);
        }
        let mut response = self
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

        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        if response.headers().contains_key("mcp-session-id")
            || !content_type
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(ConnectionError::Protocol);
        }
        if response
            .content_length()
            .is_some_and(|size| size > MAX_RESPONSE_BYTES as u64)
        {
            return Err(ConnectionError::ResponseTooLarge);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ConnectionError::Unreachable)?
        {
            if chunk.len() > MAX_RESPONSE_BYTES - bytes.len() {
                return Err(ConnectionError::ResponseTooLarge);
            }
            bytes.extend_from_slice(&chunk);
        }
        let mut envelope: Value =
            serde_json::from_slice(&bytes).map_err(|_| ConnectionError::Protocol)?;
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
