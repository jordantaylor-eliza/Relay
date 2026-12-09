use std::collections::HashMap;

use zeroize::Zeroizing;

use crate::{
    connections::{ConnectionStatus, Connections, Keychain, Profile, Token},
    credentials::resolve,
    pin::Pin,
    transport::{ConnectionError, Endpoint},
};

const TOKEN: &[u8] = &[b'a'; 64];
const REPLACEMENT: &[u8] = &[b'b'; 64];

#[derive(Default)]
struct FakeKeychain(HashMap<Endpoint, (Option<String>, Token)>);

impl Keychain for FakeKeychain {
    fn profiles(&self) -> Result<Vec<Profile>, ConnectionError> {
        self.0
            .iter()
            .map(|(endpoint, (name, _))| Profile::new(endpoint.clone(), name.as_deref()))
            .collect()
    }

    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError> {
        Ok(self.0.get(endpoint).map(|(_, token)| token.clone()))
    }

    fn set(&mut self, profile: &Profile, token: &Token, _: bool) -> Result<(), ConnectionError> {
        self.0.insert(
            profile.endpoint.clone(),
            (Some(profile.name.clone()), token.clone()),
        );
        Ok(())
    }

    fn delete(&mut self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        self.0.remove(endpoint);
        Ok(())
    }
}

// Tickets 15 AC 2 and 33 AC 1, unit.
#[test]
fn connection_profiles_isolate_and_migrate_keychain_items() {
    let original = Endpoint::parse("https://RELAY.test:443/mcp").unwrap();
    let same = Endpoint::parse("https://relay.test/mcp").unwrap();
    let different_path = Endpoint::parse("https://relay.test/other").unwrap();
    let different_port = Endpoint::parse("https://relay.test:8443/mcp").unwrap();
    let mut keychain = FakeKeychain(HashMap::from([(
        original,
        (None, Zeroizing::new(TOKEN.to_vec())),
    )]));

    assert_eq!(
        resolve(&keychain, &same, None, None).unwrap().0.as_slice(),
        TOKEN
    );
    for endpoint in [&different_path, &different_port] {
        assert_eq!(
            resolve(&keychain, endpoint, None, None).err(),
            Some(ConnectionError::TokenRequired)
        );
    }

    let profile = Profile::new(different_path.clone(), Some("Customer B")).unwrap();
    keychain
        .set(&profile, &Zeroizing::new(REPLACEMENT.to_vec()), true)
        .unwrap();
    assert_eq!(
        resolve(&keychain, &same, None, None).unwrap().0.as_slice(),
        TOKEN
    );
    assert_eq!(
        resolve(&keychain, &different_path, None, None)
            .unwrap()
            .0
            .as_slice(),
        REPLACEMENT
    );
    let rejected = resolve(
        &keychain,
        &different_path,
        Some(Zeroizing::new(vec![b'a'; 65])),
        None,
    )
    .err()
    .unwrap();
    assert_eq!(serde_json::to_value(rejected).unwrap(), "invalidToken");

    let restored = Connections::new(keychain);
    let status = serde_json::to_value(restored.status().unwrap()).unwrap();
    assert_eq!(
        status,
        serde_json::json!([
            {"kind": "disconnected", "endpoint": "https://relay.test/mcp", "name": "relay.test"},
            {"kind": "disconnected", "endpoint": "https://relay.test/other", "name": "Customer B"}
        ])
    );
    restored.disconnect(&same);
    assert_eq!(restored.status().unwrap().len(), 2);
    restored.forget(&same).unwrap();
    restored.forget(&same).unwrap();
    let profiles = restored.status().unwrap();
    assert!(
        matches!(&profiles[..], [ConnectionStatus::Disconnected { profile, .. }] if profile.endpoint == different_path)
    );

    let restored = Connections::new(FakeKeychain(HashMap::from([(
        same.clone(),
        (Some("Bad\ncomment".into()), Zeroizing::new(TOKEN.to_vec())),
    )])));
    restored.forget(&same).unwrap();
    assert!(restored.status().unwrap().is_empty());
}

// Tickets 33 AC 1 and 35 AC 3, unit.
#[test]
fn connection_profiles_restore_only_their_own_pin() {
    let a = Endpoint::parse("https://relay.test/mcp").unwrap();
    let b = Endpoint::parse("https://other.test/mcp").unwrap();
    let pin = Pin::parse(&"ab".repeat(64)).unwrap();
    let mut stored = Zeroizing::new(TOKEN.to_vec());
    stored.extend_from_slice(pin.hex().as_bytes());
    let keychain = FakeKeychain(HashMap::from([
        (a.clone(), (None, stored)),
        (b.clone(), (None, Zeroizing::new(REPLACEMENT.to_vec()))),
    ]));
    assert_eq!(
        resolve(&keychain, &a, None, None).unwrap().1.unwrap().hex(),
        pin.hex()
    );
    assert!(resolve(&keychain, &b, None, None).unwrap().1.is_none());
}

// Ticket 33, unit.
#[tokio::test]
async fn reconnect_requires_bearer_when_pin_changes() {
    let endpoint = Endpoint::parse("https://relay.test/mcp").unwrap();
    let new_pin = Pin::parse(&"cd".repeat(64)).unwrap();
    for saved_pin in [None, Some(Pin::parse(&"ab".repeat(64)).unwrap())] {
        let mut stored = Zeroizing::new(TOKEN.to_vec());
        if let Some(pin) = saved_pin {
            stored.extend_from_slice(pin.hex().as_bytes());
        }
        let connections = Connections::new(FakeKeychain(HashMap::from([(
            endpoint.clone(),
            (None, stored),
        )])));

        let result = connections
            .connect(endpoint.clone(), None, None, Some(new_pin), |_, _, _| {
                Err(ConnectionError::Protocol)
            })
            .await;
        assert_eq!(result.err(), Some(ConnectionError::TokenRequired));
    }
}
