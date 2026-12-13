//! The reader's file actions, as the desktop's commands run them (`src-tauri/src/commands.rs`,
//! taken item by item by build.rs): opening an attachment with the system's app after the
//! risk check, saving one to the Downloads folder, the `.eml` export and its preview, and the
//! 退订 action of a mailing list's message.
//!
//! Where the desktop asks Tauri for the Downloads folder and for "open this file", the
//! native client can redirect both: [`Core::set_downloads_dir`] and [`Core::set_file_opener`]
//! (tests point them at a scratch directory and a recorder, so nothing reaches the user's
//! Downloads folder or opens an app).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::Manager;

use crate::api::{Core, Error, Result};
use crate::commands::{self, AppState};
use crate::models::MessageDetail;

/// A copy saved in the Downloads folder (`SavedFile`): its path, and its name, which differs
/// from the attachment's when a file of that name was already there.
pub use crate::commands::SavedFile;
/// What the 退订 chip does next (`UnsubscribeOutcome`).
pub use crate::commands::UnsubscribeOutcome;

/// What [`Core::set_file_opener`] takes: called with each file the desktop code would hand to
/// the system.
pub type FileOpener = Arc<dyn Fn(&Path) -> std::io::Result<()> + Send + Sync>;

/// Runs a desktop command's future on the mail runtime, on whatever executor awaits it.
fn on_mail_runtime<T: Send + 'static>(
    task: impl Future<Output = std::result::Result<T, String>> + Send + 'static,
) -> impl Future<Output = Result<T>> + Send + 'static {
    let task = tauri::async_runtime::spawn(task);
    async move { task.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
}

impl Core {
    /// Where saved attachments and exported mail go: the user's Downloads folder, as the
    /// desktop finds it (Tauri's `download_dir`), unless set with [`Core::set_downloads_dir`].
    pub fn downloads_dir(&self) -> Result<PathBuf> {
        Ok(self.host().path().download_dir().map_err(|e| Error::from(format!("无法定位下载目录: {e}")))?)
    }

    /// Saves go to `dir` instead of the Downloads folder (`None`: back to the Downloads folder).
    pub fn set_downloads_dir(&self, dir: Option<PathBuf>) {
        self.host().path().set_download_dir(dir);
    }

    /// Files the desktop code opens with the system's app (an attachment after
    /// [`Core::open_attachment`]) go to `opener` instead (`None`: back to the system).
    pub fn set_file_opener(&self, opener: Option<FileOpener>) {
        tauri_plugin_opener::OpenerExt::opener(self.host()).set_path_handler(opener);
    }

    /// `get_message_raw_source`: the message as RFC 822 text, rebuilt from what is stored (the
    /// headers the reader shows, the plain text and HTML bodies; no attachments, no delivery
    /// headers), as 查看导出正文 shows it.
    pub fn message_raw_source(&self, message_id: &str) -> Result<String> {
        let app = self.host();
        Ok(commands::get_message_raw_source(app.state::<AppState>(), message_id.to_owned())?)
    }

    /// `export_message_eml`: [`Core::message_raw_source`] written as `<subject>.eml` (or the next
    /// free name) to the Downloads folder. Returns the desktop's own words for it
    /// ("已下载邮件到下载文件夹：<path>"), which the reader shows as they are.
    pub fn export_message_eml(&self, message_id: &str) -> Result<String> {
        let app = self.host().clone();
        Ok(commands::export_message_eml(app.clone(), app.state::<AppState>(), message_id.to_owned())?)
    }

    /// `open_attachment`: unless `confirmed`, the reason to ask first when the file or the
    /// message it came in is risky (`Some(reason)`, nothing opened); otherwise the file, read
    /// from the server when it isn't kept here, is handed to the system's app (`None`).
    pub fn open_attachment(
        &self,
        attachment_id: &str,
        confirmed: bool,
    ) -> impl Future<Output = Result<Option<String>>> + Send + 'static {
        let app = self.host().clone();
        let attachment_id = attachment_id.to_owned();
        on_mail_runtime(async move {
            commands::open_attachment(app.clone(), app.state::<AppState>(), attachment_id, confirmed).await
        })
    }

    /// `save_attachment_to_downloads`: a copy of the attachment (read from the server when it
    /// isn't kept here) in the Downloads folder, never over an existing file.
    pub fn save_attachment_to_downloads(&self, attachment_id: &str) -> impl Future<Output = Result<SavedFile>> + Send + 'static {
        let app = self.host().clone();
        let attachment_id = attachment_id.to_owned();
        on_mail_runtime(async move {
            commands::save_attachment_to_downloads(app.clone(), app.state::<AppState>(), attachment_id).await
        })
    }

    /// `unsubscribe_message`: leaves a mailing list with one RFC 8058 request when the
    /// message offers it, or says which page to open (through the link check) or which
    /// message to write.
    pub fn unsubscribe_message(&self, message_id: &str) -> impl Future<Output = Result<UnsubscribeOutcome>> + Send + 'static {
        let app = self.host().clone();
        let message_id = message_id.to_owned();
        on_mail_runtime(async move { commands::unsubscribe_message(app.state::<AppState>(), message_id).await })
    }
}

/// `build_rfc822_eml` for a message that isn't stored (the sample mailbox): what
/// [`Core::message_raw_source`] gives for a stored one.
pub fn message_eml(message: &MessageDetail) -> String {
    commands::build_rfc822_eml(message)
}

/// The desktop's reason to ask before opening a file of this name and type with the system's
/// app (`security::attachment_open_warning`), for a message that isn't stored.
pub fn attachment_open_warning(filename: &str, mime_type: &str) -> Option<&'static str> {
    crate::security::attachment_open_warning(filename, mime_type)
}

#[cfg(test)]
#[path = "reader_files_tests.rs"]
mod tests;
