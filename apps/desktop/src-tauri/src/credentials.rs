use std::collections::HashMap;

use core_foundation::{
    base::{CFType, TCFType},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use security_framework::{
    access_control::{ProtectionMode, SecAccessControl},
    base::Error,
    item::{ItemClass, ItemSearchOptions, Limit, SearchResult},
    os::macos::{
        code_signing::{Flags, SecCode},
        keychain::SecKeychain,
    },
    passwords::{
        PasswordOptions, delete_generic_password, delete_generic_password_options,
        generic_password, get_generic_password, set_generic_password, set_generic_password_options,
    },
};
use security_framework_sys::{
    base::{errSecItemNotFound, errSecParam, errSecSuccess},
    code_signing::SecStaticCodeRef,
};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::{
    pin::Pin,
    transport::{ConnectionError, Endpoint, validate_token},
    workspace::{Workspace, generate_owner_bearer, owner_mapping},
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

pub struct MacKeychain;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OwnerStore {
    Protected,
    Login,
}

impl OwnerStore {
    fn select(protected_write: Result<(), Error>) -> Result<Self, ConnectionError> {
        match protected_write {
            Ok(()) => Ok(Self::Protected),
            Err(error) if error.code() == ERR_SEC_MISSING_ENTITLEMENT => Ok(Self::Login),
            Err(_) => Err(ConnectionError::OwnerKeychain),
        }
    }

    fn save(self, account: &str, token: &[u8]) -> Result<(), Error> {
        match self {
            Self::Protected => {
                let mut options = protected_options(account);
                options.set_access_control(SecAccessControl::create_with_protection(
                    Some(ProtectionMode::AccessibleWhenUnlockedThisDeviceOnly),
                    0,
                )?);
                set_generic_password_options(token, options)
            }
            Self::Login => login_keychain()?.add_generic_password(OWNER_SERVICE, account, token),
        }
    }

    fn delete(self, account: &str) -> Result<(), Error> {
        match self {
            Self::Protected => delete_generic_password_options(protected_options(account)),
            Self::Login => login_item(account)?.delete(),
        }
    }
}

fn protected_options(account: &str) -> PasswordOptions {
    let mut options = PasswordOptions::new_generic_password(OWNER_SERVICE, account);
    options.use_protected_keychain();
    options.set_access_synchronized(Some(false));
    options
}

unsafe extern "C" {
    fn SecCodeCopySigningInformation(
        code: SecStaticCodeRef,
        flags: u32,
        info: *mut CFDictionaryRef,
    ) -> i32;
    static kSecCodeInfoIdentifier: CFStringRef;
    static kSecCodeInfoFlags: CFStringRef;
}

pub(crate) fn is_unsigned_build() -> Result<bool, ConnectionError> {
    const AD_HOC: i32 = 0x0002; // kSecCodeSignatureAdhoc in Security/CSCommon.h
    let error = ConnectionError::OwnerKeychain;
    let code = SecCode::for_self(Flags::NONE).map_err(|_| error)?;
    let mut info = std::ptr::null();
    // Security accepts a dynamic code object here and returns an owned dictionary.
    let (info, identifier, flags) = unsafe {
        if SecCodeCopySigningInformation(code.as_concrete_TypeRef().cast(), 0, &mut info)
            != errSecSuccess
            || info.is_null()
        {
            return Err(error);
        }
        (
            CFDictionary::<CFString, CFType>::wrap_under_create_rule(info),
            CFString::wrap_under_get_rule(kSecCodeInfoIdentifier),
            CFString::wrap_under_get_rule(kSecCodeInfoFlags),
        )
    };
    if !info.contains_key(&identifier) {
        return Ok(true);
    }
    info.find(&flags)
        .and_then(|flags| flags.downcast::<CFNumber>()?.to_i32())
        .map(|flags| flags & AD_HOC != 0)
        .ok_or(error)
}

fn login_keychain() -> Result<SecKeychain, Error> {
    let home = std::env::home_dir().ok_or_else(|| Error::from_code(errSecParam))?;
    SecKeychain::open(home.join("Library/Keychains/login.keychain-db"))
}

fn login_item(account: &str) -> Result<ItemSearchOptions, Error> {
    let mut item = ItemSearchOptions::new();
    item.keychains(&[login_keychain()?])
        .class(ItemClass::generic_password())
        .service(OWNER_SERVICE)
        .account(account);
    Ok(item)
}

fn migrate_login_owner(
    mappings: Option<&str>,
    read_login: impl FnOnce() -> Result<Option<Token>, ConnectionError>,
    save_protected: impl FnOnce(&[u8]) -> Result<(), Error>,
    delete_login: impl FnOnce() -> Result<(), Error>,
) -> Result<Option<Token>, ConnectionError> {
    let Some(mappings) = mappings else {
        return Ok(None);
    };
    let Some(token) = read_login()? else {
        return Ok(None);
    };
    validate_token(&token)?;
    let mapping = owner_mapping(&token);
    if !mappings.lines().any(|line| line == mapping) {
        return Err(ConnectionError::Authentication);
    }
    save_protected(&token).map_err(|_| ConnectionError::OwnerKeychain)?;
    delete_login().map_err(|_| ConnectionError::OwnerKeychain)?;
    Ok(Some(token))
}

impl MacKeychain {
    pub fn probe_owner_access(&self) -> Result<OwnerStore, ConnectionError> {
        // A read can report item not found even when the caller cannot write.
        let account = format!("probe:{}", uuid::Uuid::new_v4());
        let store = OwnerStore::select(OwnerStore::Protected.save(&account, &[0]))?;
        if store == OwnerStore::Login {
            if !is_unsigned_build()? {
                return Err(ConnectionError::OwnerKeychain);
            }
            store
                .save(&account, &[0])
                .map_err(|_| ConnectionError::OwnerKeychain)?;
        }
        store
            .delete(&account)
            .map_err(|_| ConnectionError::OwnerKeychain)?;
        Ok(store)
    }

    pub fn owner(
        &self,
        endpoint: &Endpoint,
        workspace: &Workspace,
    ) -> Result<Option<Token>, ConnectionError> {
        let account = endpoint.as_str();
        match generic_password(protected_options(account)) {
            Ok(token) => return Ok(Some(Zeroizing::new(token))),
            Err(error)
                if error.code() == errSecItemNotFound
                    || error.code() == ERR_SEC_MISSING_ENTITLEMENT => {}
            Err(_) => return Err(ConnectionError::OwnerKeychain),
        }
        let read_login =
            || match login_item(account).and_then(|mut item| item.load_data(true).search()) {
                Ok(mut items) if items.len() == 1 => match items.pop() {
                    Some(SearchResult::Data(token)) => Ok(Some(Zeroizing::new(token))),
                    _ => Err(ConnectionError::OwnerKeychain),
                },
                Err(error) if error.code() == errSecItemNotFound => Ok(None),
                _ => Err(ConnectionError::OwnerKeychain),
            };
        if is_unsigned_build()? {
            return read_login();
        }
        migrate_login_owner(
            workspace.owner_mappings()?.as_deref(),
            read_login,
            |token| OwnerStore::Protected.save(account, token),
            || match OwnerStore::Login.delete(account) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == errSecItemNotFound => Ok(()),
                Err(error) => {
                    // Keep a failed deletion retryable when the protected write can be undone.
                    let _ = OwnerStore::Protected.delete(account);
                    Err(error)
                }
            },
        )
    }

    pub fn create_owner(
        &self,
        endpoint: &Endpoint,
        store: OwnerStore,
    ) -> Result<Token, ConnectionError> {
        let token = generate_owner_bearer()?;
        store
            .save(endpoint.as_str(), &token)
            .map_err(|_| ConnectionError::OwnerKeychain)?;
        Ok(token)
    }

    pub fn delete_owner(&self, endpoint: &Endpoint) -> Result<(), ConnectionError> {
        let account = endpoint.as_str();
        let protected = OwnerStore::Protected.delete(account);
        let login = OwnerStore::Login.delete(account);
        for (store, result) in [
            (OwnerStore::Protected, protected),
            (OwnerStore::Login, login),
        ] {
            match result {
                Ok(()) => {}
                Err(error) if error.code() == errSecItemNotFound => {}
                Err(error)
                    if store == OwnerStore::Protected
                        && error.code() == ERR_SEC_MISSING_ENTITLEMENT => {}
                Err(_) => return Err(ConnectionError::OwnerKeychain),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use data_encoding::HEXLOWER;
    use sha2::{Digest, Sha512};
    use std::cell::{Cell, RefCell};

    // Ticket 35 AC 8, unit
    #[test]
    fn owner_store_falls_back_only_on_missing_entitlement() {
        assert_eq!(OwnerStore::select(Ok(())).unwrap(), OwnerStore::Protected);
        assert_eq!(
            OwnerStore::select(Err(Error::from_code(ERR_SEC_MISSING_ENTITLEMENT))).unwrap(),
            OwnerStore::Login
        );
        for code in [errSecItemNotFound, -25308, -50] {
            assert!(matches!(
                OwnerStore::select(Err(Error::from_code(code))),
                Err(ConnectionError::OwnerKeychain)
            ));
        }
    }

    // Ticket 35 AC 9, unit
    #[test]
    fn signed_owner_ignores_login_item_before_owner_mapping_exists() {
        let read_login = Cell::new(false);
        let token = migrate_login_owner(
            None,
            || {
                read_login.set(true);
                Ok(Some(Zeroizing::new(vec![b'a'; 64])))
            },
            |_| panic!("an unfinished workspace must not write a protected owner"),
            || panic!("an unfinished workspace must not remove a login owner"),
        )
        .unwrap();
        assert!(token.is_none());
        assert!(!read_login.get());
    }

    // Ticket 35 AC 9, unit
    #[test]
    fn signed_owner_migrates_only_the_mapped_login_item() {
        let token = vec![b'a'; 64];
        let mappings = format!(
            "{} relay-desktop-owner\n",
            HEXLOWER.encode(&Sha512::digest(&token))
        );
        assert!(matches!(
            migrate_login_owner(
                Some(&mappings),
                || Ok(Some(Zeroizing::new(vec![b'b'; 64]))),
                |_| panic!("a mismatched owner must not be stored"),
                || panic!("a mismatched owner must not be removed"),
            ),
            Err(ConnectionError::Authentication)
        ));

        let login = RefCell::new(Some(Zeroizing::new(token.clone())));
        let protected = RefCell::new(None);
        let migrated = migrate_login_owner(
            Some(&mappings),
            || Ok(login.borrow().clone()),
            |value| {
                protected.replace(Some(value.to_vec()));
                Ok(())
            },
            || {
                assert!(protected.borrow().is_some());
                login.replace(None);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(migrated.as_deref(), Some(&token));
        assert_eq!(protected.into_inner(), Some(token));
        assert!(login.into_inner().is_none());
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
            Ok(results) => Ok(profiles_from_attributes(
                results.iter().map(|item| item.simplify_dict()),
            )),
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

fn profiles_from_attributes(
    items: impl Iterator<Item = Option<HashMap<String, String>>>,
) -> Vec<Profile> {
    items
        .filter_map(|attributes| {
            let attributes = attributes?;
            let account = attributes.get("acct")?;
            let endpoint = Endpoint::parse(account).ok()?;
            if endpoint.as_str() != account {
                return None;
            }
            Profile::new(endpoint, attributes.get("icmt").map(String::as_str)).ok()
        })
        .collect()
}

// Ticket 33, unit.
#[cfg(test)]
#[test]
fn connection_profiles_skip_malformed_keychain_items() {
    let attributes = |account: &str, comment: &str| {
        Some(HashMap::from([
            ("acct".into(), account.into()),
            ("icmt".into(), comment.into()),
        ]))
    };
    let items = [
        attributes("http://invalid.test/mcp", "Invalid endpoint"),
        attributes("https://NONCANONICAL.test:443/mcp", "Noncanonical account"),
        attributes("https://bad-comment.test/mcp", "Bad\ncomment"),
        attributes("https://relay.test/mcp", "Customer network"),
    ];
    let profiles = profiles_from_attributes(items.into_iter());
    let [profile] = profiles.as_slice() else {
        panic!("expected one valid profile");
    };
    assert_eq!(profile.endpoint.as_str(), "https://relay.test/mcp");
    assert_eq!(profile.name, "Customer network");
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
    if provided.is_none() && pin.is_some() && pin != saved_pin {
        return Err(ConnectionError::TokenRequired);
    }
    let token = provided.or(saved).ok_or(ConnectionError::TokenRequired)?;
    validate_token(&token)?;
    Ok((token, pin.or(saved_pin)))
}
