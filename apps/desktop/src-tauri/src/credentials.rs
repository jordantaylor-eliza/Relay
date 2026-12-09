use security_framework::{
    access_control::{ProtectionMode, SecAccessControl},
    base::Error,
    item::{ItemClass, ItemSearchOptions},
    passwords::{
        PasswordOptions, delete_generic_password, delete_generic_password_options,
        generic_password, get_generic_password, set_generic_password, set_generic_password_options,
    },
};
use security_framework_sys::base::errSecItemNotFound;
use zeroize::Zeroizing;

use crate::{
    pin::Pin,
    transport::{ConnectionError, Endpoint, validate_token},
    workspace::generate_owner_bearer,
};

const SERVICE: &str = "com.jordantaylor-eliza.relay";
const OWNER_SERVICE: &str = "com.jordantaylor-eliza.relay.workspace-owner";
const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;

pub(crate) type Token = Zeroizing<Vec<u8>>;

pub(crate) trait Keychain {
    fn saved_endpoint(&self) -> Result<Option<Endpoint>, ConnectionError>;
    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError>;
    fn set(&mut self, endpoint: &Endpoint, token: &Token) -> Result<(), ConnectionError>;
    fn delete(&mut self, endpoint: &Endpoint) -> Result<(), ConnectionError>;
}

pub(crate) struct MacKeychain;

impl MacKeychain {
    fn owner_options(account: &str) -> PasswordOptions {
        let mut options = PasswordOptions::new_generic_password(OWNER_SERVICE, account);
        options.use_protected_keychain();
        options.set_access_synchronized(Some(false));
        options
    }

    pub(crate) fn probe_owner_access(&self) -> Result<(), ConnectionError> {
        // A read can report item not found even when the caller cannot write.
        let account = format!("probe:{}", uuid::Uuid::new_v4());
        Self::save_owner_password(&account, &[0])?;
        delete_generic_password_options(Self::owner_options(&account)).map_err(owner_error)
    }

    pub(crate) fn owner(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError> {
        match generic_password(Self::owner_options(endpoint.as_str())) {
            Ok(token) => Ok(Some(Zeroizing::new(token))),
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Err(error) => Err(owner_error(error)),
        }
    }

    pub(crate) fn create_owner(&self, endpoint: &Endpoint) -> Result<Token, ConnectionError> {
        let token = generate_owner_bearer()?;
        Self::save_owner_password(endpoint.as_str(), &token)?;
        Ok(token)
    }

    fn save_owner_password(account: &str, token: &[u8]) -> Result<(), ConnectionError> {
        let mut options = Self::owner_options(account);
        options.set_access_control(
            SecAccessControl::create_with_protection(
                Some(ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly),
                0,
            )
            .map_err(|_| ConnectionError::OwnerKeychain)?,
        );
        set_generic_password_options(token, options).map_err(owner_error)
    }

    pub(crate) fn delete_owner(&self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        match delete_generic_password_options(Self::owner_options(endpoint.as_str())) {
            Ok(()) => Ok(()),
            Err(error)
                if error.code() == errSecItemNotFound
                    || error.code() == ERR_SEC_MISSING_ENTITLEMENT =>
            {
                Ok(())
            }
            Err(error) => Err(owner_error(error)),
        }
    }
}

fn owner_error(error: Error) -> ConnectionError {
    if error.code() == ERR_SEC_MISSING_ENTITLEMENT {
        ConnectionError::WorkspaceSignature
    } else {
        ConnectionError::OwnerKeychain
    }
}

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
        pin: Option<Pin>,
    ) -> Result<(Token, Option<Pin>), ConnectionError> {
        let mut saved = if self.saved_endpoint()?.as_ref() == Some(endpoint) {
            self.0.get(endpoint)?
        } else {
            None
        };
        let mut saved_pin = None;
        if let Some(bytes) = saved.as_mut()
            && bytes.len() == 64 + 128
        {
            saved_pin = Some(
                Pin::parse(
                    std::str::from_utf8(&bytes[64..]).map_err(|_| ConnectionError::Keychain)?,
                )
                .map_err(|_| ConnectionError::Keychain)?,
            );
            bytes.truncate(64);
        }
        let token = provided.or(saved).ok_or(ConnectionError::TokenRequired)?;
        validate_token(&token)?;
        Ok((token, pin.or(saved_pin)))
    }

    pub(crate) fn save(
        &mut self,
        endpoint: &Endpoint,
        token: &Token,
        pin: Option<Pin>,
    ) -> Result<(), ConnectionError> {
        if let Some(previous) = self.saved_endpoint()?
            && &previous != endpoint
        {
            // Remove the old item first so a failed replacement cannot leave two saved connections.
            self.0.delete(&previous)?;
        }
        if let Some(pin) = pin {
            let mut value = token.clone();
            value.extend_from_slice(pin.hex().as_bytes());
            self.0.set(endpoint, &value)
        } else {
            self.0.set(endpoint, token)
        }
    }

    pub(crate) fn forget(&mut self) -> Result<(), ConnectionError> {
        if let Some(endpoint) = self.saved_endpoint()? {
            self.0.delete(&endpoint)?;
        }
        Ok(())
    }
}
