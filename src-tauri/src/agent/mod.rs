pub(crate) mod cli;
mod mail;
#[cfg(windows)]
#[path = "pipe.rs"]
mod pipe;

#[cfg(test)]
mod tests;

pub(crate) use mail::InboxItem;

use crate::{commands::AppState, compose_window, db::Database};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(unix)]
use std::{
    fs, io,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt},
        net::UnixListener as StdListener,
    },
    path::{Path, PathBuf},
};
use std::{sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
#[cfg(unix)]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

const VERSION: u8 = 1;
const MAX_REQUEST_BYTES: usize = 256 * 1024;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_DRAFT_BYTES: usize = 64 * 1024;
const MAX_RESULTS: u32 = 100;
const IO_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Access {
    pub enabled: bool,
    pub all_accounts: bool,
    #[serde(alias = "accountId", deserialize_with = "mailbox_selection")]
    pub account_ids: Vec<String>,
    pub allow_drafts: bool,
}

impl Access {
    pub fn includes(&self, account_id: &str) -> bool {
        self.all_accounts || self.account_ids.iter().any(|id| id == account_id)
    }
}

// Older profiles stored a single nullable accountId. Never expand it to other accounts.
fn mailbox_selection<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Selection {
        One(Option<String>),
        Many(Vec<String>),
    }
    Ok(match Selection::deserialize(deserializer)? {
        Selection::One(id) => id.into_iter().collect(),
        Selection::Many(ids) => ids,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccessStatus {
    #[serde(flatten)]
    access: Access,
    listening: bool,
    command: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(
    tag = "command",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    Accounts,
    List {
        limit: u32,
        unread: bool,
        before: Option<String>,
    },
    Search {
        query: String,
        limit: u32,
        unread: bool,
    },
    Read {
        message_id: String,
        offset: usize,
    },
    DraftReply {
        message_id: String,
        body: String,
    },
    DraftShow {
        draft_id: String,
    },
    DraftUpdate {
        draft_id: String,
        revision: String,
        body: String,
    },
    DraftOpen {
        draft_id: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RequestFrame {
    version: u8,
    request: Request,
}

#[derive(Debug, Serialize)]
struct Failure {
    code: &'static str,
    message: &'static str,
}

impl Failure {
    const fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }

    const fn invalid() -> Self {
        Self::new(
            "invalid_request",
            "Check the arguments with Waft agent --help.",
        )
    }

    const fn busy() -> Self {
        Self::new("busy", "Waft is busy. Try again when it is ready.")
    }

    const fn draft_conflict() -> Self {
        Self::new(
            "draft_conflict",
            "The draft is open or has changed. Check the draft in Waft before retrying.",
        )
    }
}

fn response(result: Result<Value, Failure>) -> Value {
    match result {
        Ok(data) => json!({ "apiVersion": VERSION, "ok": true, "data": data }),
        Err(error) => json!({ "apiVersion": VERSION, "ok": false, "error": error }),
    }
}

#[cfg(unix)]
fn socket_path(app_data: &Path) -> PathBuf {
    app_data.join("agent").join("sock")
}

#[cfg(unix)]
fn private_directory(path: &Path) -> io::Result<fs::Metadata> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Agent socket directory is not private",
        ));
    }
    Ok(meta)
}

struct Server {
    #[cfg(unix)]
    path: PathBuf,
    worker: tauri::async_runtime::JoinHandle<()>,
    #[cfg(unix)]
    _lock: fs::File,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.worker.abort();
        #[cfg(unix)]
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(unix)]
fn bind_socket(path: &Path) -> Result<(StdListener, fs::File, u32), String> {
    let directory = path
        .parent()
        .ok_or("Agent socket directory is unavailable")?;
    if let Err(error) = fs::DirBuilder::new().mode(0o700).create(directory) {
        if error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error.to_string());
        }
    }
    let owner = private_directory(directory)
        .map_err(|e| e.to_string())?
        .uid();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(directory.join("lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|e| e.to_string())?;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => {
            fs::remove_file(path).map_err(|e| e.to_string())?
        }
        Ok(_) => return Err("Agent socket path already exists".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.to_string()),
    }
    let listener = StdListener::bind(path).map_err(|e| e.to_string())?;
    if let Err(e) = listener.set_nonblocking(true) {
        let _ = fs::remove_file(path);
        return Err(e.to_string());
    }
    Ok((listener, lock, owner))
}

#[cfg(windows)]
fn pipe_runtime() -> tokio::runtime::Handle {
    tauri::async_runtime::handle().inner().clone()
}

#[cfg(unix)]
impl Server {
    fn start(app: &AppHandle) -> Result<Self, String> {
        let path = socket_path(&app.path().app_data_dir().map_err(|e| e.to_string())?);
        let (listener, lock, owner) = bind_socket(&path)?;
        let app = app.clone();
        let worker = tauri::async_runtime::spawn(async move {
            let Ok(listener) = UnixListener::from_std(listener) else {
                tracing::warn!("Could not start the Agent socket");
                return;
            };
            while let Ok((stream, _)) = listener.accept().await {
                if stream.peer_cred().is_ok_and(|peer| peer.uid() == owner) {
                    serve(stream, &app).await;
                }
            }
        });
        Ok(Self {
            path,
            worker,
            _lock: lock,
        })
    }
}

#[derive(Default)]
pub(crate) struct Bridge(Mutex<Option<Server>>);

impl Bridge {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Option<Server>>, String> {
        let mut server = self.0.lock().map_err(|_| "Agent access is unavailable")?;
        if server
            .as_ref()
            .is_some_and(|s| s.worker.inner().is_finished())
        {
            *server = None;
        }
        Ok(server)
    }

    pub(crate) fn restore(&self, app: &AppHandle, db: &Database) -> Result<(), String> {
        let mut server = self.lock()?;
        if server.is_some() {
            return Ok(());
        }
        let access = db.agent_access()?;
        if access.enabled {
            *server = Some(Server::start(app)?);
        }
        Ok(())
    }

    pub(crate) fn stop(&self) {
        if let Ok(mut server) = self.lock() {
            *server = None;
        }
    }
}

fn quote_argument(value: &str) -> String {
    if cfg!(windows) {
        format!("'{}'", value.replace('\'', "''"))
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

fn command_prefix() -> Result<String, String> {
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = executable
        .to_str()
        .ok_or("Agent command path is not UTF-8")?;
    Ok(agent_command_prefix(path))
}

/// Quote the executable for PowerShell on Windows and a POSIX shell on Unix.
pub fn agent_command_prefix(path: &str) -> String {
    let invoke = if cfg!(windows) { "& " } else { "" };
    format!("{invoke}{} agent", quote_argument(path))
}

#[tauri::command(async)]
pub(crate) fn get_agent_access(
    window: WebviewWindow,
    state: State<'_, AppState>,
    bridge: State<'_, Bridge>,
) -> Result<AccessStatus, String> {
    if window.label() != "main" {
        return Err("Open Agent Access in the main Waft window".into());
    }
    let server = bridge.lock()?;
    Ok(AccessStatus {
        access: state.db.agent_access()?,
        listening: server.is_some(),
        command: command_prefix()?,
    })
}

#[tauri::command(async)]
pub(crate) fn save_agent_access(
    window: WebviewWindow,
    state: State<'_, AppState>,
    bridge: State<'_, Bridge>,
    access: Access,
) -> Result<AccessStatus, String> {
    if window.label() != "main" {
        return Err("Open Agent Access in the main Waft window".into());
    }
    let command = command_prefix()?;
    let mut server = bridge.lock()?;
    if access.enabled {
        // Keep the old authorization if binding or persistence fails.
        let new_server = if server.is_none() {
            Some(Server::start(window.app_handle())?)
        } else {
            None
        };
        state.db.save_agent_access(&access)?;
        if new_server.is_some() {
            *server = new_server;
        }
    } else {
        state.db.save_agent_access(&access)?;
        *server = None;
    }
    Ok(AccessStatus {
        access,
        listening: server.is_some(),
        command,
    })
}

#[cfg(unix)]
async fn serve(mut stream: UnixStream, app: &AppHandle) {
    let mut bytes = Vec::new();
    let read = timeout(
        IO_TIMEOUT,
        (&mut stream)
            .take(MAX_REQUEST_BYTES as u64 + 1)
            .read_to_end(&mut bytes),
    )
    .await;
    if !matches!(read, Ok(Ok(_))) {
        bytes.clear();
    }
    let bytes = reply(&bytes, app).await;
    let _ = timeout(IO_TIMEOUT, stream.write_all(&bytes)).await;
}

async fn reply(bytes: &[u8], app: &AppHandle) -> Vec<u8> {
    let result = if bytes.len() <= MAX_REQUEST_BYTES {
        match serde_json::from_slice::<RequestFrame>(bytes) {
            Ok(frame) if frame.version == VERSION => dispatch(app, frame.request).await,
            Ok(_) => Err(Failure::new(
                "version_mismatch",
                "Use the Agent command from the running Waft installation.",
            )),
            Err(_) => Err(Failure::invalid()),
        }
    } else {
        Err(Failure::invalid())
    };
    serde_json::to_vec(&response(result)).unwrap_or_default()
}

async fn dispatch(app: &AppHandle, request: Request) -> Result<Value, Failure> {
    let handle = app.clone();
    let action = tauri::async_runtime::spawn_blocking(move || {
        let bridge = handle.state::<Bridge>();
        // Scope changes and draft writes take effect in the same order for every request.
        let server = bridge.lock().map_err(|_| Failure::busy())?;
        if server.is_none() {
            return Err(Failure::new(
                "disabled",
                "Enable Agent Access in Waft settings.",
            ));
        }
        mail::handle(&handle.state::<AppState>().db, request, |id| {
            handle
                .state::<compose_window::ComposeWindows>()
                .is_editing(id)
        })
    })
    .await
    .map_err(|_| Failure::busy())??;

    match action {
        mail::Action::Data(data) => Ok(data),
        mail::Action::Saved(data) => {
            let _ = app.emit("waftmail://data-changed", ());
            Ok(data)
        }
        mail::Action::Open(draft) => {
            let title = draft.subject.clone();
            let draft_id = draft.draft_id.clone();
            let mut payload = serde_json::to_value(draft).map_err(|_| Failure::busy())?;
            payload["mode"] = json!("reply");
            compose_window::open_compose_window(
                app.clone(),
                app.state(),
                app.state(),
                payload,
                title,
            )
            .await
            .map_err(|_| {
                Failure::new("window_error", "Open the draft from Waft's Drafts folder.")
            })?;
            Ok(json!({ "draftId": draft_id, "opened": true }))
        }
    }
}
