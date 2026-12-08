pub mod actions;
mod credentials;
pub mod transport;
pub mod views;

#[cfg(test)]
mod credential_tests;

use actions::{WriteRequest, write_request};
use credentials::{Credentials, MacKeychain};
use reqwest::Url;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tauri::{Builder, Runtime, State, WebviewWindowBuilder, webview::NewWindowResponse};
use tokio::sync::Mutex;
use transport::{ConnectionError, Endpoint, PodList, RelayClient};
use uuid::Uuid;
use views::{InboxItem, PodId, Roster, ThreadCursor, ThreadMessage};
use zeroize::Zeroizing;

struct Connection {
    credentials: Credentials<MacKeychain>,
    session: Option<Session>,
}

struct Session {
    id: Uuid,
    endpoint: Endpoint,
    client: RelayClient,
    listing: PodList,
}

impl Connection {
    async fn call<T>(
        &mut self,
        operation: impl AsyncFnOnce(&mut Session) -> Result<T, ConnectionError>,
    ) -> Result<T, ConnectionError> {
        let session = self.session.as_mut().ok_or(ConnectionError::Disconnected)?;
        let result = operation(session).await;
        if matches!(result, Err(ConnectionError::Authentication)) {
            self.session = None;
        }
        result
    }

    async fn write<T: DeserializeOwned>(
        &mut self,
        request: Value,
        operation: impl AsyncFnOnce(&RelayClient, T) -> Result<(), ConnectionError>,
    ) -> Result<(), ConnectionError> {
        let WriteRequest { session_id, input } = write_request(request)?;
        self.call(async |session| {
            if session.id != session_id {
                return Err(ConnectionError::Disconnected);
            }
            operation(&session.client, input).await
        })
        .await
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ConnectionStatus {
    Disconnected {
        endpoint: Option<Endpoint>,
    },
    #[serde(rename_all = "camelCase")]
    Connected {
        session_id: Uuid,
        endpoint: Endpoint,
        listing: PodList,
    },
}

impl Session {
    fn status(&self) -> ConnectionStatus {
        ConnectionStatus::Connected {
            session_id: self.id,
            endpoint: self.endpoint.clone(),
            listing: self.listing.clone(),
        }
    }
}

#[tauri::command]
fn open_update_page() -> Result<(), &'static str> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg("https://github.com/jordantaylor-eliza/Relay/releases")
        .status()
        .map_err(|_| "could not open release page")?;
    if status.success() {
        Ok(())
    } else {
        Err("could not open release page")
    }
}

#[tauri::command]
async fn connect(
    state: State<'_, Mutex<Connection>>,
    endpoint: String,
    token: Option<String>,
) -> Result<ConnectionStatus, ConnectionError> {
    let token = token.map(|value| Zeroizing::new(value.into_bytes()));
    let mut state = state.lock().await;
    state.session = None;
    let endpoint = Endpoint::parse(&endpoint)?;
    let supplied = token.is_some();
    let token = state.credentials.resolve(&endpoint, token)?;
    let client = RelayClient::new(endpoint.clone(), &token)?;
    client.initialize().await?;
    let listing = client.list_pods().await?;
    if supplied {
        state.credentials.save(&endpoint, &token)?;
    }
    let session = Session {
        id: Uuid::new_v4(),
        endpoint,
        client,
        listing,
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
    Ok(ConnectionStatus::Disconnected {
        endpoint: state.credentials.saved_endpoint()?,
    })
}

#[tauri::command]
async fn disconnect(state: State<'_, Mutex<Connection>>) -> Result<(), ConnectionError> {
    state.lock().await.session = None;
    Ok(())
}

#[tauri::command]
async fn forget_connection(state: State<'_, Mutex<Connection>>) -> Result<(), ConnectionError> {
    let mut state = state.lock().await;
    state.session = None;
    state.credentials.forget()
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
async fn read_inbox(
    state: State<'_, Mutex<Connection>>,
    pod: PodId,
) -> Result<Vec<InboxItem>, ConnectionError> {
    state
        .lock()
        .await
        .call(async |session| session.client.read_inbox(&pod).await)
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

pub fn navigation_allowed(url: &Url, dev_url: Option<&Url>) -> bool {
    matches!(
        url.as_str(),
        "tauri://localhost/" | "tauri://localhost/index.html"
    ) || dev_url == Some(url)
}

pub fn configure<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .manage(Mutex::new(Connection {
            credentials: Credentials(MacKeychain),
            session: None,
        }))
        .invoke_handler(tauri::generate_handler![
            connect,
            connection_status,
            disconnect,
            forget_connection,
            list_pods,
            read_pod,
            read_thread,
            read_inbox,
            open_update_page,
            send,
            reply,
            steer,
            grant_worker,
            revoke_worker
        ])
        .setup(|app| {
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
            session: Some(Session {
                id: Uuid::new_v4(),
                endpoint,
                client,
                listing: PodList {
                    actor: "replacement".parse().unwrap(),
                    pods: vec![],
                },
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
