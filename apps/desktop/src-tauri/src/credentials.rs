use security_framework::{
    item::{ItemClass, ItemSearchOptions},
    passwords::{delete_generic_password, get_generic_password, set_generic_password},
};
use security_framework_sys::base::errSecItemNotFound;
use zeroize::Zeroizing;

use crate::transport::{ConnectionError, Endpoint, validate_token};

const SERVICE: &str = "com.jordantaylor-eliza.relay";

pub(crate) type Token = Zeroizing<Vec<u8>>;

pub(crate) trait Keychain {
    fn saved_endpoint(&self) -> Result<Option<Endpoint>, ConnectionError>;
    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError>;
    fn set(&mut self, endpoint: &Endpoint, token: &Token) -> Result<(), ConnectionError>;
    fn delete(&mut self, endpoint: &Endpoint) -> Result<(), ConnectionError>;
}

pub(crate) struct MacKeychain;

impl Keychain for MacKeychain {
    fn saved_endpoint(&self) -> Result<Option<Endpoint>, ConnectionError> {
        let results = ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .load_attributes(true)
            .limit(2)
            .search();
        match results {
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Ok(results) if results.is_empty() => Ok(None),
            Ok(results) if results.len() == 1 => {
                let mut attributes = results[0]
                    .simplify_dict()
                    .ok_or(ConnectionError::Keychain)?;
                let account = attributes.remove("acct").ok_or(ConnectionError::Keychain)?;
                let endpoint = Endpoint::parse(&account).map_err(|_| ConnectionError::Keychain)?;
                if endpoint.as_str() != account {
                    return Err(ConnectionError::Keychain);
                }
                Ok(Some(endpoint))
            }
            _ => Err(ConnectionError::Keychain),
        }
    }

    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError> {
        match get_generic_password(SERVICE, endpoint.as_str()) {
            Ok(token) => Ok(Some(Zeroizing::new(token))),
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Err(_) => Err(ConnectionError::Keychain),
        }
    }

    fn set(&mut self, endpoint: &Endpoint, token: &Token) -> Result<(), ConnectionError> {
        set_generic_password(SERVICE, endpoint.as_str(), token)
            .map_err(|_| ConnectionError::Keychain)
    }

    fn delete(&mut self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        match delete_generic_password(SERVICE, endpoint.as_str()) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == errSecItemNotFound => Ok(()),
            Err(_) => Err(ConnectionError::Keychain),
        }
    }
}

pub(crate) struct Credentials<K>(pub(crate) K);

impl<K: Keychain> Credentials<K> {
    pub(crate) fn saved_endpoint(&self) -> Result<Option<Endpoint>, ConnectionError> {
        self.0.saved_endpoint()
    }

    pub(crate) fn resolve(
        &self,
        endpoint: &Endpoint,
        provided: Option<Token>,
    ) -> Result<Token, ConnectionError> {
        let token = if let Some(token) = provided {
            token
        } else {
            if self.saved_endpoint()?.as_ref() != Some(endpoint) {
                return Err(ConnectionError::TokenRequired);
            }
            self.0
                .get(endpoint)?
                .ok_or(ConnectionError::TokenRequired)?
        };
        validate_token(&token)?;
        Ok(token)
    }

    pub(crate) fn save(
        &mut self,
        endpoint: &Endpoint,
        token: &Token,
    ) -> Result<(), ConnectionError> {
        if let Some(previous) = self.saved_endpoint()?
            && &previous != endpoint
        {
            // Remove the old item first so a failed replacement cannot leave two saved connections.
            self.0.delete(&previous)?;
        }
        self.0.set(endpoint, token)
    }

    pub(crate) fn forget(&mut self) -> Result<(), ConnectionError> {
        if let Some(endpoint) = self.saved_endpoint()? {
            self.0.delete(&endpoint)?;
        }
        Ok(())
    }
}
