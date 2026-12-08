mod credentials;
pub mod transport;

#[cfg(test)]
mod credential_tests;

use credentials::{Credentials, MacKeychain};
use reqwest::Url;
use serde::Serialize;
use tauri::{Builder, Runtime, State, WebviewWindowBuilder, webview::NewWindowResponse};
use tokio::sync::Mutex;
use transport::{ConnectionError, Endpoint, PodList, RelayClient};
use zeroize::Zeroizing;

struct Connection {
    credentials: Credentials<MacKeychain>,
    session: Option<Session>,
}

struct Session {
    endpoint: Endpoint,
    client: RelayClient,
    listing: PodList,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ConnectionStatus {
    Disconnected {
        endpoint: Option<Endpoint>,
    },
    Connected {
        endpoint: Endpoint,
        listing: PodList,
    },
}

impl Session {
    fn status(&self) -> ConnectionStatus {
        ConnectionStatus::Connected {
            endpoint: self.endpoint.clone(),
            listing: self.listing.clone(),
        }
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
    let mut state = state.lock().await;
    let mut session = state.session.take().ok_or(ConnectionError::Disconnected)?;
    let listing = session.client.list_pods().await?;
    if listing.actor != session.listing.actor {
        return Err(ConnectionError::Authentication);
    }
    session.listing = listing.clone();
    state.session = Some(session);
    Ok(listing)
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
            list_pods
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
