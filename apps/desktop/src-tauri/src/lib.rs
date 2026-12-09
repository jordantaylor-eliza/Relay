pub mod actions;
pub mod connections;
mod credentials;
pub mod joins;
pub mod pin;
pub mod transport;
pub mod views;
pub mod workspace;

#[cfg(test)]
mod credential_tests;

use actions::{Claim, ClaimReceipt, WriteRequest, write_request};
use connections::{ConnectionStatus, Connections, Keychain, Profile, Session, Token};
use credentials::is_unsigned_build;
pub use credentials::{MacKeychain, OwnerStore};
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
use workspace::{ParentPod, Workspace};
use zeroize::Zeroizing;

struct Connection {
    networks: Connections<DesktopKeychain>,
    demo: Option<Demo>,
    workspace: Mutex<Workspace>,
}

enum DesktopKeychain {
    Saved(MacKeychain),
    Demo(Option<(Profile, Token)>),
}

impl Keychain for DesktopKeychain {
    fn profiles(&self) -> Result<Vec<Profile>, ConnectionError> {
        match self {
            Self::Saved(keychain) => keychain.profiles(),
            Self::Demo(item) => Ok(item.iter().map(|(profile, _)| profile.clone()).collect()),
        }
    }

    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError> {
        match self {
            Self::Saved(keychain) => keychain.get(endpoint),
            Self::Demo(item) => Ok(item
                .as_ref()
                .filter(|(profile, _)| &profile.endpoint == endpoint)
                .map(|(_, token)| token.clone())),
        }
    }

    fn set(&mut self, profile: &Profile, token: &Token, new: bool) -> Result<(), ConnectionError> {
        match self {
            Self::Saved(keychain) => keychain.set(profile, token, new),
            Self::Demo(item) => {
                *item = Some((profile.clone(), token.clone()));
                Ok(())
            }
        }
    }

    fn delete(&mut self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        match self {
            Self::Saved(keychain) => keychain.delete(endpoint),
            Self::Demo(item) => {
                if item
                    .as_ref()
                    .is_some_and(|(profile, _)| &profile.endpoint == endpoint)
                {
                    *item = None;
                }
                Ok(())
            }
        }
    }
}

const DEMO_ENDPOINT: &str = "https://127.0.0.1:18444/mcp";

struct Demo {
    tls: rustls::ClientConfig,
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
            return Ok(Some(Self { tls }));
        }
        Ok(None)
    }
}

impl Connection {
    async fn managed_session(
        &self,
        workspace: &mut Workspace,
        id: Uuid,
        rotate: bool,
    ) -> Result<ConnectionStatus, ConnectionError> {
        workspace.lock()?;
        let (endpoint, _) = workspace.saved()?.ok_or(ConnectionError::Workspace)?;
        self.networks.disconnect(&endpoint);
        workspace.stop().await;
        verify_relay_bundle().await?;
        let token = match MacKeychain.owner(&endpoint, workspace)? {
            Some(token) => token,
            None if workspace.needs_owner()? => {
                let store = MacKeychain.probe_owner_access()?;
                MacKeychain.create_owner(&endpoint, store)?
            }
            None => return Err(ConnectionError::OwnerKeychain),
        };
        let managed = workspace.start(&token, rotate).await?;
        self.networks.install_managed(id, managed)
    }

    async fn call<T>(
        &self,
        id: Uuid,
        operation: impl AsyncFnOnce(&Session) -> Result<T, ConnectionError>,
    ) -> Result<T, ConnectionError> {
        if !self.networks.is_managed(id) {
            return self.networks.call(id, operation).await;
        }
        let mut workspace = self.workspace.lock().await;
        if !self.networks.is_managed(id) {
            return Err(ConnectionError::Disconnected);
        }
        let result = self.networks.call(id, operation).await;
        if !self.networks.is_managed(id) {
            workspace.stop().await;
        }
        result
    }

    async fn write<T: DeserializeOwned>(
        &self,
        request: Value,
        operation: impl AsyncFnOnce(&RelayClient, T) -> Result<(), ConnectionError>,
    ) -> Result<(), ConnectionError> {
        let WriteRequest { session_id, input } = write_request(request)?;
        self.call(session_id, async |session| {
            operation(&session.client, input).await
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
    let target = if !bundle
        .join("Contents/_CodeSignature")
        .try_exists()
        .map_err(|_| error)?
        && is_unsigned_build().map_err(|_| error)?
    {
        // Unsigned previews have no bundle seal. The bundled Relay binary is signed separately.
        exe.with_file_name("relay")
    } else {
        bundle.to_path_buf()
    };
    let mut verify = tokio::process::Command::new("/usr/bin/codesign");
    verify
        .args(["--verify", "--strict", "--deep"])
        .arg(target)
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
    state: State<'_, Connection>,
    endpoint: String,
    token: Option<String>,
    name: Option<String>,
    spki_sha512: Option<String>,
) -> Result<ConnectionStatus, ConnectionError> {
    let token = token.map(|value| Zeroizing::new(value.into_bytes()));
    let endpoint = Endpoint::parse(&endpoint)?;
    let pin = spki_sha512.as_deref().map(Pin::parse).transpose()?;
    if state.demo.is_some() && (endpoint.as_str() != DEMO_ENDPOINT || pin.is_some()) {
        return Err(ConnectionError::InvalidEndpoint);
    }
    if state.demo.is_none() {
        let mut workspace = state.workspace.lock().await;
        if workspace
            .saved()?
            .is_some_and(|(managed, _)| managed == endpoint)
        {
            if token.is_some() || name.is_some() || pin.is_some() {
                return Err(ConnectionError::WorkspaceExists);
            }
            return state
                .managed_session(&mut workspace, Uuid::new_v4(), false)
                .await;
        }
    }
    state
        .networks
        .connect(endpoint, token, name, pin, |endpoint, token, pin| {
            match (&state.demo, pin) {
                (Some(demo), _) => RelayClient::with_tls(endpoint, token, demo.tls.clone()),
                (_, Some(pin)) => RelayClient::with_tls(endpoint, token, pin.tls()?),
                _ => RelayClient::new(endpoint, token),
            }
        })
        .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionOverview {
    networks: Vec<ConnectionStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    create_error: Option<ConnectionError>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owner_store: Option<OwnerStore>,
}

#[tauri::command]
async fn connection_status(
    state: State<'_, Connection>,
) -> Result<ConnectionOverview, ConnectionError> {
    let mut networks = state.networks.status()?;
    let (owner_store, create_error) = if state.demo.is_none() {
        let workspace = state.workspace.lock().await;
        if let Some((endpoint, ready)) = workspace.saved()? {
            networks.push(state.networks.managed_status(endpoint, ready)?);
        }
        if networks.is_empty() {
            match MacKeychain.probe_owner_access() {
                Ok(store) => (Some(store), None),
                Err(error) => (None, Some(error)),
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };
    Ok(ConnectionOverview {
        networks,
        create_error,
        owner_store,
    })
}

#[tauri::command]
async fn disconnect(state: State<'_, Connection>, endpoint: String) -> Result<(), ConnectionError> {
    let endpoint = Endpoint::parse(&endpoint)?;
    let mut workspace = state.workspace.lock().await;
    state.networks.disconnect(&endpoint);
    if state.demo.is_none()
        && workspace
            .saved()?
            .is_some_and(|(managed, _)| managed == endpoint)
    {
        workspace.stop().await;
    }
    Ok(())
}

#[tauri::command]
async fn forget_connection(
    state: State<'_, Connection>,
    endpoint: String,
) -> Result<(), ConnectionError> {
    let endpoint = Endpoint::parse(&endpoint)?;
    let workspace = state.workspace.lock().await;
    if state.demo.is_none()
        && workspace
            .saved()?
            .is_some_and(|(managed, _)| managed == endpoint)
    {
        return Err(ConnectionError::WorkspaceExists);
    }
    state.networks.forget(&endpoint)
}

#[tauri::command]
async fn create_workspace(
    state: State<'_, Connection>,
    name: String,
    purpose: String,
) -> Result<ConnectionStatus, ConnectionError> {
    let parent = ParentPod::new(name, purpose)?;
    let mut workspace = state.workspace.lock().await;
    if state.demo.is_some() || !state.networks.status()?.is_empty() {
        return Err(ConnectionError::WorkspaceExists);
    }
    let store = MacKeychain.probe_owner_access()?;
    verify_relay_bundle().await?;
    let managed = workspace
        .create_and_start(
            parent,
            |endpoint| MacKeychain.create_owner(endpoint, store),
            |endpoint| MacKeychain.delete_owner(endpoint),
        )
        .await?;
    state.networks.install_managed(Uuid::new_v4(), managed)
}

#[tauri::command]
async fn rotate_workspace_certificate(
    state: State<'_, Connection>,
    session_id: Uuid,
) -> Result<ConnectionStatus, ConnectionError> {
    let mut workspace = state.workspace.lock().await;
    if !state.networks.is_managed(session_id) {
        return Err(ConnectionError::Disconnected);
    }
    state
        .managed_session(&mut workspace, session_id, true)
        .await
}

#[tauri::command]
async fn provision_workspace_agent(
    state: State<'_, Connection>,
    session_id: Uuid,
    agent: Identifier,
    token: String,
) -> Result<ConnectionStatus, ConnectionError> {
    let token = Zeroizing::new(token.into_bytes());
    let mut workspace = state.workspace.lock().await;
    if !state.networks.is_managed(session_id) {
        return Err(ConnectionError::Disconnected);
    }
    workspace.provision(agent, &token)?;
    state
        .managed_session(&mut workspace, session_id, false)
        .await
}

#[tauri::command]
async fn remove_workspace(state: State<'_, Connection>) -> Result<(), ConnectionError> {
    let mut workspace = state.workspace.lock().await;
    workspace.lock()?;
    if let Some((endpoint, _)) = workspace.saved()? {
        state.networks.disconnect(&endpoint);
        workspace.stop().await;
        MacKeychain.delete_owner(&endpoint)?;
    }
    workspace.remove().await
}

#[tauri::command]
async fn list_pods(
    state: State<'_, Connection>,
    session_id: Uuid,
) -> Result<PodList, ConnectionError> {
    state.call(session_id, Session::list_pods).await
}

#[tauri::command]
async fn read_pod(
    state: State<'_, Connection>,
    session_id: Uuid,
    pod: PodId,
) -> Result<Roster, ConnectionError> {
    state
        .call(session_id, async |session| {
            session.client.read_pod(&pod).await
        })
        .await
}

#[tauri::command]
async fn read_thread(
    state: State<'_, Connection>,
    session_id: Uuid,
    pod: PodId,
    after: Option<ThreadCursor>,
) -> Result<Vec<ThreadMessage>, ConnectionError> {
    state
        .call(session_id, async |session| {
            session.client.read_thread(&pod, after).await
        })
        .await
}

#[tauri::command]
async fn send(state: State<'_, Connection>, request: Value) -> Result<(), ConnectionError> {
    state.write(request, RelayClient::send).await
}

#[tauri::command]
async fn reply(state: State<'_, Connection>, request: Value) -> Result<(), ConnectionError> {
    state.write(request, RelayClient::reply).await
}

#[tauri::command]
async fn steer(state: State<'_, Connection>, request: Value) -> Result<(), ConnectionError> {
    state.write(request, RelayClient::steer).await
}

#[tauri::command]
async fn handoff(state: State<'_, Connection>, request: Value) -> Result<(), ConnectionError> {
    state.write(request, RelayClient::handoff).await
}

#[tauri::command]
async fn claim(
    state: State<'_, Connection>,
    request: Value,
) -> Result<ClaimReceipt, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<Claim>(request)?;
    state
        .call(session_id, async |session| {
            session.client.claim(&session.actor, input).await
        })
        .await
}

#[tauri::command]
async fn grant_worker(state: State<'_, Connection>, request: Value) -> Result<(), ConnectionError> {
    state.write(request, RelayClient::grant_worker).await
}

#[tauri::command]
async fn revoke_worker(
    state: State<'_, Connection>,
    request: Value,
) -> Result<(), ConnectionError> {
    state.write(request, RelayClient::revoke_worker).await
}

#[tauri::command]
async fn list_join_requests(
    state: State<'_, Connection>,
    request: Value,
) -> Result<Vec<JoinRequest>, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<Option<PodId>>(request)?;
    state
        .call(session_id, async |session| {
            session
                .client
                .list_join_requests(&session.actor, input.as_ref())
                .await
        })
        .await
}

#[tauri::command]
async fn write_join_request(
    state: State<'_, Connection>,
    request: Value,
) -> Result<(), ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<JoinWrite>(request)?;
    state
        .call(session_id, async |session| {
            session
                .client
                .write_join_request(&session.actor, input)
                .await
        })
        .await
}

#[tauri::command]
async fn owner_pending_counts(
    state: State<'_, Connection>,
    request: Value,
) -> Result<ProjectCounts, ConnectionError> {
    let WriteRequest { session_id, .. } = write_request::<()>(request)?;
    state
        .call(session_id, async |session| {
            session.client.owner_pending_counts().await
        })
        .await
}

#[tauri::command]
async fn approve_project(
    state: State<'_, Connection>,
    request: Value,
) -> Result<Vec<ApprovalResult>, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<ProjectApproval>(request)?;
    state
        .call(session_id, async |session| {
            session.client.approve_project(&session.actor, input).await
        })
        .await
}

#[tauri::command]
async fn project_join_targets(
    state: State<'_, Connection>,
    request: Value,
) -> Result<Vec<PodId>, ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<PodId>(request)?;
    state
        .call(session_id, async |session| {
            session.client.project_join_targets(&input).await
        })
        .await
}

#[tauri::command]
async fn request_project_join(
    state: State<'_, Connection>,
    request: Value,
) -> Result<(), ConnectionError> {
    let WriteRequest { session_id, input } = write_request::<ProjectJoin>(request)?;
    state
        .call(session_id, async |session| {
            session
                .client
                .request_project_join(&session.actor, input)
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
            let demo = Demo::load(&args)?;
            let keychain = if demo.is_some() {
                DesktopKeychain::Demo(None)
            } else {
                DesktopKeychain::Saved(MacKeychain)
            };
            app.manage(Connection {
                networks: Connections::new(keychain),
                demo,
                workspace: Mutex::new(Workspace::new(app.path().app_local_data_dir()?, binary)),
            });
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
