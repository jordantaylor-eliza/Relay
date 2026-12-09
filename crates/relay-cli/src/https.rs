use std::{
    error::Error as StdError,
    io::{self, BufRead, IsTerminal, Read, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};

use data_encoding::HEXLOWER_PERMISSIVE;
use relay_core::{PodId, PodJoinRequest};
use reqwest::{
    StatusCode, Url,
    blocking::Client,
    header::{self, HeaderValue},
};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, PeerMisbehaved, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{WebPkiSupportedAlgorithms, aws_lc_rs::default_provider, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use rustls_platform_verifier::BuilderVerifierExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha512};
use uuid::Uuid;
use x509_parser::parse_x509_certificate;
use zeroize::Zeroizing;

use crate::{Failure, args::SpkiPin, workspace::read_owned_file};

const PROTOCOL: &str = "2025-11-25";
const MAX_BODY: usize = 1024 * 1024;
const TOKEN_LEN: usize = 64;
const INVALID_PROTOCOL: &str = "invalid Relay Streamable HTTP response or MCP message";
const ENDPOINT_ERROR: &str = "could not reach or verify the Relay HTTPS endpoint";

pub(crate) fn join(
    endpoint: &str,
    pin: &SpkiPin,
    pod: &PodId,
    id: Uuid,
    invite: bool,
) -> Result<PodJoinRequest, Failure> {
    if id.is_nil() {
        return Err(Failure::usage("join requires a non-nil UUID"));
    }
    let mut client = Https::new(endpoint, pin)?;
    let token = read_credential(if invite { 77 } else { TOKEN_LEN })?;
    if invite {
        return client.redeem(pod, id, &token);
    }
    let authorization = bearer(&token)?;
    client.post(
        &authorization,
        &json!({
            "jsonrpc":"2.0", "id":1, "method":"initialize",
            "params":{"protocolVersion":PROTOCOL,"capabilities":{},
                "clientInfo":{"name":"relay-cli","version":env!("CARGO_PKG_VERSION")}}
        }),
    )?;
    if client.protocol.as_ref().and_then(|v| v.to_str().ok()) != Some(PROTOCOL) {
        return Err(protocol_error());
    }
    client.post(
        &authorization,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )?;
    let response = client
        .post(
            &authorization,
            &json!({
                "jsonrpc":"2.0","id":2,"method":"tools/call",
                "params":{"name":"pod_join_request","arguments":{"pod":pod,"id":id}}
            }),
        )?
        .ok_or_else(protocol_error)?;
    let result = &response["result"];
    if result["isError"] != false {
        return Err(Failure::operation("Relay rejected the pod join request"));
    }
    let content = result["content"].as_array().ok_or_else(protocol_error)?;
    let [item] = content.as_slice() else {
        return Err(protocol_error());
    };
    if item["type"] != "text" {
        return Err(protocol_error());
    }
    let request: PodJoinRequest =
        serde_json::from_str(item["text"].as_str().ok_or_else(protocol_error)?)
            .map_err(|_| protocol_error())?;
    if &request.pod != pod || request.id != id {
        return Err(protocol_error());
    }
    Ok(request)
}

pub(crate) fn bridge(endpoint: &str, pin: &SpkiPin, file: &Path) -> Result<(), Failure> {
    let mut client = Https::new(endpoint, pin)?;
    let token = Zeroizing::new(read_owned_file(file, TOKEN_LEN + 2, |mode| mode == 0o600)
        .map_err(|_| Failure::usage("--bearer-file must be a user-owned regular file at mode 0600 without symlinks or ACLs"))?);
    let authorization = bearer(&token)?;
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = stdin
            .by_ref()
            .take((MAX_BODY + 2) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|_| Failure::operation("could not read MCP stdin"))?;
        if count == 0 {
            return Ok(());
        }
        let line = line.strip_suffix(b"\n").unwrap_or(&line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.len() > MAX_BODY {
            return Err(Failure::operation("MCP request exceeds 1 MiB"));
        }
        let request = serde_json::from_slice(line).map_err(|_| protocol_error())?;
        let response = match client.post(&authorization, &request) {
            Ok(response) => response,
            Err(PostFailure::Recoverable(_)) => request.get("id").map(|id| {
                json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32000, "message": "Relay HTTPS POST failed"}})
            }),
            Err(error @ PostFailure::Fatal(_)) => return Err(error.into()),
        };
        if let Some(response) = response {
            let write_error = |_| Failure::operation("could not write MCP stdout");
            serde_json::to_writer(&mut stdout, &response)
                .map_err(|_| Failure::operation("could not write MCP stdout"))?;
            writeln!(stdout)
                .and_then(|()| stdout.flush())
                .map_err(write_error)?;
        }
    }
}

fn read_credential(max_len: usize) -> Result<Zeroizing<Vec<u8>>, Failure> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Err(Failure::usage(
            "supply the credential through redirected stdin",
        ));
    }
    let mut token = Zeroizing::new(Vec::new());
    stdin
        .lock()
        .take((max_len + 3) as u64)
        .read_until(b'\n', &mut token)
        .map_err(|_| Failure::usage("could not read credential from stdin"))?;
    Ok(token)
}

fn credential_line(input: &[u8]) -> &[u8] {
    input
        .strip_suffix(b"\r\n")
        .or_else(|| input.strip_suffix(b"\n"))
        .unwrap_or(input)
}

fn bearer(input: &[u8]) -> Result<HeaderValue, Failure> {
    let token = credential_line(input);
    if token.len() != TOKEN_LEN || !token.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Failure::usage(
            "bearer must contain 64 lowercase hexadecimal digits",
        ));
    }
    let mut bytes = Zeroizing::new(b"Bearer ".to_vec());
    bytes.extend_from_slice(token);
    let mut value =
        HeaderValue::from_bytes(&bytes).map_err(|_| Failure::usage("invalid bearer"))?;
    value.set_sensitive(true);
    Ok(value)
}

struct Https {
    endpoint: Url,
    http: Client,
    protocol: Option<HeaderValue>,
}

enum PostFailure {
    Recoverable(&'static str),
    Fatal(&'static str),
}

impl From<PostFailure> for Failure {
    fn from(error: PostFailure) -> Self {
        let (PostFailure::Recoverable(message) | PostFailure::Fatal(message)) = error;
        Self::operation(message)
    }
}

impl Https {
    fn new(input: &str, pin: &SpkiPin) -> Result<Self, Failure> {
        let endpoint = endpoint(input)?;
        let provider = Arc::new(default_provider());
        let tls = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| protocol_error())?;
        let tls = match pin.load()? {
            Some(digest) => {
                tls.dangerous()
                    .with_custom_certificate_verifier(Arc::new(PinnedLeaf {
                        digest,
                        signatures: provider.signature_verification_algorithms,
                    }))
            }
            None => tls.with_platform_verifier().map_err(|_| protocol_error())?,
        }
        .with_no_client_auth();
        let http = Client::builder()
            .tls_backend_preconfigured(tls)
            .https_only(true)
            .http1_only()
            .http1_max_headers(64)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| protocol_error())?;
        Ok(Self {
            endpoint,
            http,
            protocol: None,
        })
    }

    fn redeem(&self, pod: &PodId, id: Uuid, input: &[u8]) -> Result<PodJoinRequest, Failure> {
        let secret = std::str::from_utf8(credential_line(input))
            .ok()
            .filter(|value| relay_core::valid_pod_invite_secret(value))
            .ok_or_else(|| Failure::usage("invalid invite secret"))?;
        let mut url = self.endpoint.clone();
        let path = url.path().trim_end_matches('/');
        if !path.ends_with("/mcp") {
            return Err(Failure::usage("the invite endpoint must end in /mcp"));
        }
        url.set_path(&format!("{path}/invite"));
        let body = serde_json::to_vec(&json!({"pod":pod,"id":id,"secret":secret}))
            .map_err(|_| protocol_error())?;
        let response = self
            .http
            .post(url)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .map_err(|_| Failure::operation(ENDPOINT_ERROR))?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::FORBIDDEN => {
                return Err(Failure::operation(
                    "pod invite is invalid or unavailable. A temporary limit may apply. \
                     Retry after a minute before asking for a new invite.",
                ));
            }
            StatusCode::TOO_MANY_REQUESTS => {
                return Err(Failure::operation("pod invite redemption is rate limited"));
            }
            _ => return Err(Failure::operation("pod invite redemption unavailable")),
        }
        let mut bytes = Vec::new();
        response
            .take(4097)
            .read_to_end(&mut bytes)
            .map_err(|_| protocol_error())?;
        if bytes.len() > 4096 {
            return Err(protocol_error());
        }
        let request: PodJoinRequest =
            serde_json::from_slice(&bytes).map_err(|_| protocol_error())?;
        if &request.pod != pod || request.id != id {
            return Err(protocol_error());
        }
        Ok(request)
    }

    fn post(
        &mut self,
        authorization: &HeaderValue,
        message: &Value,
    ) -> Result<Option<Value>, PostFailure> {
        let invalid = || PostFailure::Recoverable(INVALID_PROTOCOL);
        let body = serde_json::to_vec(message).map_err(|_| PostFailure::Fatal(INVALID_PROTOCOL))?;
        if body.len() > MAX_BODY {
            return Err(PostFailure::Fatal("MCP request exceeds 1 MiB"));
        }
        let id = message.get("id");
        let mut request = self
            .http
            .post(self.endpoint.clone())
            .header(header::AUTHORIZATION, authorization.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream");
        if let Some(version) = &self.protocol {
            request = request.header("mcp-protocol-version", version);
        }
        let response = request.body(body).send().map_err(|error| {
            if is_peer_verification_error(&error) {
                PostFailure::Fatal(ENDPOINT_ERROR)
            } else {
                PostFailure::Recoverable(ENDPOINT_ERROR)
            }
        })?;
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err(PostFailure::Fatal("Relay HTTPS authentication failed"));
            }
            _ if response.headers().contains_key("mcp-session-id") => return Err(invalid()),
            StatusCode::ACCEPTED if id.is_none() => return Ok(None),
            StatusCode::OK if id.is_some() => {}
            status if status.is_redirection() => {
                return Err(PostFailure::Recoverable(
                    "Relay HTTPS redirects are refused",
                ));
            }
            _ => return Err(invalid()),
        }
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        if !content_type.is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
        {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        response
            .take((MAX_BODY + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid())?;
        if bytes.len() > MAX_BODY {
            return Err(PostFailure::Recoverable("MCP response exceeds 1 MiB"));
        }
        let response: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if response["jsonrpc"] != "2.0"
            || response.get("id") != id
            || response.get("method").is_some()
        {
            return Err(invalid());
        }
        match (response.get("result"), response.get("error")) {
            (Some(result), None) if result.is_object() => {
                if message["method"] == "initialize" {
                    let version = result["protocolVersion"].as_str().ok_or_else(invalid)?;
                    self.protocol = Some(HeaderValue::from_str(version).map_err(|_| invalid())?);
                }
            }
            (None, Some(error)) if error["message"].is_string() => {
                let code = error["code"].as_i64().ok_or_else(invalid)?;
                let diagnostic = match code {
                    -32700 => "Parse error",
                    -32600 => "Invalid Request",
                    -32601 => "Method not found",
                    -32602 => "Invalid params",
                    -32603 => "Internal error",
                    _ => "Relay MCP request failed",
                };
                return Ok(Some(json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": code, "message": diagnostic}})));
            }
            _ => return Err(invalid()),
        }
        Ok(Some(response))
    }
}

fn is_peer_verification_error(mut error: &(dyn StdError + 'static)) -> bool {
    loop {
        if matches!(
            error.downcast_ref::<Error>(),
            Some(
                Error::InvalidCertificate(_)
                    | Error::NoCertificatesPresented
                    | Error::PeerMisbehaved(
                        PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme
                    )
            )
        ) {
            return true;
        }
        // io::Error::source can skip the error it wraps.
        let Some(source) = error
            .downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
            .map(|cause| cause as &dyn StdError)
            .or_else(|| error.source())
        else {
            return false;
        };
        error = source;
    }
}

fn protocol_error() -> Failure {
    Failure::operation(INVALID_PROTOCOL)
}

fn endpoint(input: &str) -> Result<Url, Failure> {
    let invalid =
        || Failure::usage("endpoint must be an HTTPS URL without userinfo, query, or fragment");
    let input = input.trim();
    if input.len() > 2048 || input.contains('\\') || input.chars().any(char::is_control) {
        return Err(invalid());
    }
    let (_, rest) = input.split_once("://").ok_or_else(invalid)?;
    let authority = rest.split(['/', '?', '#']).next().ok_or_else(invalid)?;
    let url = Url::parse(input).map_err(|_| invalid())?;
    if authority.is_empty()
        || authority.contains('@')
        || url.scheme() != "https"
        || url.host_str().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.as_str().len() > 2048
    {
        return Err(invalid());
    }
    Ok(url)
}

impl SpkiPin {
    fn load(&self) -> Result<Option<[u8; 64]>, Failure> {
        let invalid_pin = || Failure::usage("SPKI pin must contain 128 hexadecimal digits");
        let file;
        let hex = if let Some(hex) = &self.spki_sha512 {
            hex
        } else if let Some(path) = &self.spki_sha512_file {
            file =
                read_owned_file(path, 130, |mode| mode & 0o7022 == 0).map_err(
                    |error| match error.kind() {
                        io::ErrorKind::InvalidData => invalid_pin(),
                        _ => Failure::usage("could not read a trusted SPKI pin file"),
                    },
                )?;
            std::str::from_utf8(&file).unwrap_or_default().trim()
        } else {
            return Ok(None);
        };
        let mut digest = [0; 64];
        if hex.len() != 2 * digest.len() {
            return Err(invalid_pin());
        }
        HEXLOWER_PERMISSIVE
            .decode_mut(hex.as_bytes(), &mut digest)
            .map_err(|_| invalid_pin())?;
        Ok(Some(digest))
    }
}

#[derive(Debug)]
struct PinnedLeaf {
    digest: [u8; 64],
    signatures: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedLeaf {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let bad_encoding = || Error::InvalidCertificate(CertificateError::BadEncoding);
        let cert = webpki::EndEntityCert::try_from(leaf).map_err(|_| bad_encoding())?;
        let spki = cert.subject_public_key_info();
        let digest: [u8; 64] = Sha512::digest(spki.as_ref()).into();
        if digest != self.digest {
            return Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ));
        }
        cert.verify_is_valid_for_subject_name(name)
            .map_err(|_| Error::InvalidCertificate(CertificateError::NotValidForName))?;
        let (_, decoded) = parse_x509_certificate(leaf.as_ref()).map_err(|_| bad_encoding())?;
        let now = i64::try_from(now.as_secs()).map_err(|_| bad_encoding())?;
        let validity = decoded.validity();
        if now < validity.not_before.timestamp() {
            return Err(Error::InvalidCertificate(CertificateError::NotValidYet));
        }
        if now > validity.not_after.timestamp() {
            return Err(Error::InvalidCertificate(CertificateError::Expired));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("Relay requires TLS 1.3".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, signature, &self.signatures)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.signatures.supported_schemes()
    }
}
