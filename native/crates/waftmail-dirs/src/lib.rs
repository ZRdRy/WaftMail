//! `dirs::data_local_dir()`, the one `dirs` call in the desktop app's code that waftmail-core
//! compiles: `src-tauri/src/credentials/windows_store.rs`, where the desktop keeps account
//! passwords and OAuth tokens on Windows, as DPAPI-encrypted files under
//! `<data_local_dir>\app.waftmail.desktop\account-secrets`. waftmail-core depends on this crate
//! under the name `dirs` on Windows, so that file compiles unchanged and its files go where the
//! credential store chosen for the process (waftmail-keychain) says:
//!
//! * [`CredentialStore::Memory`] (the default, and what tests use): a directory of this
//!   process's own under the system's temporary directory. Nothing reaches the desktop app's
//!   directory or the user's app data; the files, encrypted to the Windows user as the
//!   desktop's are, stay there when the process ends, and no later process reads them.
//! * [`CredentialStore::Keychain`] with a service of the native client's (`--keychain
//!   native-dev`): `%LOCALAPPDATA%\<service>`, so
//!   `%LOCALAPPDATA%\app.waftmail.native-dev\app.waftmail.desktop\account-secrets`.
//! * [`CredentialStore::Keychain`] with the desktop's service name: `%LOCALAPPDATA%` itself,
//!   the desktop app's own files (the upgrade path in waftmail-keychain; nothing uses it).
//!
//! As with secrets kept in memory, the store cannot change once this has been asked.

use std::path::PathBuf;
use std::sync::OnceLock;

use keyring::{CredentialStore, DESKTOP_SERVICE};

/// Where `credentials/windows_store.rs` puts its `app.waftmail.desktop` directory.
pub fn data_local_dir() -> Option<PathBuf> {
    match keyring::current_for_use() {
        CredentialStore::Memory => Some(process_dir().clone()),
        CredentialStore::Keychain { service } if service == DESKTOP_SERVICE => dirs::data_local_dir(),
        CredentialStore::Keychain { service } => Some(dirs::data_local_dir()?.join(service)),
    }
}

/// `dirs::data_dir()` itself (`%APPDATA%`, the roaming folder): where Tauri's `app_data_dir()`
/// is, for the desktop's data directory under the production identity
/// (waftmail-core's identity.rs). Not a credential location.
pub fn roaming_data_dir() -> Option<PathBuf> {
    dirs::data_dir()
}

/// This process's directory for the memory store, made when a secret is first written there.
fn process_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|t| t.as_nanos())
            .unwrap_or_default();
        std::env::temp_dir().join(format!("waftmail-native-secrets-{}-{started:x}", std::process::id()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test: the store is process-wide.
    #[test]
    fn memory_secrets_stay_in_a_temporary_directory_of_this_process() {
        assert_eq!(keyring::current(), CredentialStore::Memory);
        let dir = data_local_dir().unwrap();
        assert!(dir.starts_with(std::env::temp_dir()), "{dir:?}");
        assert!(dir.file_name().unwrap().to_str().unwrap().starts_with(&format!("waftmail-native-secrets-{}-", std::process::id())));
        assert_eq!(data_local_dir().unwrap(), dir);
        if let Some(local) = dirs::data_local_dir() {
            assert!(!dir.starts_with(local), "{dir:?}");
        }
        // Secrets may be there now, so the store can no longer move to the keychain.
        assert!(keyring::configure(CredentialStore::native_dev_keychain()).is_err());
        assert_eq!(keyring::current(), CredentialStore::Memory);
    }
}
