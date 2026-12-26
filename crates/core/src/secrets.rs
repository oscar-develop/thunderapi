//! Secrets in the system keyring (Credential Manager, Keychain or Secret Service).
//!
//! ThunderAPI never stores passwords by itself: Git's credential helper does. Only what the
//! user explicitly asks to remember from the credentials dialog ends up here.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard, PoisonError};

use zeroize::Zeroizing;

use crate::error::CoreError;

/// Secret text: wiped from memory when dropped and never shown in logs.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn expose_mut(&mut self) -> &mut String {
        &mut self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// Calls may block (the system may ask the user for permission): never from the UI.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Secret>, CoreError>;
    fn set(&self, key: &str, value: &Secret) -> Result<(), CoreError>;
    fn delete(&self, key: &str) -> Result<(), CoreError>;
}

pub struct KeyringStore {
    service: &'static str,
}

impl KeyringStore {
    pub const fn new(service: &'static str) -> Self {
        Self { service }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, CoreError> {
        keyring::Entry::new(self.service, key).map_err(keyring_error)
    }
}

/// Whether the system has where to keep secrets, but no keyring in it yet: a Linux that never
/// started a desktop session, as in WSL. `keyring` fails then instead of creating it.
#[cfg(target_os = "linux")]
fn no_keyring_yet() -> bool {
    use secret_service::{EncryptionType, Error, blocking::SecretService};
    SecretService::connect(EncryptionType::Plain)
        .is_ok_and(|s| matches!(s.get_default_collection(), Err(Error::NoResult)))
}

#[cfg(not(target_os = "linux"))]
fn no_keyring_yet() -> bool {
    false
}

/// Creates the first keyring. The system asks the user for a password for it.
#[cfg(target_os = "linux")]
fn create_keyring() -> Result<(), CoreError> {
    use secret_service::{EncryptionType, blocking::SecretService};
    // No secret goes through this connection.
    SecretService::connect(EncryptionType::Plain)
        .and_then(|s| s.create_collection("Default keyring", "default").map(drop))
        .map_err(|e| CoreError::Keyring(e.to_string()))
}

#[cfg(not(target_os = "linux"))]
fn create_keyring() -> Result<(), CoreError> {
    Ok(())
}

fn keyring_error(error: keyring::Error) -> CoreError {
    CoreError::Keyring(error.to_string())
}

impl SecretStore for KeyringStore {
    fn get(&self, key: &str) -> Result<Option<Secret>, CoreError> {
        match self.entry(key)?.get_password() {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) if no_keyring_yet() => Ok(None),
            Err(e) => Err(keyring_error(e)),
        }
    }

    fn set(&self, key: &str, value: &Secret) -> Result<(), CoreError> {
        let entry = self.entry(key)?;
        match entry.set_password(value.expose()) {
            Err(_) if no_keyring_yet() => {
                create_keyring()?;
                entry.set_password(value.expose()).map_err(keyring_error)
            }
            result => result.map_err(keyring_error),
        }
    }

    fn delete(&self, key: &str) -> Result<(), CoreError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) if no_keyring_yet() => Ok(()),
            Err(e) => Err(keyring_error(e)),
        }
    }
}

/// In memory, for tests and screenshots.
#[derive(Default)]
pub struct MemoryStore {
    values: Mutex<HashMap<String, Secret>>,
}

impl MemoryStore {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Secret>> {
        self.values.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, key: &str) -> Result<Option<Secret>, CoreError> {
        Ok(self.lock().get(key).cloned())
    }

    fn set(&self, key: &str, value: &Secret) -> Result<(), CoreError> {
        self.lock().insert(key.to_owned(), value.clone());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), CoreError> {
        self.lock().remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_value() {
        assert!(!format!("{:?}", Secret::new("password")).contains("password"));
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::default();
        store.set("a", &Secret::new("x")).unwrap();
        assert_eq!(store.get("a").unwrap().unwrap().expose(), "x");
        store.delete("a").unwrap();
        assert_eq!(store.get("a").unwrap(), None);
    }

    /// Touches the real system keyring; runs with `cargo test -- --ignored`.
    #[test]
    #[ignore = "uses the real system keyring"]
    fn system_keyring_roundtrip() {
        let store = KeyringStore::new("ThunderAPI-test");
        let key = "https://example.invalid user";
        let secret = Secret::new("password ñ·€");
        store.set(key, &secret).unwrap();
        assert_eq!(store.get(key).unwrap(), Some(secret));
        store.delete(key).unwrap();
        store.delete(key).unwrap();
        assert_eq!(store.get(key).unwrap(), None);
    }
}
