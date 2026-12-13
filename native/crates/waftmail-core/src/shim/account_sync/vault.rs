//! `src-tauri/src/account_sync/vault/`: the encrypted backup of mail passwords
//! (`waftmail-credentials.v1.enc`, `WAFTCRD1`, a recovery key of the `wv1-` form), compiled from
//! the desktop's own files. `mod.rs` is taken whole by build.rs, with its commands; its child
//! modules are compiled in place here.

include!(concat!(env!("OUT_DIR"), "/shared/account_sync_vault.rs"));

#[path = "../../../../../../src-tauri/src/account_sync/vault/backup.rs"]
mod backup;
#[path = "../../../../../../src-tauri/src/account_sync/vault/format.rs"]
mod format;
/// The desktop's own tests of the credential vault, run against the code compiled here.
#[cfg(test)]
#[path = "../../../../../../src-tauri/src/account_sync/vault/tests.rs"]
mod tests;

/// What src/webdav.rs reaches: the commands, as `src-tauri/src/lib.rs` registers them.
pub(crate) mod native {
    pub(crate) use super::{
        cancel_webdav_credential_preview, confirm_webdav_credential_restore, confirm_webdav_credentials,
        disable_webdav_credentials, prepare_webdav_credentials, preview_webdav_credential_restore,
        retry_webdav_credentials, webdav_credentials_status,
    };

    /// `waftmail://mail-credential-sync-changed` (the module's `EVENT`).
    pub(crate) const MAIL_CREDENTIAL_SYNC_EVENT: &str = super::EVENT;
}

/// The credential backup's file against an implementation that shares no code with this one
/// (src/webdav_vault_tests.rs).
#[cfg(test)]
#[path = "../../webdav_vault_tests.rs"]
mod format_tests;
