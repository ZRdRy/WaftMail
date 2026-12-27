//! The `keyring` calls made by the desktop app's `src-tauri/src/credentials.rs`, so that file
//! compiles unchanged in the native client (`waftmail-core` depends on this crate under the
//! name `keyring`), with every credential going to a store the native client chooses.
//!
//! `credentials.rs` always asks for the desktop's service name, `app.waftmail.desktop`
//! ([`DESKTOP_SERVICE`]). Here that name only identifies the entry; where it is kept is the
//! process-wide [`CredentialStore`]:
//!
//! * [`CredentialStore::Memory`] (the default, and what tests use): a map in this process,
//!   gone when it exits. Nothing reaches the OS keychain.
//! * [`CredentialStore::Keychain`]: the OS credential store (macOS Keychain, Windows
//!   Credential Manager, Secret Service), under the service name given there instead of the
//!   desktop's. Use [`NATIVE_DEV_SERVICE`] for development builds. On Android the app itself
//!   keeps them, encrypted with a key of the system's (src/android.rs).
//!
//! A production-identity build selects [`DESKTOP_SERVICE`] when opening the desktop's
//! data directory so it can read the accounts saved by the installed desktop.
//!
//! The account secrets of the desktop app on **Windows** do not go through `keyring` but
//! through `credentials/windows_store.rs` (DPAPI files under `dirs::data_local_dir()`); in the
//! native client crates/waftmail-dirs answers that call from the store chosen here (see there).

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, RwLock};

use zeroize::Zeroizing;

#[cfg(any(target_os = "android", test))]
mod android;
#[cfg(target_os = "ios")]
mod ios;

#[cfg(any(target_os = "android", test))]
pub use android::{set_vault, Vault};
#[cfg(target_os = "android")]
use android::Saved;
#[cfg(not(target_os = "android"))]
use keyring::Entry as Saved;

/// The service name the desktop app stores its credentials under.
pub const DESKTOP_SERVICE: &str = "app.waftmail.desktop";

/// The service name for native development builds: separate from the desktop app's entries.
pub const NATIVE_DEV_SERVICE: &str = "app.waftmail.native-dev";

/// Where credentials are kept, for the whole process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialStore {
    /// In this process only; lost when it exits. Never touches the OS keychain.
    Memory,
    /// The OS credential store, under `service` (not the desktop's service name unless it is
    /// given here on purpose).
    Keychain { service: String },
}

impl CredentialStore {
    /// The OS keychain under [`NATIVE_DEV_SERVICE`].
    pub fn native_dev_keychain() -> Self {
        Self::Keychain { service: NATIVE_DEV_SERVICE.to_owned() }
    }
}

struct Config {
    store: CredentialStore,
    /// Whether anything was written to the in-memory store; then the store cannot change.
    memory_written: bool,
}

static CONFIG: RwLock<Config> = RwLock::new(Config { store: CredentialStore::Memory, memory_written: false });
static MEMORY: Mutex<Option<HashMap<(String, String), Zeroizing<Vec<u8>>>>> = Mutex::new(None);

/// Chooses the store for this process. The default is [`CredentialStore::Memory`]; it can be
/// changed once, before anything has been saved in memory. Choosing the store in use again
/// is fine.
pub fn configure(store: CredentialStore) -> Result<(), String> {
    if let CredentialStore::Keychain { service } = &store {
        if service.trim().is_empty() {
            return Err("credential store: empty keychain service name".into());
        }
    }
    let mut config = CONFIG.write().unwrap_or_else(|e| e.into_inner());
    if config.store == store {
        return Ok(());
    }
    if config.store != CredentialStore::Memory || config.memory_written {
        return Err(format!(
            "credential store already in use ({:?}); it can only be chosen once per process",
            config.store
        ));
    }
    config.store = store;
    Ok(())
}

/// The store in use.
pub fn current() -> CredentialStore {
    CONFIG.read().unwrap_or_else(|e| e.into_inner()).store.clone()
}

/// The store in use, which can no longer change if it is [`CredentialStore::Memory`], as when
/// something is saved there. For credentials this process keeps outside this crate on behalf
/// of the memory store: the desktop's Windows account-secret files (crates/waftmail-dirs).
pub fn current_for_use() -> CredentialStore {
    let mut config = CONFIG.write().unwrap_or_else(|e| e.into_inner());
    if config.store == CredentialStore::Memory {
        config.memory_written = true;
    }
    config.store.clone()
}

/// `keyring::Error`, with the variants `credentials.rs` tells apart.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// There is no credential for this entry.
    NoEntry,
    /// The OS store failed (locked, refused, unavailable).
    PlatformFailure(String),
    /// A stored password is not UTF-8.
    BadEncoding(Vec<u8>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoEntry => f.write_str("No matching entry found in secure storage"),
            Error::PlatformFailure(detail) => write!(f, "Platform secure storage failure: {detail}"),
            Error::BadEncoding(_) => f.write_str("Password cannot be UTF-8 encoded"),
        }
    }
}

impl std::error::Error for Error {}

impl From<keyring::Error> for Error {
    fn from(error: keyring::Error) -> Self {
        match error {
            keyring::Error::NoEntry => Error::NoEntry,
            keyring::Error::BadEncoding(bytes) => Error::BadEncoding(bytes),
            other => Error::PlatformFailure(other.to_string()),
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `keyring::Entry`: one credential, named by service and user (account id, `ai:…`, …).
#[derive(Debug, Clone)]
pub struct Entry {
    service: String,
    user: String,
}

enum Target {
    Memory((String, String)),
    Keychain(Saved),
}

impl Entry {
    pub fn new(service: &str, user: &str) -> Result<Entry> {
        if service.is_empty() || user.is_empty() {
            return Err(Error::PlatformFailure("empty service or user".into()));
        }
        Ok(Entry { service: service.to_owned(), user: user.to_owned() })
    }

    /// Resolved at each call, so an entry made before the store was chosen goes to the store
    /// in use when it is read or written.
    fn target(&self) -> Result<Target> {
        match current() {
            CredentialStore::Memory => Ok(Target::Memory((self.service.clone(), self.user.clone()))),
            CredentialStore::Keychain { service } => Ok(Target::Keychain(Saved::new(&service, &self.user)?)),
        }
    }

    pub fn set_password(&self, password: &str) -> Result<()> {
        self.set_secret(password.as_bytes())
    }

    pub fn set_secret(&self, secret: &[u8]) -> Result<()> {
        #[cfg(target_os = "ios")]
        if let CredentialStore::Keychain { service } = current() {
            return ios::save(&service, &self.user, secret);
        }
        match self.target()? {
            Target::Memory(key) => {
                CONFIG.write().unwrap_or_else(|e| e.into_inner()).memory_written = true;
                let mut memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
                memory.get_or_insert_with(HashMap::new).insert(key, Zeroizing::new(secret.to_vec()));
                Ok(())
            }
            Target::Keychain(entry) => Ok(entry.set_secret(secret)?),
        }
    }

    pub fn get_password(&self) -> Result<String> {
        let bytes = self.get_secret()?;
        String::from_utf8(bytes).map_err(|e| Error::BadEncoding(e.into_bytes()))
    }

    pub fn get_secret(&self) -> Result<Vec<u8>> {
        match self.target()? {
            Target::Memory(key) => {
                let memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
                memory.as_ref().and_then(|m| m.get(&key)).map(|secret| secret.to_vec()).ok_or(Error::NoEntry)
            }
            Target::Keychain(entry) => Ok(entry.get_secret()?),
        }
    }

    pub fn delete_credential(&self) -> Result<()> {
        match self.target()? {
            Target::Memory(key) => {
                let mut memory = MEMORY.lock().unwrap_or_else(|e| e.into_inner());
                // Zeroized as it is dropped.
                memory.as_mut().and_then(|m| m.remove(&key)).map(drop).ok_or(Error::NoEntry)
            }
            Target::Keychain(entry) => Ok(entry.delete_credential()?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the store is process-wide.
    #[test]
    fn memory_is_the_default_and_round_trips_until_deleted() {
        assert_eq!(current(), CredentialStore::Memory);
        let entry = Entry::new(DESKTOP_SERVICE, "acc-test").unwrap();
        assert!(matches!(entry.get_password(), Err(Error::NoEntry)));
        entry.set_password("{\"password\":\"x\"}").unwrap();
        assert_eq!(Entry::new(DESKTOP_SERVICE, "acc-test").unwrap().get_password().unwrap(), "{\"password\":\"x\"}");
        assert!(matches!(Entry::new(DESKTOP_SERVICE, "acc-other").unwrap().get_secret(), Err(Error::NoEntry)));
        entry.delete_credential().unwrap();
        assert!(matches!(entry.delete_credential(), Err(Error::NoEntry)));
        assert!(matches!(entry.get_password(), Err(Error::NoEntry)));
        // Something was kept in memory, so the store can no longer move to the keychain.
        assert!(configure(CredentialStore::native_dev_keychain()).is_err());
        assert!(configure(CredentialStore::Memory).is_ok());
        assert!(configure(CredentialStore::Keychain { service: " ".into() }).is_err());
        assert_eq!(current(), CredentialStore::Memory);
    }
}
