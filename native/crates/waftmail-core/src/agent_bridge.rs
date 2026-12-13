//! The local Agent bridge for the native client (`src-tauri/src/agent`, compiled in place in
//! shim/agent.rs): a program run by the same macOS user asks Waft for the authorised
//! mailbox's mail, and may save reply drafts, through `<data dir>/agent/sock`, with the
//! `waftmail-native --data-dir DIR agent …` command.
//!
//! What runs is the desktop's: the protocol (`apiVersion` 1), the peer check (same user id),
//! the private socket directory and lock, the 256 KiB / 2 MiB / 4 s limits, every permission
//! check (`agent/mail.rs`), the settings commands and `dispatch`. This module is how the native
//! client drives it, in place of the desktop's `run()` setup, its IPC and its windows:
//!
//! | Desktop | Here |
//! | --- | --- |
//! | `Bridge::restore` in `run()`'s setup | [`Core::restore_agent_bridge`] at launch |
//! | `Bridge::stop` on `RunEvent::Exit` | [`Core::stop_agent_bridge`] at quit |
//! | `get_agent_access` / `save_agent_access` | [`Core::agent_status`] / [`Core::save_agent_status`] |
//! | `ComposeWindows` (drafts open in compose windows) | [`Core::editing_draft`] |
//! | `open_compose_window` for `draft open` | [`Core::set_agent_compose_opener`] |
//! | `agent::cli::run_if_requested` before the app starts | [`run_agent_cli_if_requested`] |
//!
//! A saved draft is announced as `waftmail://data-changed` ([`crate::MailEvent::DataChanged`]),
//! as on the desktop.

use std::ffi::OsString;
#[cfg(target_os = "macos")]
use std::sync::Arc;

use crate::api::{AgentAccess, Core, Result};

/// `AgentAccessStatus`: the access, whether the socket is listening, and the command an agent
/// runs (this program with its data directory, quoted for a shell, then `agent`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentStatus {
    pub access: AgentAccess,
    pub listening: bool,
    pub command: String,
}

/// Kept by a compose window while it edits a draft; dropping it says the window is gone. While
/// one is held, an agent's `draft update` of that draft is refused (`draft_conflict`).
#[must_use = "the draft counts as edited only while this is held"]
pub struct EditingDraft {
    #[cfg(target_os = "macos")]
    registered: Option<(tauri::AppHandle, u64)>,
}

impl Drop for EditingDraft {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some((app, token)) = self.registered.take() {
            if let Some(windows) = tauri::Manager::try_state::<crate::agent::compose_window::ComposeWindows>(&app) {
                windows.end(token);
            }
        }
    }
}

/// `waftmail-native [--data-dir DIR] agent …`: runs the agent command and gives its exit code,
/// or `None` when `args` (without the program name) don't ask for it. The rest of the line,
/// the help, the JSON and the exit codes are the desktop's `Waft agent …`. Without
/// `--data-dir` there is no native Waft to reach and the answer is `unavailable`. On other
/// systems than macOS, as on the desktop, there is no agent command.
pub fn run_agent_cli_if_requested(args: &[OsString]) -> Option<i32> {
    #[cfg(target_os = "macos")]
    return crate::agent::cli::run_native_if_requested(args);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = args;
        None
    }
}

/// The desktop's own `agent::cli::run_if_requested(identifier)`, unchanged (it reads the
/// process's arguments and finds the socket under `~/Library/Application Support/<identifier>`),
/// for tests/agent_cli.rs, which runs it against the native client. The installed app's
/// identifiers are refused.
#[doc(hidden)]
#[cfg(target_os = "macos")]
pub fn desktop_agent_cli_if_requested(identifier: &str) -> Option<i32> {
    crate::agent::cli::desktop_run_if_requested(identifier)
}

/// A draft `draft open` asks the main window to open: the stored `ComposeRequest` with `mode`
/// "reply", the payload the desktop hands its compose window. Answer with
/// [`AgentDraftOpen::opened`]; dropping it unanswered fails the request (`window_error`).
#[cfg(target_os = "macos")]
pub struct AgentDraftOpen {
    pub draft: serde_json::Value,
    /// The window title the desktop gives it (the subject).
    pub title: String,
    reply: futures::channel::oneshot::Sender<std::result::Result<(), String>>,
}

#[cfg(target_os = "macos")]
impl AgentDraftOpen {
    /// The draft as the compose window takes it.
    pub fn request(&self) -> Result<crate::models::ComposeRequest> {
        serde_json::from_value(self.draft.clone()).map_err(|e| crate::api::Error::from(e.to_string()))
    }

    /// `draft.mode`: "reply" for the drafts an agent writes.
    pub fn mode(&self) -> Option<&str> {
        self.draft.get("mode").and_then(serde_json::Value::as_str)
    }

    /// The compose window is open (or brought forward), or could not be.
    pub fn opened(self, result: std::result::Result<(), String>) {
        let _ = self.reply.send(result);
    }
}

#[cfg(target_os = "macos")]
impl Core {
    /// The bridge's state on this database's host, as the desktop's setup manages it.
    fn agent_host(&self) -> &tauri::AppHandle {
        let app = self.host();
        tauri::Manager::manage(app, crate::agent::Bridge::default());
        tauri::Manager::manage(app, crate::agent::compose_window::ComposeWindows::default());
        app
    }

    fn agent_status_from(&self, status: crate::agent::AccessStatus) -> Result<AgentStatus> {
        let (access, listening, _) = status.into_parts();
        Ok(AgentStatus {
            access: AgentAccess { enabled: access.enabled, account_id: access.account_id, allow_drafts: access.allow_drafts },
            listening,
            command: crate::agent::cli::native_command_prefix(self.data_dir())?,
        })
    }

    /// `get_agent_access` from the main window: what is authorised, whether the socket
    /// listens, and the command line for this data directory. Blocking (SQLite).
    pub fn agent_status(&self) -> Result<AgentStatus> {
        let app = self.agent_host();
        let window = crate::agent::WebviewWindow::main(app);
        let status = crate::agent::get_agent_access(window, tauri::Manager::state(app), tauri::Manager::state(app))?;
        self.agent_status_from(status)
    }

    /// `save_agent_access` from the main window: stores the access and starts the socket with
    /// it, or stops the socket when access is turned off. Turning access on needs a mailbox
    /// that exists; if the socket can't start or the access can't be stored, the earlier
    /// authorisation stays. Blocking (SQLite, binding the socket): not on the UI thread.
    pub fn save_agent_status(&self, access: &AgentAccess) -> Result<AgentStatus> {
        let app = self.agent_host();
        let window = crate::agent::WebviewWindow::main(app);
        let access = crate::agent::Access {
            enabled: access.enabled,
            account_id: access.account_id.clone(),
            allow_drafts: access.allow_drafts,
        };
        let status =
            crate::agent::save_agent_access(window, tauri::Manager::state(app), tauri::Manager::state(app), access)?;
        self.agent_status_from(status)
    }

    /// `Bridge::restore`, as the desktop runs it at launch: the socket starts if access is on
    /// for a mailbox that still exists.
    pub fn restore_agent_bridge(&self) -> Result<()> {
        let app = self.agent_host();
        Ok(tauri::Manager::state::<crate::agent::Bridge>(app).restore(app, self.database())?)
    }

    /// `Bridge::stop`, as the desktop runs it at exit: no more requests, the socket file gone.
    /// The authorisation stays as it is for the next launch.
    pub fn stop_agent_bridge(&self) {
        if let Some(bridge) = tauri::Manager::try_state::<crate::agent::Bridge>(self.host()) {
            bridge.stop();
        }
    }

    /// Whether the socket is listening.
    pub fn agent_listening(&self) -> bool {
        tauri::Manager::try_state::<crate::agent::Bridge>(self.host()).is_some_and(|bridge| bridge.is_listening())
    }

    /// Where the socket is: `<data dir>/agent/sock`.
    pub fn agent_socket_path(&self) -> std::path::PathBuf {
        crate::agent::data_dir_socket(self.data_dir())
    }

    /// Who opens a compose window for `draft open` (the main window); `None` when there is no
    /// longer one, which makes such requests fail. `opener` runs on the bridge's thread: hand
    /// the request to the UI.
    pub fn set_agent_compose_opener(&self, opener: Option<Arc<dyn Fn(AgentDraftOpen) + Send + Sync>>) {
        let windows = tauri::Manager::state::<crate::agent::compose_window::ComposeWindows>(self.agent_host());
        windows.set_opener(opener.map(|opener| -> crate::agent::compose_window::Opener {
            Arc::new(move |draft, title| {
                let (reply, answer) = futures::channel::oneshot::channel();
                opener(AgentDraftOpen { draft, title, reply });
                answer
            })
        }));
    }
}

impl Core {
    /// A compose window is being opened for `draft_id`: keep the guard until the window is
    /// gone. Agents can't rewrite a draft while a window edits it.
    pub fn editing_draft(&self, draft_id: &str) -> EditingDraft {
        #[cfg(target_os = "macos")]
        {
            let app = self.agent_host();
            let token = tauri::Manager::state::<crate::agent::compose_window::ComposeWindows>(app).begin(draft_id);
            EditingDraft { registered: Some((app.clone(), token)) }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = draft_id;
            EditingDraft {}
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "agent_bridge_tests.rs"]
mod tests;
