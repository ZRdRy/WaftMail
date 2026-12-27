//! What the sync needs from the system: iCloud's key-value store, iCloud Keychain, and this
//! device's own credential store. On Apple's systems the first two are in apple.rs; tests and
//! the test builds of both apps use a folder instead ([`Folder`]).

use std::collections::BTreeMap;
#[cfg(any(test, feature = "test-icloud"))]
use std::path::PathBuf;

use super::seal::CloudKey;
use crate::credentials::{self, AccountSecret};

/// iCloud's key-value store. Reading and writing is local and quick; the system brings the
/// contents of all devices together in its own time.
pub(crate) trait Cloud: Send + Sync {
    /// Whether this device is signed in to iCloud.
    fn signed_in(&self) -> bool;
    /// Everything stored under Waft's names (`v1.…`).
    fn read(&self) -> Result<BTreeMap<String, Vec<u8>>, String>;
    /// Stores a value, or removes it.
    fn write(&self, name: &str, value: Option<&[u8]>) -> Result<(), String>;
    /// Hands what was written to the system and takes in what it has received.
    fn exchange(&self);
    /// Has what other devices wrote brought here now. The system does so by itself, within seconds;
    /// but not in the first minutes on a device that has only just begun to use this store.
    fn fetch(&self);
    /// Calls `changed` whenever something of another device arrived, for the rest of the process;
    /// with `true` if this device is signed in to another Apple account now.
    fn watch(&self, changed: Box<dyn Fn(bool) + Send + Sync>);
}

/// The keys the shelves are sealed with: in iCloud Keychain, and a copy in this device's own
/// keychain, so that this device can still read its data if iCloud Keychain is turned off.
pub(crate) trait KeyRing: Send + Sync {
    fn keys(&self) -> Result<Vec<CloudKey>, String>;
    fn keep(&self, key: &CloudKey) -> Result<(), String>;
    /// Removes every key from this device; with `everywhere`, from iCloud Keychain too.
    fn forget(&self, everywhere: bool) -> Result<(), String>;
}

/// An AI service with a key of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Service {
    Assistant,
    Translation,
    Decision,
}

/// The credentials of this device.
pub(crate) trait Secrets: Send + Sync {
    /// `Ok(None)`: there is none. An error: it can't be read now.
    fn login(&self, account_id: &str) -> Result<Option<AccountSecret>, String>;
    fn save_login(&self, account_id: &str, secret: &AccountSecret) -> Result<(), String>;
    fn service_key(&self, service: Service, provider: &str, base_url: &str) -> Result<Option<String>, String>;
    fn save_service_key(&self, service: Service, provider: &str, base_url: &str, key: &str) -> Result<(), String>;
}

/// The credential store the mail code uses.
pub(crate) struct AppSecrets;

impl Secrets for AppSecrets {
    fn login(&self, account_id: &str) -> Result<Option<AccountSecret>, String> {
        if credentials::account_has_secret(account_id)? {
            credentials::load_secret(account_id).map(Some)
        } else {
            Ok(None)
        }
    }

    fn save_login(&self, account_id: &str, secret: &AccountSecret) -> Result<(), String> {
        // Not while the mail code signs in with the old one or renews it.
        let _auth = tauri::async_runtime::block_on(crate::mail::sync::auth_lock(account_id));
        credentials::save_secret(account_id, secret)
    }

    fn service_key(&self, service: Service, provider: &str, base_url: &str) -> Result<Option<String>, String> {
        match service {
            Service::Assistant => credentials::read_ai_api_key(provider, base_url),
            Service::Translation => credentials::read_translation_api_key(provider),
            Service::Decision => credentials::read_decision_api_key(provider, base_url),
        }
    }

    fn save_service_key(&self, service: Service, provider: &str, base_url: &str, key: &str) -> Result<(), String> {
        match service {
            Service::Assistant => credentials::save_ai_api_key(provider, base_url, key),
            Service::Translation => credentials::save_translation_api_key(provider, key),
            Service::Decision => credentials::save_decision_api_key(provider, base_url, key),
        }
    }
}

/// A folder in the place of iCloud, for tests: `store/` for the key-value store and `keys/` for
/// iCloud Keychain. Two copies of the app that use the same folder are two devices of one person.
#[cfg(any(test, feature = "test-icloud"))]
#[derive(Clone)]
pub(crate) struct Folder {
    dir: PathBuf,
}

#[cfg(any(test, feature = "test-icloud"))]
impl Folder {
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, String> {
        let dir = dir.into();
        for part in ["store", "keys"] {
            std::fs::create_dir_all(dir.join(part)).map_err(|e| e.to_string())?;
        }
        Ok(Self { dir })
    }

    /// The folder a test names in `WAFT_TEST_ICLOUD_DIR`.
    #[cfg(feature = "test-icloud")]
    pub fn named() -> Option<Self> {
        Self::new(std::env::var_os("WAFT_TEST_ICLOUD_DIR").filter(|dir| !dir.is_empty())?).ok()
    }

    fn files(&self, part: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut files = BTreeMap::new();
        for file in std::fs::read_dir(self.dir.join(part)).map_err(|e| e.to_string())?.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            // One being written, or one another device has just removed.
            if let (false, Ok(bytes)) = (name.starts_with('.'), std::fs::read(file.path())) {
                files.insert(name, bytes);
            }
        }
        Ok(files)
    }

    fn put(&self, part: &str, name: &str, value: Option<&[u8]>) -> Result<(), String> {
        let path = self.dir.join(part).join(name);
        match value {
            Some(bytes) => {
                let new = self.dir.join(part).join(format!(".{name}.{}", uuid::Uuid::new_v4()));
                std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, &path))
            }
            None => std::fs::remove_file(&path).or_else(|e| if path.exists() { Err(e) } else { Ok(()) }),
        }
        .map_err(|e| e.to_string())
    }
}

#[cfg(any(test, feature = "test-icloud"))]
impl Cloud for Folder {
    fn signed_in(&self) -> bool {
        true
    }

    fn read(&self) -> Result<BTreeMap<String, Vec<u8>>, String> {
        self.files("store")
    }

    fn write(&self, name: &str, value: Option<&[u8]>) -> Result<(), String> {
        self.put("store", name, value)
    }

    fn exchange(&self) {}

    fn fetch(&self) {}

    fn watch(&self, changed: Box<dyn Fn(bool) + Send + Sync>) {
        let folder = self.clone();
        std::thread::spawn(move || {
            let mut last = folder.files("store").unwrap_or_default();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(700));
                let now = folder.files("store").unwrap_or_default();
                if now != last {
                    last = now;
                    changed(false);
                }
            }
        });
    }
}

#[cfg(any(test, feature = "test-icloud"))]
impl KeyRing for Folder {
    fn keys(&self) -> Result<Vec<CloudKey>, String> {
        Ok(self.files("keys")?.values().filter_map(|bytes| CloudKey::from_bytes(bytes)).collect())
    }

    fn keep(&self, key: &CloudKey) -> Result<(), String> {
        self.put("keys", &key.id(), Some(&key.to_bytes()))
    }

    fn forget(&self, everywhere: bool) -> Result<(), String> {
        for key in if everywhere { self.keys()? } else { Vec::new() } {
            self.put("keys", &key.id(), None)?;
        }
        Ok(())
    }
}
