//! `src-tauri/src/sign_in_notch.rs`, compiled in place: `build.rs` takes `present` (which new
//! sign-in letter the notch shows, the rest announced as new mail), `show` and `sender_auth`
//! (a link is offered only when the reader's provider or the sender's own signature vouches
//! for the sender), `notch` with its words, and the file's tests.
//!
//! Written here: the last step. Where the desktop calls `waft_notch_show`
//! (`sign_in_notch/notch.m`) on its main thread, the notch is handed to the native app as
//! `waftmail://sign-in-notch` ([`crate::system::SIGN_IN_NOTCH`]); the app shows it with the
//! same `notch.m`, compiled in place (`apps/waftmail/src/system/macos/notch.m`, called from
//! `apps/waftmail/src/system/macos.rs`).

use crate::db::Database;
use crate::sign_in::SignInMail;
use tauri::AppHandle;

shared!("sign_in_notch.rs");

#[cfg(target_os = "macos")]
mod macos {
    use super::Notch;
    use tauri::{AppHandle, Emitter};

    pub(super) fn show(app: &AppHandle, notch: Notch) {
        let _ = app.emit(crate::system::SIGN_IN_NOTCH, crate::system::SignInNotch::from(notch));
    }
}
