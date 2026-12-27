//! To-dos (`src-tauri/src/todos.rs`, compiled whole): the list, adding, ticking off, reopening,
//! removing and renaming one, and extracting them from a mail with the AI model.
//!
//! Every method runs the desktop app's command of the same name, so titles are kept and
//! checked (`todo_title`), sorted, and extracted (the prompt with the user's 提取规则, the
//! answer's checks, the scans that keep a mail from being asked about twice) exactly as there.
//! Each change is announced as [`TODOS_CHANGED`], as the desktop announces it.
//!
//! The automatic extraction (设置 › AI › 待办提取 › 自动提取待办事项) runs in the background
//! once [`Core::start_mail`] ran: every 60 seconds, after each sync that brought new mail, and
//! when its settings change ([`Core::update_settings`] wakes it, as the desktop's
//! `save_settings` does); after a failure it waits 5 minutes.

use std::future::Future;

use serde::Deserialize;
use tauri::{Emitter, Manager};

use crate::api::{Core, Error, Result};
use crate::commands::AppState;
use crate::shim::todos as commands;

/// `waftmail://todos-changed`: the to-do list changed; read it again.
pub const TODOS_CHANGED: &str = "waftmail://todos-changed";

/// One to-do as the list shows it (`MailTodo`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailTodo {
    pub id: String,
    /// The message it came from; `None` for a to-do the user wrote.
    pub message_id: Option<String>,
    pub thread_id: Option<String>,
    /// The subject of that message (empty without one).
    pub source_subject: String,
    pub title: String,
    /// `YYYY-MM-DD`, only when the mail named a date.
    pub due_on: Option<String>,
    pub completed: bool,
}

/// What [`Core::extract_mail_todos`] or [`Core::scan_recent_todos`] did: how many mails were
/// read and how many to-dos added.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExtractionSummary {
    pub scanned: usize,
    pub added: usize,
}

fn decode<T: serde::de::DeserializeOwned>(value: impl serde::Serialize) -> Result<T> {
    let json = serde_json::to_value(value).map_err(|e| Error::from(e.to_string()))?;
    serde_json::from_value(json).map_err(|e| Error::from(e.to_string()))
}

impl Core {
    /// `list_mail_todos`: open first, then by due date and newest; for one account (with the
    /// to-dos written for all mailboxes) or (`None`) all; for one message when `message_id`.
    pub fn list_mail_todos(&self, account_id: Option<&str>, message_id: Option<&str>) -> Result<Vec<MailTodo>> {
        let list = commands::list_mail_todos(
            self.host().state::<AppState>(),
            account_id.map(str::to_owned),
            message_id.map(str::to_owned),
        )?;
        decode(list)
    }

    /// `add_mail_todo`: a to-do of the user's own; without an account it shows in every
    /// mailbox. Returns its id.
    pub fn add_mail_todo(&self, title: &str, account_id: Option<&str>, due_on: Option<&str>) -> Result<String> {
        let app = self.host().clone();
        Ok(commands::add_mail_todo(
            app.clone(),
            app.state::<AppState>(),
            title.to_owned(),
            account_id.map(str::to_owned),
            due_on.map(str::to_owned),
        )?)
    }

    /// `update_mail_todo`: `Some(true)` done, `Some(false)` open again, `None` removed (for good).
    pub fn update_mail_todo(&self, id: &str, completed: Option<bool>) -> Result<()> {
        let app = self.host().clone();
        Ok(commands::update_mail_todo(app.clone(), app.state::<AppState>(), id.to_owned(), completed)?)
    }

    /// `rename_mail_todo`: one line, single spaces, 1–160 characters (else an error).
    pub fn rename_mail_todo(&self, id: &str, title: &str) -> Result<()> {
        let app = self.host().clone();
        Ok(commands::rename_mail_todo(app.clone(), app.state::<AppState>(), id.to_owned(), title.to_owned())?)
    }

    /// `extract_mail_todos`: asks the AI model for the to-dos in one mail (提取待办). Fails with
    /// the desktop's words when AI is not set up, or while another extraction runs.
    pub fn extract_mail_todos(&self, account_id: &str, message_id: &str) -> impl Future<Output = Result<ExtractionSummary>> + Send + 'static {
        let app = self.host().clone();
        let (account_id, message_id) = (account_id.to_owned(), message_id.to_owned());
        let task = tauri::async_runtime::spawn(async move {
            commands::extract_mail_todos(app.clone(), app.state::<AppState>(), account_id, message_id)
                .await
                .map(|summary| ExtractionSummary { scanned: summary.scanned, added: summary.added })
        });
        async move { task.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
    }

    /// Asks the AI model for the to-dos in the recent inbox mail (提取时间范围) nobody has
    /// looked through yet, opened or not, for one account or all: the automatic extraction,
    /// because the user asks for it (the iPhone app). Fails as [`Core::extract_mail_todos`] does;
    /// what was read before a failure stays read, and its to-dos stay.
    pub fn scan_recent_todos(&self, account_id: Option<&str>) -> impl Future<Output = Result<ExtractionSummary>> + Send + 'static {
        let core = self.clone();
        let account_id = account_id.map(str::to_owned);
        let task = tauri::async_runtime::spawn(async move {
            let on_added = || core.announce_todos_changed();
            commands::scan_recent(core.database(), account_id.as_deref(), on_added)
                .await
                .map(|summary| ExtractionSummary { scanned: summary.scanned, added: summary.added })
        });
        async move { task.await.map_err(|e| Error::from(e.to_string()))?.map_err(Error::from) }
    }

    /// Wakes the automatic to-do scan now (`todos::wake_auto_scan`), as a change to its
    /// settings or the AI settings does.
    pub fn wake_todo_scan(&self) {
        commands::wake_auto_scan();
    }

    /// Announces [`TODOS_CHANGED`] (for a window that changed the list another way).
    pub fn announce_todos_changed(&self) {
        let _ = self.host().emit(TODOS_CHANGED, ());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn to_dos_are_added_renamed_ticked_and_removed_with_an_announcement_each() {
        let dir = std::env::temp_dir().join(format!("waftmail-core-todos-{}", uuid::Uuid::new_v4()));
        let core = Core::open(&dir).unwrap();
        let heard = Arc::new(Mutex::new(0));
        let sink = heard.clone();
        let _subscription = core.subscribe(move |event| {
            if matches!(event, crate::MailEvent::Other { name, .. } if name == TODOS_CHANGED) {
                *sink.lock().unwrap() += 1;
            }
        });
        let id = core.add_mail_todo("  Send   the   slides ", None, Some("2026-12-31")).unwrap();
        let list = core.list_mail_todos(None, None).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "Send the slides");
        assert_eq!(list[0].due_on.as_deref(), Some("2026-12-31"));
        assert!(list[0].message_id.is_none() && list[0].thread_id.is_none() && !list[0].completed);
        assert!(core.rename_mail_todo(&id, "   ").is_err(), "an empty title is refused");
        assert!(core.rename_mail_todo(&id, &"长".repeat(161)).is_err(), "so is one too long");
        core.rename_mail_todo(&id, "Send the final slides").unwrap();
        core.update_mail_todo(&id, Some(true)).unwrap();
        let list = core.list_mail_todos(None, None).unwrap();
        assert_eq!((list[0].title.as_str(), list[0].completed), ("Send the final slides", true));
        core.update_mail_todo(&id, None).unwrap();
        assert!(core.list_mail_todos(None, None).unwrap().is_empty());
        assert_eq!(*heard.lock().unwrap(), 4, "add, rename, done, remove");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn extraction_without_ai_says_how_to_set_it_up() {
        let dir = std::env::temp_dir().join(format!("waftmail-core-todos-{}", uuid::Uuid::new_v4()));
        let core = Core::open(&dir).unwrap();
        let failed = tauri::async_runtime::block_on(core.extract_mail_todos("acct", "msg")).unwrap_err();
        assert_eq!(failed.message(), "请先在设置 → AI 助手中启用并配置 API Key");
        let scan = tauri::async_runtime::block_on(core.scan_recent_todos(None)).unwrap_err();
        assert_eq!(scan.message(), failed.message());
        let _ = std::fs::remove_dir_all(dir);
    }
}
