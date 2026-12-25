//! `src-tauri/src/agent/`: the local Agent bridge, compiled in place.
//!
//! - Every item of `agent/mod.rs` (the request protocol, the local server, `serve`,
//!   `dispatch`, `Bridge`, `get_agent_access` / `save_agent_access`) is taken by build.rs into
//!   `$OUT_DIR/shared/agent.rs` and included below, so the size limits, timeouts, peer check,
//!   private-directory check, lock file and response envelope are the desktop's own.
//! - `agent/mail.rs` (what an agent may read and write, and every permission check),
//!   `agent/cli.rs` (`Waft agent …`) and `agent/tests.rs` are included whole.
//!
//! What the items reach in Tauri is stood in for here, and nothing else:
//!
//! - `WebviewWindow`, the window that calls the two settings commands. The native client has
//!   no IPC: its settings page in the main window is the only caller (through
//!   [`crate::Core::agent_status`] and [`crate::Core::save_agent_status`]), so the desktop's
//!   check that the call comes from the main window always sees `main`.
//! - `compose_window`: which drafts compose windows are editing (an agent never rewrites
//!   one), and opening a compose window for `draft open`; see that module.
//!
//! The Unix socket or Windows named pipe is specific to the active data directory.

use crate::{commands::AppState, db::Database};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(unix)]
use std::{
    fs, io,
    path::{Path, PathBuf},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt},
        net::UnixListener as StdListener,
    },
};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use std::{
    sync::Mutex,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State};
#[cfg(unix)]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

#[cfg(windows)]
fn pipe_runtime() -> tokio::runtime::Handle {
    tauri::async_runtime::handle()
}

shared!("agent.rs");

/// `agent/cli.rs`, and after it the native client's entry to it (agent_cli.rs), which runs the
/// same parsing, help, request and output with the native data directory's listener.
pub(crate) mod cli {
    include!("../../../../../src-tauri/src/agent/cli.rs");
    include!("agent_cli.rs");
}

/// `agent/mail.rs`: the requests' answers and checks.
mod mail {
    include!("../../../../../src-tauri/src/agent/mail.rs");
}

/// `agent/tests.rs`: the desktop's own tests of the bridge, run against the code compiled here.
#[cfg(test)]
mod tests {
    include!("../../../../../src-tauri/src/agent/tests.rs");
}

/// The bridge as the native client runs it, on a data directory of its own.
#[cfg(test)]
mod native_tests {
    include!("agent_native_tests.rs");
}

pub(crate) use mail::InboxItem;

/// Stands in for `tauri::WebviewWindow` as `get_agent_access` and `save_agent_access` use it:
/// the calling window's label and its app. See the module docs.
pub(crate) struct WebviewWindow {
    label: &'static str,
    app: AppHandle,
}

impl WebviewWindow {
    /// The main window, where the native client's settings page is.
    pub(crate) fn main(app: &AppHandle) -> Self {
        Self { label: "main", app: app.clone() }
    }

    pub(crate) fn label(&self) -> &str {
        self.label
    }

    pub(crate) fn app_handle(&self) -> &AppHandle {
        &self.app
    }
}

impl AccessStatus {
    /// The access, whether the bridge listens, and the command an agent runs.
    pub(crate) fn into_parts(self) -> (Access, bool, String) {
        (self.access, self.listening, self.command)
    }
}

#[cfg(unix)]
/// `socket_path`: `<data dir>/agent/sock`.
pub(crate) fn data_dir_socket(app_data: &Path) -> PathBuf {
    socket_path(app_data)
}

/// `Bridge` holds the running server, if any.
impl Bridge {
    pub(crate) fn is_listening(&self) -> bool {
        self.lock().is_ok_and(|server| server.is_some())
    }
}

/// `src-tauri/src/compose_window.rs`, the two parts `dispatch` uses.
///
/// - `ComposeWindows::is_editing`: the desktop keeps the draft it handed to each compose
///   window, by window label, from the moment the window is asked for until it is destroyed,
///   and an agent's `draft update` is refused while one of them holds that draft. The native
///   client's compose windows register here instead ([`crate::Core::editing_draft`], a guard
///   held from the moment a window is asked for until it is released). As on the desktop, a
///   registry that can't be read (a poisoned lock) counts as editing.
/// - `open_compose_window`: `draft open` hands the stored draft (with `mode` "reply") to the
///   native main window, which opens it in a compose window as the desktop's page does
///   ([`crate::Core::set_agent_compose_opener`]). Without a main window to take it, the request
///   fails as a desktop window that can't be built does.
pub(crate) mod compose_window {
    use crate::commands::AppState;
    use serde_json::Value;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tauri::{AppHandle, State};

    /// The main window's answer to an open request.
    pub(crate) type OpenReply = futures::channel::oneshot::Receiver<Result<(), String>>;
    /// Hands `(draft, title)` to the main window.
    pub(crate) type Opener = Arc<dyn Fn(Value, String) -> OpenReply + Send + Sync>;

    /// How long `draft open` waits for the main window to take the draft.
    const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

    #[derive(Default)]
    pub(crate) struct ComposeWindows {
        /// The draft id of each compose window, by a number of its own (the desktop's label).
        drafts: Mutex<HashMap<u64, String>>,
        next: AtomicU64,
        opener: Mutex<Option<Opener>>,
    }

    impl ComposeWindows {
        pub(crate) fn is_editing(&self, id: &str) -> bool {
            // `window_for_draft`: blank ids never match.
            self.drafts.lock().map_or(true, |drafts| drafts.values().any(|draft| !draft.is_empty() && draft == id))
        }

        /// A compose window asked for with this draft; `end` with the number when it is gone.
        pub(crate) fn begin(&self, draft_id: &str) -> u64 {
            let token = self.next.fetch_add(1, Ordering::Relaxed) + 1;
            // A poisoned registry stays poisoned, so `is_editing` keeps refusing.
            self.drafts.lock().unwrap_or_else(|e| e.into_inner()).insert(token, draft_id.to_owned());
            token
        }

        pub(crate) fn end(&self, token: u64) {
            self.drafts.lock().unwrap_or_else(|e| e.into_inner()).remove(&token);
        }

        pub(crate) fn set_opener(&self, opener: Option<Opener>) {
            *self.opener.lock().unwrap_or_else(|e| e.into_inner()) = opener;
        }
    }

    pub(crate) async fn open_compose_window(
        _app: AppHandle,
        windows: State<'_, ComposeWindows>,
        _state: State<'_, AppState>,
        draft: Value,
        title: String,
    ) -> Result<(), String> {
        let opener = windows.opener.lock().map_err(|_| "写信窗口状态异常".to_owned())?.clone();
        let reply = opener.ok_or_else(|| "无法打开写信窗口: 没有主窗口".to_owned())?(draft, title);
        match tokio::time::timeout(OPEN_TIMEOUT, reply).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("无法打开写信窗口".to_owned()),
            Err(_) => Err("无法打开写信窗口: 主窗口没有回应".to_owned()),
        }
    }
}
