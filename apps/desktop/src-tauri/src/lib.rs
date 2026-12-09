pub mod actions;
mod credentials;
pub mod joins;
pub mod pin;
pub mod transport;
pub mod views;
pub mod workspace;

#[cfg(test)]
mod credential_tests;

use actions::{Claim, ClaimReceipt, WriteRequest, write_request};
use credentials::{Credentials, MacKeychain, Token};
use joins::{ApprovalResult, JoinRequest, JoinWrite, ProjectApproval, ProjectCounts, ProjectJoin};
use pin::Pin;
use relay_schema::Identifier;
use reqwest::Url;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tauri::{Builder, Manager, Runtime, State, WebviewWindowBuilder, webview::NewWindowResponse};
use tokio::sync::Mutex;
use transport::{ConnectionError, Endpoint, PodList, RelayClient};
use uuid::Uuid;
use views::{PodId, Roster, ThreadCursor, ThreadMessage};
use workspace::{AgentSetup, ParentPod, Workspace};
use zeroize::Zeroizing;

struct Connection {
    credentials: Credentials<MacKeychain>,
    demo: Option<Demo>,
    workspace: Workspace,
    session: Option<Session>,
}

const DEMO_ENDPOINT: &str = "https://127.0.0.1:18444/mcp";

struct Demo {
    tls: rustls::ClientConfig,
    token: Option<Token>,
}

impl Demo {
    fn load(args: &[std::ffi::OsString]) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        if tauri::is_dev()
            && let [flag, path] = args
            && flag == "--demo-ca"
        {
            use rustls::pki_types::{CertificateDer, pem::PemObject};

            let mut roots = rustls::RootCertStore::empty();
            roots.add(CertificateDer::from_pem_file(path)?)?;
            let tls = transport::tls_builder()
                .map_err(|_| std::io::Error::other("could not configure demo TLS"))?
                .with_root_certificates(roots)
                .with_no_client_auth();
            return Ok(Some(Self { tls, token: None }));
        }
        Ok(None)
    }
}

struct Session {
    id: Uuid,
    endpoint: Endpoint,
    client: RelayClient,
    listing: PodList,
    setup: Option<AgentSetup>,
}

impl Connection {
    async fn managed_session(&mut self, rotate: bool) -> Result<ConnectionStatus, ConnectionError> {
        self.workspace.lock()?;
        let id = self
            .session
            .take()
            .filter(|session| session.setup.is_some())
            .map_or_else(Uuid::new_v4, |session| session.id);
        self.workspace.stop().await;
        let (endpoint, _) = self.workspace.saved()?.ok_or(ConnectionError::Workspace)?;
        verify_relay_bundle().await?;
        let token = match self.credentials.0.owner(&endpoint)? {
            Some(token) => token,
            None if self.workspace.needs_owner()? => self.credentials.0.create_owner(&endpoint)?,
            None => return Err(ConnectionError::OwnerKeychain),
        };
        let managed = self.workspace.start(&token, rotate).await?;
        Ok(self.remember_managed(id, managed))
    }

    fn remember_managed(
        &mut self,
        id: Uuid,
        (client, listing, setup): (RelayClient, PodList, AgentSetup),
    ) -> ConnectionStatus {
        let session = Session {
            id,
            endpoint: setup.endpoint.clone(),
            client,
            listing,
            setup: Some(setup),
        };
        let status = session.status();
        self.session = Some(session);
        status
    }

    fn require_workspace_session(&self, id: Uuid) -> Result<(), ConnectionError> {
        match &self.session {
            Some(session) if session.id == id && session.setup.is_some() => Ok(()),
            _ => Err(ConnectionError::Disconnected),
        }
    }

    async fn call<T>(
        &mut self,
        operation: impl AsyncFnOnce(&mut Session) -> Result<T, ConnectionError>,
    ) -> Result<T, ConnectionError> {
        let session = self.session.as_mut().ok_or(ConnectionError::Disconnected)?;
        if session
            .setup
            .as_ref()
            .is_some_and(|setup| setup.expires <= time::OffsetDateTime::now_utc().unix_timestamp())
        {
            self.session = None;
            self.workspace.stop().await;
            return Err(ConnectionError::Disconnected);
        }
        let result = operation(session).await;
        if matches!(result, Err(ConnectionError::Authentication)) {
            self.session = None;
            self.workspace.stop().await;
        }
        result
    }

    async fn write<T: DeserializeOwned>(
        &mut self,
        request: Value,
        operation: impl AsyncFnOnce(&RelayClient, T) -> Result<(), ConnectionError>,
    ) -> Result<(), ConnectionError> {
        let WriteRequest { session_id, input } = write_request(request)?;
        self.call_session(session_id, async |session| {
            operation(&session.client, input).await
        })
        .await
    }

    async fn call_session<T>(
        &mut self,
        session_id: Uuid,
        operation: impl AsyncFnOnce(&mut Session) -> Result<T, ConnectionError>,
    ) -> Result<T, ConnectionError> {
        self.call(async |session| {
            if session.id != session_id {
                return Err(ConnectionError::Disconnected);
            }
            operation(session).await
        })
        .await
    }
}

async fn verify_relay_bundle() -> Result<(), ConnectionError> {
    if tauri::is_dev() {
        return Ok(());
    }
    let error = ConnectionError::WorkspaceSignature;
    let exe = std::env::current_exe().map_err(|_| error)?;
    let bundle = exe
        .ancestors()
        .nth(3)
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .ok_or(error)?;
    let mut verify = tokio::process::Command::new("/usr/bin/codesign");
    verify
        .args(["--verify", "--strict", "--deep"])
        .arg(bundle)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    if !tokio::time::timeout(std::time::Duration::from_secs(10), verify.status())
        .await
        .map_err(|_| error)?
        .map_err(|_| error)?
        .success()
    {
        return Err(error);
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ConnectionStatus {
    #[serde(rename_all = "camelCase")]
    Disconnected {
        endpoint: Option<Endpoint>,
        #[serde(skip_serializing_if = "Option::is_none")]
        workspace_ready: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        create_error: Option<ConnectionError>,
    },
    #[serde(rename_all = "camelCase")]
    Connected {
        session_id: Uuid,
        endpoint: Endpoint,
        listing: PodList,
        #[serde(skip_serializing_if = "Option::is_none")]
        setup: Option<AgentSetup>,
    },
}

impl Session {
    fn status(&self) -> ConnectionStatus {
        ConnectionStatus::Connected {
            session_id: self.id,
            endpoint: self.endpoint.clone(),
            listing: self.listing.clone(),
            setup: self.setup.clone(),
        }
    }
}

#[tauri::command]
fn open_update_page() -> Result<(), &'static str> {
    open_page("https://github.com/jordantaylor-eliza/Relay/releases")
}

#[tauri::command]
fn open_agent_setup() -> Result<(), &'static str> {
    open_page(
        "https://github.com/jordantaylor-eliza/Relay/blob/main/docs/agents.md#cloud-agents-over-https",
    )
}

fn open_page(url: &str) -> Result<(), &'static str> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .map_err(|_| "could not open page")?;
    if status.success() {
        Ok(())
    } else {
        Err("could not open page")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct InviteInput {
    endpoint: String,
    spki_sha512: Option<String>,
    pod: PodId,
    id: Uuid,
    secret: Zeroizing<String>,
}

#[tauri::command]
async fn redeem_invite(input: Value) -> Result<JoinRequest, ConnectionError> {
    let input: InviteInput =
        serde_json::from_value(input).map_err(|_| ConnectionError::InvalidInvite)?;
    transport::redeem_invite(
        Endpoint::parse(&input.endpoint)?,
        input.spki_sha512.as_deref().map(Pin::parse).transpose()?,
        input.pod,
        input.id,
        &input.secret,
    )
    .await
}

#[tauri::command]
async fn connect(
    state: State<'_, Mutex<Connection>>,
    endpoint: String,
    token: Option<String>,
    spki_sha512: Option<String>,
) -> Result<ConnectionStatus, ConnectionError> {
    let token = token.map(|value| Zeroizing::new(value.into_bytes()));
    let mut state = state.lock().await;
    state.session = None;
    let endpoint = Endpoint::parse(&endpoint)?;
    let pin = spki_sha512.as_deref().map(Pin::parse).transpose()?;
    if state.demo.is_none()
        && let Some((managed, _)) = state.workspace.saved()?
    {
        if endpoint != managed || token.is_some() || pin.is_some() {
            return Err(ConnectionError::WorkspaceExists);
        }
        return state.managed_session(false).await;
    }
    let supplied = token.is_some() || pin.is_some();
    let (client, token, pin) = if let Some(demo) = &state.demo {
        if endpoint.as_str() != DEMO_ENDPOINT {
            return Err(ConnectionError::InvalidEndpoint);
        }
        let token = token
            .or_else(|| demo.token.clone())
            .ok_or(ConnectionError::TokenRequired)?;
        let client = RelayClient::with_tls(endpoint.clone(), &token, demo.tls.clone())?;
        (client, token, None)
    } else {
        let (token, pin) = state.credentials.resolve(&endpoint, token, pin)?;
        let client = match pin {
            Some(pin) => RelayClient::with_tls(endpoint.clone(), &token, pin.tls()?)?,
            None => RelayClient::new(endpoint.clone(), &token)?,
        };
        (client, token, pin)
    };
    client.initialize().await?;
    let listing = client.list_pods().await?;
    if supplied {
        if let Some(demo) = &mut state.demo {
            demo.token = Some(token);
        } else {
            state.credentials.save(&endpoint, &token, pin)?;
        }
    }
    let session = Session {
        id: Uuid::new_v4(),
        endpoint,
        client,
        listing,
        setup: None,
    };
    let status = session.status();
    state.session = Some(session);
    Ok(status)
}

#[tauri::command]
async fn connection_status(
    state: State<'_, Mutex<Connection>>,
) -> Result<ConnectionStatus, ConnectionError> {
    let state = state.lock().await;
    if let Some(session) = &state.session {
        return Ok(session.status());
    }
    if state.demo.is_none()
        && let Some((endpoint, ready)) = state.workspace.saved()?
    {
        return Ok(ConnectionStatus::Disconnected {
            endpoint: Some(endpoint),
            workspace_ready: Some(ready),
            create_error: None,
        });
    }
    let endpoint = match &state.demo {
        Some(demo) if demo.token.is_some() => Some(Endpoint::parse(DEMO_ENDPOINT)?),
        Some(_) => None,
        None => state.credentials.saved_endpoint()?,
    };
    let create_error = if endpoint.is_none() && state.demo.is_none() {
        state.credentials.0.probe_owner_access().err()
    } else {
        None
    };
    Ok(ConnectionStatus::Disconnected {
        endpoint,
        workspace_ready: None,
        create_error,
    })
}

#[tauri::command]
async fn disconnect(state: State<'_, Mutex<Connection>>) -> Result<(), ConnectionError> {
    let mut state = state.lock().await;
    state.session = None;
    state.workspace.stop().await;
    Ok(())
}

#[tauri::command]
async fn forget_connection(state: State<'_, Mutex<Connection>>) -> Result<(), ConnectionError> {
    let mut state = state.lock().await;
    state.session = None;
    if let Some(demo) = &mut state.demo {
        demo.token = None;
        Ok(())
    } else {
        if state.workspace.saved()?.is_some() {
            return Err(ConnectionError::WorkspaceExists);
        }
        state.credentials.forget()
    }
}

#[tauri::command]
async fn create_workspace(
    state: State<'_, Mutex<Connection>>,
    name: String,
    purpose: String,
) -> Result<ConnectionStatus, ConnectionError> {
    let parent = ParentPod::new(name, purpose)?;
    let state = &mut *state.lock().await;
    if state.demo.is_some()
        || state.session.is_some()
        || state.credentials.saved_endpoint()?.is_some()
    {
        return Err(ConnectionError::WorkspaceExists);
    }
    let keychain = &state.credentials.0;
    keychain.probe_owner_access()?;
    verify_relay_bundle().await?;
    let managed = state
        .workspace
        .create_and_start(
            parent,
            |endpoint| keychain.create_owner(endpoint),
            |endpoint| keychain.delete_owner(endpoint),
        )
        .await?;
    Ok(state.remember_managed(Uuid::new_v4(), managed))
}

#[tauri::command]
async fn rotate_workspace_certificate(
    state: State<'_, Mutex<Connection>>,
    session_id: Uuid,
) -> Result<ConnectionStatus, ConnectionError> {
    let mut state = state.lock().await;
    state.require_workspace_session(session_id)?;
    state.managed_session(true).await
}

#[tauri::command]
async fn provision_workspace_agent(
    state: State<'_, Mutex<Connection>>,
    session_id: Uuid,
    agent: Identifier,
    token: String,
) -> Result<ConnectionStatus, ConnectionError> {
    let token = Zeroizing::new(token.into_bytes());
    let mut state = state.lock().await;
    state.require_workspace_session(session_id)?;
    state.workspace.provision(agent, &token)?;
    state.managed_session(false).await
}

#[tauri::command]
async fn remove_workspace(state: State<'_, Mutex<Connection>>) -> Result<(), ConnectionError> {
    let mut state = state.lock().await;
    state.workspace.lock()?;
    if let Some((endpoint, _)) = state.workspace.saved()? {
        state.session = None;
        state.workspace.stop().await;
        state.credentials.0.delete_owner(&endpoint)?;
    }
    state.workspace.remove().await
}

#[tauri::command]
async fn list_pods(state: State<'_, Mutex<Connection>>) -> Result<PodList, ConnectionError> {
    state
        .lock()
        .await
        .call(async |session| {
            let listing = session.client.list_pods().await?;
            if listing.actor != session.listing.actor {
                return Err(ConnectionError::Authentication);
            }
            session.listing = listing.clone();
            Ok(listing)
        })
        .await
}

#[tauri::command]
async fn read_pod(
    state: State<'_, Mutex<Connection>>,
    pod: PodId,
) -> Result<Roster, ConnectionError> {
    state
        .lock()
        .await
        .call(async |session| session.client.read_pod(&pod).await)
        .await
}

#[tauri::command]
async fn read_thread(
    state: State<'_, Mutex<Connection>>,
    pod: PodId,
    after: Option<ThreadCursor>,
) -> Result<Vec<ThreadMessage>, ConnectionError> {
    state
        .lock()
        .await
        .call(async |session| session.client.read_thread(&pod, after).await)
        .await
}

#[tauri::command]
async fn send(state: State<'_, Mutex<Connection>>, request: Value) -> Result<(), ConnectionError> {
    state.lock().await.write(request, RelayClient::send).await
}

#[tauri::command]
async fn reply(state: State<'_, Mutex<Connection>>, request: Value) -> Result<(), ConnectionError> {
    state.lock().await.write(request, RelayClient::reply).await
}

#[tauri::command]
async fn steer(state: State<'_, Mutex<Connection>>, request: Value) -> Result<(), ConnectionError> {
    state.lock().await.write(request, RelayClient::steer).await
}

#[tauri::command]
async fn handoff(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<(), ConnectionError> {
    state
        .lock()
        .await
        .write(request, RelayClient::handoff)
        .await
}

#[tauri::command]
async fn claim(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<ClaimReceipt, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<Claim>(request)?;
    state
        .lock()
        .await
        .call_session(session_id, async |session| {
            session.client.claim(&session.listing.actor, input).await
        })
        .await
}

#[tauri::command]
async fn grant_worker(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<(), ConnectionError> {
    state
        .lock()
        .await
        .write(request, RelayClient::grant_worker)
        .await
}

#[tauri::command]
async fn revoke_worker(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<(), ConnectionError> {
    state
        .lock()
        .await
        .write(request, RelayClient::revoke_worker)
        .await
}

#[tauri::command]
async fn list_join_requests(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<Vec<JoinRequest>, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<Option<PodId>>(request)?;
    state
        .lock()
        .await
        .call_session(session_id, async |session| {
            session
                .client
                .list_join_requests(&session.listing.actor, input.as_ref())
                .await
        })
        .await
}

#[tauri::command]
async fn write_join_request(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<(), ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<JoinWrite>(request)?;
    state
        .lock()
        .await
        .call_session(session_id, async |session| {
            session
                .client
                .write_join_request(&session.listing.actor, input)
                .await
        })
        .await
}

#[tauri::command]
async fn owner_pending_counts(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<ProjectCounts, ConnectionError> {
    let WriteRequest { session_id, .. } = write_request::<()>(request)?;
    state
        .lock()
        .await
        .call_session(session_id, async |session| {
            session.client.owner_pending_counts().await
        })
        .await
}

#[tauri::command]
async fn approve_project(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<Vec<ApprovalResult>, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<ProjectApproval>(request)?;
    state
        .lock()
        .await
        .call_session(session_id, async |session| {
            session
                .client
                .approve_project(&session.listing.actor, input)
                .await
        })
        .await
}

#[tauri::command]
async fn project_join_targets(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<Vec<PodId>, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<PodId>(request)?;
    state
        .lock()
        .await
        .call_session(session_id, async |session| {
            session.client.project_join_targets(&input).await
        })
        .await
}

#[tauri::command]
async fn request_project_join(
    state: State<'_, Mutex<Connection>>,
    request: Value,
) -> Result<(), ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<ProjectJoin>(request)?;
    state
        .lock()
        .await
        .call_session(session_id, async |session| {
            session
                .client
                .request_project_join(&session.listing.actor, input)
                .await
        })
        .await
}

pub fn navigation_allowed(url: &Url, dev_url: Option<&Url>) -> bool {
    matches!(
        url.as_str(),
        "tauri://localhost/" | "tauri://localhost/index.html"
    ) || dev_url == Some(url)
}

pub fn configure<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .invoke_handler(tauri::generate_handler![
            connect,
            connection_status,
            owner_pending_counts,
            approve_project,
            project_join_targets,
            request_project_join,
            disconnect,
            forget_connection,
            list_pods,
            read_pod,
            read_thread,
            open_update_page,
            open_agent_setup,
            create_workspace,
            rotate_workspace_certificate,
            provision_workspace_agent,
            remove_workspace,
            send,
            reply,
            steer,
            handoff,
            claim,
            grant_worker,
            revoke_worker,
            list_join_requests,
            write_join_request,
            redeem_invite
        ])
        .setup(|app| {
            let args: Vec<_> = std::env::args_os().skip(1).collect();
            let binary = if tauri::is_dev() {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/debug/relay")
            } else {
                std::env::current_exe()?.with_file_name("relay")
            };
            app.manage(Mutex::new(Connection {
                credentials: Credentials(MacKeychain),
                demo: Demo::load(&args)?,
                session: None,
                workspace: Workspace::new(app.path().app_local_data_dir()?, binary),
            }));
            let dev_url = if tauri::is_dev() {
                app.config().build.dev_url.clone()
            } else {
                None
            };
            WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?
                .on_navigation(move |url| navigation_allowed(url, dev_url.as_ref()))
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
}

// Ticket 34 AC 2, unit
#[cfg(all(test, not(dev)))]
#[test]
fn packaged_app_ignores_demo_ca_argument() {
    let args = ["--demo-ca".into(), "missing-demo-ca.pem".into()];
    assert!(Demo::load(&args).unwrap().is_none());
}

#[cfg(test)]
mod action_tests {
    use super::*;
    use crate::actions::WorkerTarget;

    // Ticket 17 AC 3, unit
    #[tokio::test]
    async fn stale_write_cannot_use_replacement_credentials() {
        let endpoint = Endpoint::parse("https://relay.test/mcp").unwrap();
        let client = RelayClient::new(endpoint.clone(), &[b'a'; 64]).unwrap();
        let mut connection = Connection {
            credentials: Credentials(MacKeychain),
            demo: None,
            workspace: Workspace::new("unused".into(), "unused".into()),
            session: Some(Session {
                id: Uuid::new_v4(),
                endpoint,
                client,
                listing: PodList {
                    actor: "replacement".parse().unwrap(),
                    pods: vec![],
                },
                setup: None,
            }),
        };
        let request = serde_json::json!({
            "sessionId": Uuid::new_v4(),
            "input": {"pod": "project/child", "agent": "worker"}
        });
        let error = connection
            .write(request, async |_, _: WorkerTarget| {
                panic!("stale write used the new session")
            })
            .await;
        assert_eq!(error, Err(ConnectionError::Disconnected));
        assert!(connection.session.is_some());
    }
}
