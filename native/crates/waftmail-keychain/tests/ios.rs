//! What the iOS keychain keeps, checked in a simulator that is running. iOS lets a program use
//! the keychain only if it has an identifier of its own, which the linker adds here:
//!
//! ```sh
//! export CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn booted"
//! export CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUSTFLAGS="-Clink-arg=-Wl,-sectcreate,__TEXT,__entitlements,$PWD/crates/waftmail-keychain/tests/ios.entitlements"
//! cargo test --locked -p waftmail-keychain --target aarch64-apple-ios-sim --test ios
//! ```
#![cfg(target_os = "ios")]

use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
use waftmail_keychain::{configure, CredentialStore, Entry, Error, DESKTOP_SERVICE};

const SERVICE: &str = "app.waftmail.keychain-test";
const USER: &str = "acc-test";

/// The protection class of each item saved under the test's name: `ck` can be read from the
/// first unlock after a restart on, `ak` only while the phone is unlocked.
fn classes() -> Vec<String> {
    let found = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(SERVICE)
        .account(USER)
        .load_attributes(true)
        .limit(Limit::All)
        .search();
    found.unwrap_or_default().iter().map(|item| item.simplify_dict().unwrap().remove("pdmn").unwrap()).collect()
}

/// Leaves nothing behind, whatever happens.
struct Cleared(Entry);

impl Drop for Cleared {
    fn drop(&mut self) {
        let _ = self.0.delete_credential();
    }
}

#[test]
fn credentials_can_be_read_while_the_phone_is_locked() {
    configure(CredentialStore::Keychain { service: SERVICE.into() }).unwrap();
    let entry = Entry::new(DESKTOP_SERVICE, USER).unwrap();
    let _ = entry.delete_credential();
    let _cleared = Cleared(entry.clone());
    assert!(matches!(entry.get_password(), Err(Error::NoEntry)));

    entry.set_password("one").unwrap();
    assert_eq!(classes(), ["ck"]);
    assert_eq!(entry.get_password().unwrap(), "one");

    // Saving again changes the one item there is.
    entry.set_password("two").unwrap();
    assert_eq!(classes(), ["ck"]);
    assert_eq!(entry.get_password().unwrap(), "two");

    entry.delete_credential().unwrap();
    assert!(classes().is_empty());
    assert!(matches!(entry.get_password(), Err(Error::NoEntry)));
}
