//! Saving to the iOS keychain so that mail can be checked while the phone is locked.
//!
//! `keyring` saves an item without saying when it may be read, and iOS then lets it be read
//! only while the phone is unlocked. Here every item is saved as readable from the first unlock
//! after a restart on, and saving over it keeps that (tests/ios.rs). Reading and deleting go
//! through `keyring`, which finds the same items. Before that first unlock a read fails with
//! [`Error::PlatformFailure`], not [`Error::NoEntry`]: the credential is there, only later.

use security_framework::access_control::{ProtectionMode, SecAccessControl};
use security_framework::base::Error as KeychainError;
use security_framework::passwords::{set_generic_password_options, PasswordOptions};

use crate::Error;

impl From<KeychainError> for Error {
    fn from(error: KeychainError) -> Self {
        Error::PlatformFailure(error.to_string())
    }
}

pub(crate) fn save(service: &str, user: &str, secret: &[u8]) -> crate::Result<()> {
    let mut options = PasswordOptions::new_generic_password(service, user);
    options.set_access_control(SecAccessControl::create_with_protection(Some(ProtectionMode::AccessibleAfterFirstUnlock), 0)?);
    Ok(set_generic_password_options(secret, options)?)
}
