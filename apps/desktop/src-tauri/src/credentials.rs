use security_framework::{
    access_control::{ProtectionMode, SecAccessControl},
    base::Error,
    item::{ItemClass, ItemSearchOptions, Limit},
    passwords::{
        PasswordOptions, delete_generic_password, delete_generic_password_options,
        generic_password, get_generic_password, set_generic_password, set_generic_password_options,
    },
};
use security_framework_sys::base::errSecItemNotFound;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::{
    pin::Pin,
    transport::{ConnectionError, Endpoint, validate_token},
    workspace::generate_owner_bearer,
};

const SERVICE: &str = "com.jordantaylor-eliza.relay";
const OWNER_SERVICE: &str = "com.jordantaylor-eliza.relay.workspace-owner";
const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;

pub type Token = Zeroizing<Vec<u8>>;

#[derive(Clone, Serialize)]
pub struct Profile {
    pub endpoint: Endpoint,
    pub name: String,
}

impl Profile {
    pub fn new(endpoint: Endpoint, name: Option<&str>) -> Result<Self, ConnectionError> {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        if name.is_some_and(|name| name.len() > 60 || name.chars().any(char::is_control)) {
            return Err(ConnectionError::InvalidProfileName);
        }
        let url = reqwest::Url::parse(endpoint.as_str()).expect("normalized endpoint");
        Ok(Self {
            name: name.map(str::to_owned).unwrap_or_else(|| {
                url.origin()
                    .ascii_serialization()
                    .trim_start_matches("https://")
                    .to_owned()
            }),
            endpoint,
        })
    }
}

pub trait Keychain {
    fn profiles(&self) -> Result<Vec<Profile>, ConnectionError>;
    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError>;
    fn set(&mut self, profile: &Profile, token: &Token, new: bool) -> Result<(), ConnectionError>;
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
    fn profiles(&self) -> Result<Vec<Profile>, ConnectionError> {
        match ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .load_attributes(true)
            .limit(Limit::All)
            .search()
        {
            Err(error) if error.code() == errSecItemNotFound => Ok(Vec::new()),
            Err(_) => Err(ConnectionError::Keychain),
            Ok(results) => results
                .iter()
                .map(|item| {
                    let attributes = item.simplify_dict().ok_or(ConnectionError::Keychain)?;
                    let account = attributes.get("acct").ok_or(ConnectionError::Keychain)?;
                    let endpoint =
                        Endpoint::parse(account).map_err(|_| ConnectionError::Keychain)?;
                    if endpoint.as_str() != account {
                        return Err(ConnectionError::Keychain);
                    }
                    Profile::new(endpoint, attributes.get("icmt").map(String::as_str))
                        .map_err(|_| ConnectionError::Keychain)
                })
                .collect(),
        }
    }

    fn get(&self, endpoint: &Endpoint) -> Result<Option<Token>, ConnectionError> {
        match get_generic_password(SERVICE, endpoint.as_str()) {
            Ok(token) => Ok(Some(Zeroizing::new(token))),
            Err(error) if error.code() == errSecItemNotFound => Ok(None),
            Err(_) => Err(ConnectionError::Keychain),
        }
    }

    fn set(&mut self, profile: &Profile, token: &Token, new: bool) -> Result<(), ConnectionError> {
        let account = profile.endpoint.as_str();
        if new {
            let mut options = PasswordOptions::new_generic_password(SERVICE, account);
            if profile.name.len() <= 60 {
                options.set_comment(&profile.name);
            }
            set_generic_password_options(token, options)
        } else {
            set_generic_password(SERVICE, account, token)
        }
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

pub(crate) fn resolve(
    keychain: &impl Keychain,
    endpoint: &Endpoint,
    provided: Option<Token>,
    pin: Option<Pin>,
) -> Result<(Token, Option<Pin>), ConnectionError> {
    let mut saved = keychain.get(endpoint)?;
    let mut saved_pin = None;
    if let Some(bytes) = saved.as_mut()
        && bytes.len() == 64 + 128
    {
        saved_pin = Some(
            Pin::parse(std::str::from_utf8(&bytes[64..]).map_err(|_| ConnectionError::Keychain)?)
                .map_err(|_| ConnectionError::Keychain)?,
        );
        bytes.truncate(64);
    }
    let token = provided.or(saved).ok_or(ConnectionError::TokenRequired)?;
    validate_token(&token)?;
    Ok((token, pin.or(saved_pin)))
}
