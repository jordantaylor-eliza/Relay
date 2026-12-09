use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use serde::Serialize;
use uuid::Uuid;

use crate::{
    credentials::resolve,
    pin::Pin,
    transport::{ConnectionError, Endpoint, PodList, RelayClient},
    workspace::AgentSetup,
};

pub use crate::credentials::{Keychain, Profile, Token};

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConnectionStatus {
    #[serde(rename_all = "camelCase")]
    Disconnected {
        #[serde(flatten)]
        profile: Profile,
        #[serde(skip_serializing_if = "Option::is_none")]
        workspace_ready: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    Connected {
        #[serde(flatten)]
        profile: Profile,
        session_id: Uuid,
        listing: PodList,
        #[serde(skip_serializing_if = "Option::is_none")]
        setup: Option<AgentSetup>,
    },
}

pub struct Session {
    id: Uuid,
    profile: Profile,
    pub client: RelayClient,
    pub actor: relay_schema::Identifier,
    listing: Mutex<PodList>,
    setup: Option<AgentSetup>,
    calls: tokio::sync::Mutex<()>,
}

impl Session {
    fn status(&self) -> ConnectionStatus {
        ConnectionStatus::Connected {
            profile: self.profile.clone(),
            session_id: self.id,
            listing: self.listing.lock().unwrap().clone(),
            setup: self.setup.clone(),
        }
    }

    pub async fn list_pods(&self) -> Result<PodList, ConnectionError> {
        let listing = self.client.list_pods().await?;
        if listing.actor != self.actor {
            return Err(ConnectionError::Authentication);
        }
        *self.listing.lock().unwrap() = listing.clone();
        Ok(listing)
    }
}

enum Network {
    Connecting(Uuid),
    Connected(Arc<Session>),
}

struct State<K> {
    keychain: K,
    networks: HashMap<Endpoint, Network>,
}

pub struct Connections<K>(Mutex<State<K>>);

impl<K: Keychain> Connections<K> {
    pub fn new(keychain: K) -> Self {
        Self(Mutex::new(State {
            keychain,
            networks: HashMap::new(),
        }))
    }

    pub async fn connect(
        &self,
        endpoint: Endpoint,
        provided: Option<Token>,
        name: Option<String>,
        pin: Option<Pin>,
        make_client: impl FnOnce(Endpoint, &[u8], Option<Pin>) -> Result<RelayClient, ConnectionError>,
    ) -> Result<ConnectionStatus, ConnectionError> {
        let id = Uuid::new_v4();
        let new = name.is_some();
        let supplied = provided.is_some() || pin.is_some();
        let (profile, token, pin) = {
            let mut state = self.0.lock().unwrap();
            let saved = state
                .keychain
                .profiles()?
                .into_iter()
                .find(|profile| profile.endpoint == endpoint);
            let profile = match (saved, name) {
                (None, Some(name)) if supplied => Profile::new(endpoint.clone(), Some(&name))?,
                (Some(_), Some(_)) => return Err(ConnectionError::ProfileExists),
                (Some(profile), None) => profile,
                _ => return Err(ConnectionError::TokenRequired),
            };
            state.networks.remove(&endpoint);
            let (token, pin) = resolve(&state.keychain, &endpoint, provided, pin)?;
            state
                .networks
                .insert(endpoint.clone(), Network::Connecting(id));
            (profile, token, pin)
        };

        let authenticated = async {
            let client = make_client(endpoint.clone(), &token, pin)?;
            client.initialize().await?;
            let listing = client.list_pods().await?;
            Ok(Session {
                id,
                profile,
                client,
                actor: listing.actor.clone(),
                listing: Mutex::new(listing),
                setup: None,
                calls: tokio::sync::Mutex::new(()),
            })
        }
        .await;

        let mut state = self.0.lock().unwrap();
        if !matches!(state.networks.get(&endpoint), Some(Network::Connecting(current)) if *current == id)
        {
            return Err(ConnectionError::Disconnected);
        }
        state.networks.remove(&endpoint);
        let session = authenticated?;
        if supplied {
            let mut value = token;
            if let Some(pin) = pin {
                value.extend_from_slice(pin.hex().as_bytes());
            }
            state.keychain.set(&session.profile, &value, new)?;
        }
        let status = session.status();
        state
            .networks
            .insert(endpoint, Network::Connected(Arc::new(session)));
        Ok(status)
    }

    pub fn status(&self) -> Result<Vec<ConnectionStatus>, ConnectionError> {
        let state = self.0.lock().unwrap();
        let mut profiles = state.keychain.profiles()?;
        profiles.sort_by(|left, right| left.endpoint.as_str().cmp(right.endpoint.as_str()));
        Ok(profiles
            .into_iter()
            .map(|profile| match state.networks.get(&profile.endpoint) {
                Some(Network::Connected(session)) => session.status(),
                _ => ConnectionStatus::Disconnected {
                    profile,
                    workspace_ready: None,
                },
            })
            .collect())
    }

    pub(crate) fn managed_status(
        &self,
        endpoint: Endpoint,
        ready: bool,
    ) -> Result<ConnectionStatus, ConnectionError> {
        let state = self.0.lock().unwrap();
        Ok(match state.networks.get(&endpoint) {
            Some(Network::Connected(session)) if session.setup.is_some() => session.status(),
            _ => ConnectionStatus::Disconnected {
                profile: Profile::new(endpoint, None)?,
                workspace_ready: Some(ready),
            },
        })
    }

    pub(crate) fn install_managed(
        &self,
        id: Uuid,
        (client, listing, setup): (RelayClient, PodList, AgentSetup),
    ) -> Result<ConnectionStatus, ConnectionError> {
        let endpoint = setup.endpoint.clone();
        let session = Arc::new(Session {
            id,
            profile: Profile::new(endpoint.clone(), None)?,
            client,
            actor: listing.actor.clone(),
            listing: Mutex::new(listing),
            setup: Some(setup),
            calls: tokio::sync::Mutex::new(()),
        });
        let status = session.status();
        self.0
            .lock()
            .unwrap()
            .networks
            .insert(endpoint, Network::Connected(session));
        Ok(status)
    }

    pub(crate) fn is_managed(&self, id: Uuid) -> bool {
        self.0.lock().unwrap().networks.values().any(|network|
            matches!(network, Network::Connected(session) if session.id == id && session.setup.is_some()))
    }

    pub fn disconnect(&self, endpoint: &Endpoint) {
        self.0.lock().unwrap().networks.remove(endpoint);
    }

    pub fn forget(&self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        let mut state = self.0.lock().unwrap();
        state.networks.remove(endpoint);
        state.keychain.delete(endpoint)
    }

    pub async fn call<T>(
        &self,
        id: Uuid,
        operation: impl AsyncFnOnce(&Session) -> Result<T, ConnectionError>,
    ) -> Result<T, ConnectionError> {
        let session = self
            .0
            .lock()
            .unwrap()
            .networks
            .values()
            .find_map(|network| match network {
                Network::Connected(session) if session.id == id => Some(Arc::clone(session)),
                _ => None,
            })
            .ok_or(ConnectionError::Disconnected)?;

        let _call = session.calls.lock().await;
        let endpoint = &session.profile.endpoint;
        let is_current = |state: &State<K>| matches!(state.networks.get(endpoint), Some(Network::Connected(current)) if current.id == id);
        if !is_current(&self.0.lock().unwrap()) {
            return Err(ConnectionError::Disconnected);
        }
        let result =
            if session.setup.as_ref().is_some_and(|setup| {
                setup.expires <= time::OffsetDateTime::now_utc().unix_timestamp()
            }) {
                Err(ConnectionError::Disconnected)
            } else {
                operation(&session).await
            };
        let mut state = self.0.lock().unwrap();
        if !is_current(&state) {
            return Err(ConnectionError::Disconnected);
        }
        if matches!(
            result,
            Err(ConnectionError::Authentication | ConnectionError::Disconnected)
        ) {
            state.networks.remove(endpoint);
        }
        result
    }
}

// Ticket 17 AC 3, unit.
#[cfg(test)]
#[tokio::test]
async fn stale_write_cannot_use_replacement_credentials() {
    use crate::{Connection, DesktopKeychain, actions::WorkerTarget};

    let endpoint = Endpoint::parse("https://relay.test/mcp").unwrap();
    let actor: relay_schema::Identifier = "replacement".parse().unwrap();
    let client = RelayClient::new(endpoint.clone(), &[b'a'; 64]).unwrap();
    let session = Arc::new(Session {
        id: Uuid::new_v4(),
        profile: Profile::new(endpoint.clone(), None).unwrap(),
        client,
        actor: actor.clone(),
        listing: Mutex::new(PodList {
            actor,
            pods: vec![],
        }),
        setup: None,
        calls: tokio::sync::Mutex::new(()),
    });
    let connection = Connection {
        networks: Connections::new(DesktopKeychain::Demo(None)),
        demo: None,
        workspace: tokio::sync::Mutex::new(crate::workspace::Workspace::new(
            "unused".into(),
            "unused".into(),
        )),
    };
    connection
        .networks
        .0
        .lock()
        .unwrap()
        .networks
        .insert(endpoint, Network::Connected(session));
    let request = serde_json::json!({
        "sessionId": Uuid::new_v4(),
        "input": {"pod": "project/child", "agent": "worker"}
    });
    assert_eq!(
        connection
            .write(request, async |_, _: WorkerTarget| {
                panic!("stale write used the replacement session")
            })
            .await,
        Err(ConnectionError::Disconnected)
    );
    assert_eq!(connection.networks.0.lock().unwrap().networks.len(), 1);
}
