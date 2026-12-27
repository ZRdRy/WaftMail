//! Credentials on Android, which has no store that Rust can reach by itself: its Keystore holds
//! keys, not secrets, and speaks Java. The app keeps each secret encrypted with such a key and
//! hands the three calls over here before it opens the mailbox ([`set_vault`]).

use std::sync::OnceLock;

use crate::{Error, Result};

/// Where the app keeps secrets. `name` tells them apart: the service, then the user.
pub trait Vault: Send + Sync {
    fn save(&self, name: &str, secret: &[u8]) -> std::result::Result<(), String>;
    /// `None`: there is no such secret. An error: there may be one, which cannot be read now.
    fn load(&self, name: &str) -> std::result::Result<Option<Vec<u8>>, String>;
    /// Whether there was one.
    fn delete(&self, name: &str) -> std::result::Result<bool, String>;
}

static VAULT: OnceLock<Box<dyn Vault>> = OnceLock::new();

/// Chooses the vault for this process, once.
pub fn set_vault(vault: impl Vault + 'static) {
    let _ = VAULT.set(Box::new(vault));
}

/// What `keyring::Entry` is on the other systems.
pub(crate) struct Saved {
    name: String,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl Saved {
    pub(crate) fn new(service: &str, user: &str) -> Result<Self> {
        Ok(Self { name: format!("{service}/{user}") })
    }

    pub(crate) fn set_secret(&self, secret: &[u8]) -> Result<()> {
        vault()?.save(&self.name, secret).map_err(Error::PlatformFailure)
    }

    pub(crate) fn get_secret(&self) -> Result<Vec<u8>> {
        vault()?.load(&self.name).map_err(Error::PlatformFailure)?.ok_or(Error::NoEntry)
    }

    pub(crate) fn delete_credential(&self) -> Result<()> {
        if vault()?.delete(&self.name).map_err(Error::PlatformFailure)? {
            Ok(())
        } else {
            Err(Error::NoEntry)
        }
    }
}

/// Without one, saving fails: a password must not seem kept and be gone after a restart.
fn vault() -> Result<&'static dyn Vault> {
    VAULT.get().map(Box::as_ref).ok_or_else(|| Error::PlatformFailure("no vault".into()))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Drawer(Mutex<HashMap<String, Vec<u8>>>);

    impl Vault for Drawer {
        fn save(&self, name: &str, secret: &[u8]) -> std::result::Result<(), String> {
            if name.ends_with("/refused") {
                return Err("the key is gone".into());
            }
            self.0.lock().unwrap().insert(name.into(), secret.into());
            Ok(())
        }

        fn load(&self, name: &str) -> std::result::Result<Option<Vec<u8>>, String> {
            if name.ends_with("/refused") {
                return Err("the key is gone".into());
            }
            Ok(self.0.lock().unwrap().get(name).cloned())
        }

        fn delete(&self, name: &str) -> std::result::Result<bool, String> {
            Ok(self.0.lock().unwrap().remove(name).is_some())
        }
    }

    // One test: the vault is process-wide.
    #[test]
    fn a_missing_secret_is_told_from_one_that_cannot_be_read() {
        let entry = Saved::new("app.waftmail.android", "acc-1").unwrap();
        assert!(matches!(entry.set_secret(b"x"), Err(Error::PlatformFailure(_))), "nothing keeps it yet");
        set_vault(Drawer::default());
        assert!(matches!(entry.get_secret(), Err(Error::NoEntry)));
        entry.set_secret(b"secret").unwrap();
        assert_eq!(entry.get_secret().unwrap(), b"secret");
        assert!(matches!(Saved::new("app.waftmail.android", "acc-2").unwrap().get_secret(), Err(Error::NoEntry)));
        assert!(matches!(Saved::new("another.service", "acc-1").unwrap().get_secret(), Err(Error::NoEntry)));
        entry.delete_credential().unwrap();
        assert!(matches!(entry.delete_credential(), Err(Error::NoEntry)));
        let refused = Saved::new("app.waftmail.android", "refused").unwrap();
        assert!(matches!(refused.set_secret(b"x"), Err(Error::PlatformFailure(_))));
        assert!(matches!(refused.get_secret(), Err(Error::PlatformFailure(_))));
    }
}
