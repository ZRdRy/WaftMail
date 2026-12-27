//! `src-tauri/src/account_sync/`: WebDAV account sync, compiled from the desktop's own files.
//!
//! `mod.rs` is taken whole by build.rs (every item, its `use` lines and its commands, whose
//! `#[tauri::command]` attribute is dropped); its child modules are the desktop's files,
//! compiled in place below. So the encrypted file both apps keep on WebDAV
//! (`waftmail-accounts.v1.enc`: `WAFTDAV1`, the salt, an XChaCha20-Poly1305 nonce and the
//! sealed snapshot; Argon2id with RFC 9106's memory-constrained profile), the conditional
//! writes, the 坚果云 (Nutstore) create-by-MOVE, the trusted NAS certificate, the merge plan
//! and every error text are the desktop's. Nothing here is written for the native client:
//! what differs is only where the commands' `AppHandle`, events and runtime come from
//! (crates/waftmail-host) and where credentials are kept (crates/waftmail-keychain).
//!
//! `vault` (the mail credential backup, `waftmail-credentials.v1.enc`) is in
//! account_sync/vault.rs, the same way.

include!(concat!(env!("OUT_DIR"), "/shared/account_sync.rs"));

#[path = "../../../../../src-tauri/src/account_sync/crypto.rs"]
mod crypto;
#[path = "../../../../../src-tauri/src/account_sync/dav.rs"]
mod dav;
#[path = "../../../../../src-tauri/src/account_sync/plan.rs"]
mod plan;
#[path = "../../../../../src-tauri/src/account_sync/trust.rs"]
mod trust;
/// The desktop's own tests of account sync, run against the code compiled here.
#[cfg(test)]
#[path = "../../../../../src-tauri/src/account_sync/tests.rs"]
mod tests;

#[path = "account_sync/vault.rs"]
pub(crate) mod vault;

/// What src/webdav.rs reaches: the state the commands share, the background loop and the
/// commands themselves, as `src-tauri/src/lib.rs` registers them, and the two things the
/// window sends them (the setup form and the choices of a preview), made here because their
/// fields are the module's own.
pub(crate) mod native {
    pub(crate) use super::plan::{Choice, Choices};
    pub(crate) use super::{
        background, cancel_webdav_preview, confirm_webdav_sync, disconnect_webdav, inspect_webdav_certificate,
        preview_webdav_sync, sync_webdav_accounts, webdav_status, SetupRequest, WebDavSync,
    };

    /// `waftmail://account-sync-changed` (the module's `EVENT`); its payload says whether
    /// accounts or their settings changed.
    pub(crate) const ACCOUNT_SYNC_EVENT: &str = super::EVENT;

    /// What `api.previewWebdavSync(request)` sends: the form as typed.
    pub(crate) fn setup_request(
        url: String,
        username: String,
        password: String,
        passphrase: String,
        certificate: Option<String>,
    ) -> SetupRequest {
        SetupRequest { url, username, password, passphrase, certificate }
    }

    /// A mailbox as account sync describes it: its address, how it signs in and its servers.
    /// `None` for the sample mailbox and for one that account sync would not take.
    pub(crate) fn mailbox_profile(account: &crate::models::Account) -> Option<serde_json::Value> {
        let profile = super::Profile::from_account(account, Default::default()).filter(super::Profile::validate)?;
        serde_json::to_value(profile).ok()
    }

    /// The other way round: a new account for this device, waiting for its sign-in. `None` if
    /// it is no mailbox that account sync would take.
    pub(crate) fn mailbox_account(profile: serde_json::Value) -> Option<crate::models::Account> {
        let profile: super::Profile = serde_json::from_value(profile).ok()?;
        profile.validate().then(|| profile.disconnected_account())
    }

    /// A choice of 保留本机 (`local`) or 保留网盘 (`cloud`).
    pub(crate) fn choice(local: bool) -> Choice {
        if local { Choice::Local } else { Choice::Cloud }
    }
}

/// The cross-check of the remote file format against an implementation that shares no code
/// with this one (src/webdav_tests.rs); it reaches the sealing functions directly.
#[cfg(test)]
#[path = "../webdav_tests.rs"]
pub(crate) mod format_tests;
