use std::collections::HashMap;

use zeroize::Zeroizing;

use crate::{
    credentials::{Credentials, Keychain, Token},
    transport::{ConnectionError, Endpoint},
};

const TOKEN: &str = "19e7bdbb19b678b42e99bb97a2ebf2e76c56179deadaf00f28a6b58546daed72";
const REPLACEMENT: &str = "65ab5b22dfcceaed444b10941562a235c3434e3c9352386132c0a8f2acf19be4";

#[derive(Default)]
struct FakeKeychain {
    items: HashMap<String, Vec<u8>>,
}

impl Keychain for FakeKeychain {
    fn saved_endpoint(&self) -> Result<Option<Endpoint>, ConnectionError> {
        self.items
            .keys()
            .next()
            .map(|key| Endpoint::parse(key))
            .transpose()
    }

    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError> {
        Ok(self
            .items
            .get(endpoint.as_str())
            .cloned()
            .map(Zeroizing::new))
    }

    fn set(&mut self, endpoint: &Endpoint, token: &Token) -> Result<(), ConnectionError> {
        self.items.insert(endpoint.as_str().into(), token.to_vec());
        Ok(())
    }

    fn delete(&mut self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        self.items.remove(endpoint.as_str());
        Ok(())
    }
}

// Ticket 15 AC 2, unit
#[test]
fn connection_credentials_are_scoped_and_redacted() {
    let mut credentials = Credentials(FakeKeychain::default());
    let original = Endpoint::parse("https://RELAY.test:443/mcp").unwrap();
    let same = Endpoint::parse("https://relay.test/mcp").unwrap();
    let different_path = Endpoint::parse("https://relay.test/other").unwrap();
    let different_port = Endpoint::parse("https://relay.test:8443/mcp").unwrap();
    let provided = || Some(Zeroizing::new(TOKEN.as_bytes().to_vec()));

    assert_eq!(
        credentials.resolve(&original, None, None).err(),
        Some(ConnectionError::TokenRequired)
    );
    let token = credentials.resolve(&original, provided(), None).unwrap().0;
    assert!(credentials.saved_endpoint().unwrap().is_none());
    credentials.save(&original, &token, None).unwrap();
    assert_eq!(
        credentials.resolve(&same, None, None).unwrap().0.as_slice(),
        TOKEN.as_bytes()
    );
    for endpoint in [&different_path, &different_port] {
        assert_eq!(
            credentials.resolve(endpoint, None, None).err(),
            Some(ConnectionError::TokenRequired)
        );
    }
    let replacement = Zeroizing::new(REPLACEMENT.as_bytes().to_vec());
    credentials
        .save(&different_path, &replacement, None)
        .unwrap();
    assert_eq!(
        credentials.resolve(&original, None, None).err(),
        Some(ConnectionError::TokenRequired)
    );
    assert!(!credentials.0.items.contains_key(original.as_str()));
    assert_eq!(
        credentials
            .resolve(&different_path, None, None)
            .unwrap()
            .0
            .as_slice(),
        REPLACEMENT.as_bytes()
    );
    let rejected = credentials
        .resolve(
            &different_path,
            Some(Zeroizing::new(format!("{TOKEN}\r\n").into_bytes())),
            None,
        )
        .err()
        .unwrap();
    assert_eq!(rejected, ConnectionError::InvalidToken);
    assert_eq!(
        serde_json::to_string(&rejected).unwrap(),
        "\"invalidToken\""
    );
    assert!(!format!("{rejected:?}").contains(TOKEN));

    credentials.forget().unwrap();
    credentials.forget().unwrap();
    assert!(credentials.0.items.is_empty());
    assert_eq!(
        credentials.resolve(&different_path, None, None).err(),
        Some(ConnectionError::TokenRequired)
    );
}
