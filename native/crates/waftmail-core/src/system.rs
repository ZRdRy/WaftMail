//! What the desktop app shows outside its window, for the native client's own versions
//! (`apps/waftmail/src/system`): the words and rules of the tray menu (Windows, Linux), the
//! macOS menu bar item and its bubble, the sign-in notch and the autostart entries, all
//! compiled from `src-tauri/src` (see `shim/shell.rs` and `shim/sign_in_notch.rs`), and the
//! unread counts the tray and the menu bar show.

use serde::{Deserialize, Serialize};

use crate::api::{Core, Result};
use crate::shim::shell::{menu_bar, tray};

/// `waftmail://sign-in-notch`: a new sign-in code (or a vouched-for sign-in link) the notch
/// shows, emitted where the desktop calls `waft_notch_show`. The desktop's rules have already
/// run: the notch is on, no Waft window is in use, the letter is the newest fresh one, and
/// the other sign-in letters went to the new-mail notification.
pub const SIGN_IN_NOTCH: &str = "waftmail://sign-in-notch";

/// What one notch shows (`Notch` in `src-tauri/src/sign_in_notch.rs`), in the interface
/// language.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInNotch {
    /// The letter it came in: the phone apps open it, and [`Core::mark_message_read`] once its
    /// code is copied.
    pub message_id: String,
    /// The conversation of that letter, for the phone apps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    pub sender: String,
    /// "Sign-in code" / "Sign-in link".
    pub caption: String,
    /// The code in groups, or the site the link opens.
    pub value: String,
    /// The code exactly as it is pasted, or the link.
    pub payload: String,
    /// "Copy" / "Open Link".
    pub action: String,
    /// "Copied" / "Open Link".
    pub done: String,
    pub opens_link: bool,
}

impl From<crate::shim::sign_in_notch::Notch> for SignInNotch {
    fn from(notch: crate::shim::sign_in_notch::Notch) -> Self {
        SignInNotch {
            message_id: notch.message_id,
            thread_id: None,
            sender: notch.sender,
            caption: notch.caption.to_owned(),
            value: notch.value,
            payload: notch.payload,
            action: notch.action.to_owned(),
            done: notch.done.to_owned(),
            opens_link: notch.opens_link,
        }
    }
}

impl SignInNotch {
    /// The notch of a [`crate::MailEvent::Other`] named [`SIGN_IN_NOTCH`].
    pub fn decode(name: &str, payload: &serde_json::Value) -> Option<Self> {
        (name == SIGN_IN_NOTCH).then(|| serde_json::from_value(payload.clone()).ok()).flatten()
    }

    /// What the desktop's notch shows for a letter from `sender` with this code or link
    /// (`notch()`), for previews and tests. `None` without either.
    pub fn for_letter(sender: &str, code: Option<&str>, link: Option<&str>, language: &str) -> Option<Self> {
        let mail = crate::sign_in::SignInMail {
            message_id: String::new(),
            account_id: String::new(),
            sender: sender.to_owned(),
            sender_email: String::new(),
            code: code.map(str::to_owned),
            link: link.map(str::to_owned),
            received_at: 0,
        };
        crate::shim::sign_in_notch::notch(&mail, language).map(Self::from)
    }
}

/// The tray menu's entries ("Open Waft", "Quit Waft"), shared by the macOS menu bar item.
pub fn tray_labels(language: &str) -> (&'static str, &'static str) {
    tray::labels(language)
}

/// The tray icon's tooltip: "Waft", or saying the inbox has unread mail.
pub fn tray_tooltip(language: &str, unread: bool) -> &'static str {
    tray::tooltip(language, unread)
}

/// The tray icon with the desktop's unread dot in its bottom-right corner (`unread_icon`), from
/// an RGBA icon of `width` x `height`. Windows and Linux only, as in the app (and in tests).
#[cfg(any(not(target_os = "macos"), test))]
pub fn tray_unread_icon(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    tray::unread_icon(&tray::tauri::image::Image::new(rgba, width, height)).into_rgba()
}

/// Beside the menu bar glyph: nothing while all is read, never wider than "99+".
pub fn menu_bar_count(unread: u64) -> Option<String> {
    menu_bar::count_label(unread)
}

/// The menu bar menu's "New Message".
pub fn menu_bar_compose_label(language: &str) -> &'static str {
    menu_bar::compose_label(language)
}

/// The menu bar menu's first, disabled line ("3 unread emails").
pub fn menu_bar_unread_line(language: &str, unread: u64) -> String {
    menu_bar::unread_line(language, unread)
}

/// The one-time bubble under the menu bar item: its heading and its line.
pub fn menu_bar_bubble_text(language: &str) -> (&'static str, &'static str) {
    menu_bar::bubble_text(language)
}

/// `src-tauri/src/autostart.rs`: what the app registers to start at login.
pub mod autostart {
    use std::ffi::OsStr;
    use std::path::Path;

    use crate::shim::shell::autostart as app;

    /// Whether launch arguments ask for a start in the background (`--minimized`,
    /// `--hidden`); the first argument is the program.
    pub fn args_request_minimized<I, S>(args: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        app::args_request_minimized(args)
    }

    /// The `~/Library/LaunchAgents/<identifier>.plist` the app writes on macOS.
    pub fn macos_launch_agent_plist(identifier: &str, exe: &Path, start_minimized: bool) -> String {
        app::macos_launch_agent_plist(identifier, exe, start_minimized)
    }

    /// The `$XDG_CONFIG_HOME/autostart/<identifier>.desktop` the app writes on Linux.
    pub fn linux_desktop_entry(exe: &Path, start_minimized: bool) -> String {
        app::linux_desktop_entry(exe, start_minimized)
    }

    /// The `HKCU\…\Run` value the app writes on Windows.
    pub fn windows_run_command(exe: &Path, start_minimized: bool) -> String {
        app::windows_run_command(exe, start_minimized)
    }

    /// Writes the entry (creating its folder) or removes it; removing a missing one is fine.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn write_or_remove(path: &Path, enabled: bool, content: impl FnOnce() -> String) -> Result<(), String> {
        app::write_or_remove(path, enabled, content)
    }
}

impl Core {
    /// The code of this letter was copied from the notch: its conversation is marked read, as
    /// 复制 on the list's code card does, and [`crate::MailEvent::DataChanged`] says so to
    /// whatever shows it. False when the letter is gone, junk or read already. Writes; call it
    /// off the UI thread.
    pub fn mark_message_read(&self, message_id: &str) -> Result<bool> {
        let Some((account_id, thread_id)) = self.database().unread_message(message_id)? else { return Ok(false) };
        self.set_flag(std::slice::from_ref(&thread_id), crate::ThreadFlag::Read, false, Some(message_id))?;
        let change = serde_json::json!({
            "accountId": account_id, "accountChanged": true, "foldersChanged": true, "threadIds": [thread_id],
        });
        let _ = tauri::Emitter::emit(self.host(), crate::DATA_CHANGED, change);
        Ok(true)
    }

    /// Unread conversations in the inboxes of the user's own mailboxes (`unread_inbox_count`):
    /// the count beside the menu bar glyph, and on the icon in the Dock and of the phone apps.
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
    pub fn unread_inbox_count(&self) -> Result<u64> {
        Ok(self.database().unread_inbox_count()?)
    }

    /// Whether any of them is unread (`has_unread_inbox`): the tray icon's dot (Windows and
    /// Linux, as in the app).
    #[cfg(any(not(target_os = "macos"), test))]
    pub fn has_unread_inbox(&self) -> Result<bool> {
        Ok(self.database().has_unread_inbox()?)
    }

    /// True the first time only (`take_first_menu_bar_bubble`): whether to show the bubble
    /// that points at the menu bar item. Writes; call it off the UI thread.
    #[cfg(target_os = "macos")]
    pub fn take_first_menu_bar_bubble(&self) -> Result<bool> {
        Ok(self.database().take_first_menu_bar_bubble()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notch_reads_as_the_desktop_writes_it_in_every_language() {
        let code = SignInNotch::for_letter("Northwind", Some("482913"), None, "en").unwrap();
        assert_eq!(
            (code.caption.as_str(), code.value.as_str(), code.payload.as_str(), code.action.as_str(), code.done.as_str()),
            ("Sign-in code", "482 913", "482913", "Copy", "Copied")
        );
        let link = SignInNotch::for_letter("Northwind", None, Some("https://www.northwind.example/auth?t=1"), "zh-CN").unwrap();
        assert_eq!((link.caption.as_str(), link.value.as_str(), link.action.as_str()), ("登录链接", "northwind.example", "打开链接"));
        assert!(link.opens_link && !code.opens_link);
        let code = SignInNotch { message_id: "imap:7".into(), ..code };
        let mut words = std::collections::HashSet::new();
        for language in ["zh-CN", "zh-Hant", "en", "ja", "fr", "es"] {
            let notch = SignInNotch::for_letter("N", Some("1234"), None, language).unwrap();
            assert!(words.insert((notch.caption.clone(), notch.action.clone())), "{language}");
        }
        // Through the event, as the app receives it.
        let payload = serde_json::to_value(&code).unwrap();
        assert_eq!(SignInNotch::decode(SIGN_IN_NOTCH, &payload), Some(code));
        assert_eq!(SignInNotch::decode("waftmail://new-mail", &payload), None);
    }

    #[test]
    fn the_unread_dot_is_the_desktops() {
        let blue = [28u8, 99, 232, 255].repeat(32 * 32);
        let marked = tray_unread_icon(&blue, 32, 32);
        assert_eq!(marked.len(), blue.len());
        // The dot's centre (13/16 of the way across and down) is the desktop's red.
        let at = ((26 * 32 + 26) * 4) as usize;
        assert_eq!(&marked[at..at + 4], &[255, 59, 48, 255]);
        assert_eq!(&marked[..4], &blue[..4]);
    }
}
