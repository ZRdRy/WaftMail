//! The part of Tauri's API that the desktop app's mail code calls, so that code can be
//! compiled unchanged in the native client (`waftmail-core` depends on this crate under the
//! name `tauri`). This is not Tauri: there is no window, webview or IPC here.
//!
//! | Tauri | Here |
//! | --- | --- |
//! | `AppHandle` | one per open mail database; holds the data directory, managed state, event listeners and the URL opener |
//! | `Emitter::emit(event, payload)` | serializes the payload to JSON and calls every listener added with [`AppHandle::listen_any`] |
//! | `Manager::{manage, state, try_state, path}` | a type map of managed state; `path().app_data_dir()` is the directory given to [`AppHandle::new`]; `path().download_dir()` the user's Downloads folder, or the one set with [`PathResolver::set_download_dir`] |
//! | `State<'_, T>` | a shared reference to managed state |
//! | `async_runtime::{spawn, spawn_blocking, block_on, JoinHandle}` | one process-wide multi-thread tokio runtime, created on first use, as Tauri's default runtime is |
//! | `tauri_plugin_opener::OpenerExt` | [`OpenerExt::opener`]: opens `http(s)`/`mailto` URLs in the default browser (`open`, `xdg-open`, `rundll32 url.dll`), or hands them to a function set with [`Opener::set_handler`]; opens files with their default app the same way (`open_path`), or hands them to [`Opener::set_path_handler`] |
//! | `ipc::Channel<T>` | [`ipc::Channel`]: `send` calls a function of the native client's (the AI commands stream their answers through it) |
//!
//! The listeners run on the thread that emits (usually a mail runtime worker): keep them
//! short, e.g. send the event into a channel.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use serde::Serialize;

/// An error from this layer (a payload that cannot be serialized, a failed task, a URL the
/// opener refuses or cannot open). Shown to users through the desktop code's `to_string()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

type Listener = Arc<dyn Fn(&str, &serde_json::Value) + Send + Sync>;

/// Identifies a listener added with [`AppHandle::listen_any`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EventId(u64);

struct Inner {
    paths: PathResolver,
    states: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    listeners: RwLock<Vec<(EventId, Listener)>>,
    next_listener: AtomicU64,
    opener: Opener,
}

/// Stands in for `tauri::AppHandle`: cheap to clone, shared between threads.
#[derive(Clone)]
pub struct AppHandle {
    inner: Arc<Inner>,
}

impl fmt::Debug for AppHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppHandle").field("app_data_dir", &self.inner.paths.app_data_dir).finish()
    }
}

impl AppHandle {
    /// A handle whose `path().app_data_dir()` is `app_data_dir` (where the desktop keeps
    /// `waftmail.sqlite`, `attachments/` and `staged-attachments/`).
    pub fn new(app_data_dir: impl Into<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Inner {
                paths: PathResolver { app_data_dir: app_data_dir.into(), download_dir: RwLock::new(None) },
                states: RwLock::new(HashMap::new()),
                listeners: RwLock::new(Vec::new()),
                next_listener: AtomicU64::new(1),
                opener: Opener::default(),
            }),
        }
    }

    /// Calls `listener` with the name and JSON payload of every event emitted from now on,
    /// on the emitting thread.
    pub fn listen_any(&self, listener: impl Fn(&str, &serde_json::Value) + Send + Sync + 'static) -> EventId {
        let id = EventId(self.inner.next_listener.fetch_add(1, Ordering::Relaxed));
        self.inner.listeners.write().unwrap_or_else(|e| e.into_inner()).push((id, Arc::new(listener)));
        id
    }

    /// Removes a listener; nothing happens if it is already gone.
    pub fn unlisten(&self, id: EventId) {
        self.inner.listeners.write().unwrap_or_else(|e| e.into_inner()).retain(|(listener, _)| *listener != id);
    }
}

/// `tauri::Emitter`: sends an event to whoever listens.
pub trait Emitter {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<()>;
}

impl Emitter for AppHandle {
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) -> Result<()> {
        let payload = serde_json::to_value(&payload).map_err(|e| Error(e.to_string()))?;
        // Called outside the lock, so a listener may add or remove listeners.
        let listeners: Vec<Listener> =
            self.inner.listeners.read().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, l)| l.clone()).collect();
        for listener in listeners {
            listener(event, &payload);
        }
        Ok(())
    }
}

/// `tauri::Manager`: managed state and the app's directories.
pub trait Manager {
    /// Adds state of type `T` unless there already is some; returns whether it was added.
    fn manage<T: Send + Sync + 'static>(&self, state: T) -> bool;
    /// The managed `T`. Panics when there is none, as Tauri does.
    fn state<T: Send + Sync + 'static>(&self) -> State<'_, T>;
    fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'_, T>>;
    fn path(&self) -> &PathResolver;
}

impl Manager for AppHandle {
    fn manage<T: Send + Sync + 'static>(&self, state: T) -> bool {
        let mut states = self.inner.states.write().unwrap_or_else(|e| e.into_inner());
        if states.contains_key(&TypeId::of::<T>()) {
            return false;
        }
        states.insert(TypeId::of::<T>(), Arc::new(state));
        true
    }

    fn state<T: Send + Sync + 'static>(&self) -> State<'_, T> {
        self.try_state().unwrap_or_else(|| {
            panic!("state not managed for type {}; call manage() first", std::any::type_name::<T>())
        })
    }

    fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'_, T>> {
        let states = self.inner.states.read().unwrap_or_else(|e| e.into_inner());
        let state = states.get(&TypeId::of::<T>())?.clone().downcast::<T>().ok()?;
        Some(State { state, borrow: PhantomData })
    }

    fn path(&self) -> &PathResolver {
        &self.inner.paths
    }
}

/// `tauri::State`: managed state handed to a command.
pub struct State<'r, T: Send + Sync + 'static> {
    state: Arc<T>,
    borrow: PhantomData<&'r T>,
}

impl<T: Send + Sync + 'static> State<'_, T> {
    pub fn inner(&self) -> &T {
        &self.state
    }
}

impl<T: Send + Sync + 'static> Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.state
    }
}

impl<T: Send + Sync + 'static> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        Self { state: self.state.clone(), borrow: PhantomData }
    }
}

/// `tauri::path::PathResolver`, with the directories the desktop's commands ask for.
#[derive(Debug)]
pub struct PathResolver {
    app_data_dir: PathBuf,
    /// Where [`PathResolver::download_dir`] points instead of the user's Downloads folder.
    download_dir: RwLock<Option<PathBuf>>,
}

impl PathResolver {
    pub fn app_data_dir(&self) -> Result<PathBuf> {
        Ok(self.app_data_dir.clone())
    }

    /// The user's Downloads folder, as Tauri finds it (`dirs::download_dir()`: `~/Downloads`
    /// on macOS, `XDG_DOWNLOAD_DIR` on Linux, the Downloads known folder on Windows), or the
    /// directory set with [`PathResolver::set_download_dir`].
    pub fn download_dir(&self) -> Result<PathBuf> {
        if let Some(dir) = self.download_dir.read().unwrap_or_else(|e| e.into_inner()).clone() {
            return Ok(dir);
        }
        dirs::download_dir().ok_or_else(|| Error::new("unknown path"))
    }

    /// Saves (attachments, exported mail) go to `dir` instead of the user's Downloads folder,
    /// e.g. a scratch directory in tests; `None` goes back to the Downloads folder.
    pub fn set_download_dir(&self, dir: Option<PathBuf>) {
        *self.download_dir.write().unwrap_or_else(|e| e.into_inner()) = dir;
    }
}

/// `tauri::async_runtime`: one tokio runtime for the whole process, made on first use.
pub mod async_runtime {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::OnceLock;
    use std::task::{Context, Poll};

    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

    fn runtime() -> &'static tokio::runtime::Runtime {
        RUNTIME.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("waftmail-mail")
                .build()
                .expect("start the mail runtime")
        })
    }

    /// A handle to the runtime, for code that needs one (e.g. to enter it).
    pub fn handle() -> tokio::runtime::Handle {
        runtime().handle().clone()
    }

    /// A task spawned with [`spawn`] or [`spawn_blocking`]. Awaiting it gives the task's
    /// result, or an error if it panicked or was aborted. It can be awaited from any
    /// executor, not only from tokio.
    #[derive(Debug)]
    pub struct JoinHandle<T>(tokio::task::JoinHandle<T>);

    impl<T> JoinHandle<T> {
        pub fn inner(&self) -> &tokio::task::JoinHandle<T> {
            &self.0
        }

        pub fn abort(&self) {
            self.0.abort();
        }
    }

    impl<T> Future for JoinHandle<T> {
        type Output = crate::Result<T>;
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            Pin::new(&mut self.0).poll(cx).map(|result| result.map_err(|e| crate::Error(e.to_string())))
        }
    }

    pub fn spawn<F>(task: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        JoinHandle(runtime().spawn(task))
    }

    pub fn spawn_blocking<F, R>(task: F) -> JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        JoinHandle(runtime().spawn_blocking(task))
    }

    /// Runs `task` to completion on the mail runtime, blocking this thread. Not from inside
    /// the runtime.
    pub fn block_on<F: Future>(task: F) -> F::Output {
        runtime().block_on(task)
    }
}

type UrlHandler = Arc<dyn Fn(&str) -> std::io::Result<()> + Send + Sync>;
type PathHandler = Arc<dyn Fn(&std::path::Path) -> std::io::Result<()> + Send + Sync>;

/// `tauri_plugin_opener::Opener`: opens links and files outside the app.
#[derive(Default)]
pub struct Opener {
    handler: RwLock<Option<UrlHandler>>,
    path_handler: RwLock<Option<PathHandler>>,
}

impl Opener {
    /// Opens `url` in the default browser (`with`, a specific program, is not supported and
    /// must be `None`). Only `https`, `http` and `mailto` URLs are opened.
    pub fn open_url(&self, url: impl Into<String>, with: Option<impl Into<String>>) -> Result<()> {
        let url = url.into();
        if with.is_some() {
            return Err(Error::new("opening a URL with a chosen program is not supported"));
        }
        let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase()).unwrap_or_default();
        if !matches!(scheme.as_str(), "https" | "http" | "mailto") {
            return Err(Error::new(format!("not an http(s) or mailto URL: {scheme}")));
        }
        let handler = self.handler.read().unwrap_or_else(|e| e.into_inner()).clone();
        match handler {
            Some(handler) => handler(&url),
            None => open_in_default_browser(&url),
        }
        .map_err(|e| Error(e.to_string()))
    }

    /// Hands every URL to `handler` instead of the system browser (the UI can open it its own
    /// way; tests can follow it themselves). `None` goes back to the system browser.
    pub fn set_handler(&self, handler: Option<Arc<dyn Fn(&str) -> std::io::Result<()> + Send + Sync>>) {
        *self.handler.write().unwrap_or_else(|e| e.into_inner()) = handler;
    }

    /// Opens a file with the app the system has for it (`with`, a specific program, is not
    /// supported and must be `None`), as the plugin's `open_path` does: `open` on macOS,
    /// `xdg-open` on Linux, the shell's file handler on Windows.
    pub fn open_path(&self, path: impl Into<String>, with: Option<impl Into<String>>) -> Result<()> {
        if with.is_some() {
            return Err(Error::new("opening a file with a chosen program is not supported"));
        }
        let path = std::path::PathBuf::from(path.into());
        let handler = self.path_handler.read().unwrap_or_else(|e| e.into_inner()).clone();
        match handler {
            Some(handler) => handler(&path),
            None => open_with_system(path.as_os_str()),
        }
        .map_err(|e| Error(e.to_string()))
    }

    /// Hands every file [`Opener::open_path`] is asked to open to `handler` instead of the
    /// system (tests record what would have been opened). `None` goes back to the system.
    pub fn set_path_handler(&self, handler: Option<PathHandler>) {
        *self.path_handler.write().unwrap_or_else(|e| e.into_inner()) = handler;
    }
}

/// Starts the platform's "open this URL" command without a shell, so the URL is passed as a
/// single argument and nothing in it is interpreted.
fn open_in_default_browser(url: &str) -> std::io::Result<()> {
    open_with_system(std::ffi::OsStr::new(url))
}

/// Hands a URL or a file path to the platform's "open" command (the default browser, or the
/// file's default app), as one argument, without a shell.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn open_with_system(target: &std::ffi::OsStr) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = std::process::Command::new("xdg-open");
    let mut child = command
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // Reap the launcher so it does not linger as a zombie; it exits as soon as the browser
    // (or app) has the URL (or file).
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// A phone has no such command: the app opens links and files itself ([`Opener::set_handler`],
/// [`Opener::set_path_handler`]).
#[cfg(any(target_os = "ios", target_os = "android"))]
fn open_with_system(_target: &std::ffi::OsStr) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// `tauri_plugin_opener::OpenerExt`.
pub trait OpenerExt {
    fn opener(&self) -> &Opener;
}

impl OpenerExt for AppHandle {
    fn opener(&self) -> &Opener {
        &self.inner.opener
    }
}

/// `tauri::ipc`: the channel a command streams to the window through (the AI answers as the
/// model writes them). Here it hands each message to a function of the native client's.
pub mod ipc {
    use std::sync::Arc;

    /// `tauri::ipc::Channel<T>`: every [`send`](Channel::send) calls the function given to
    /// [`Channel::new`] on the sending thread.
    pub struct Channel<T> {
        on_message: Arc<dyn Fn(T) + Send + Sync>,
    }

    impl<T> Channel<T> {
        pub fn new(on_message: impl Fn(T) + Send + Sync + 'static) -> Self {
            Self { on_message: Arc::new(on_message) }
        }

        pub fn send(&self, message: T) -> super::Result<()> {
            (self.on_message)(message);
            Ok(())
        }
    }

    impl<T> Clone for Channel<T> {
        fn clone(&self) -> Self {
            Self { on_message: self.on_message.clone() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_reach_listeners_as_json_until_removed() {
        let app = AppHandle::new("/nonexistent");
        let heard = Arc::new(RwLock::new(Vec::new()));
        let sink = heard.clone();
        let id = app.listen_any(move |event, payload| sink.write().unwrap().push((event.to_owned(), payload.clone())));
        app.emit("waftmail://data-changed", ()).unwrap();
        app.emit("waftmail://sync-status", serde_json::json!({"state": "idle"})).unwrap();
        app.unlisten(id);
        app.emit("waftmail://data-changed", ()).unwrap();
        let heard = heard.read().unwrap();
        assert_eq!(heard.len(), 2);
        assert_eq!(heard[0], ("waftmail://data-changed".into(), serde_json::Value::Null));
        assert_eq!(heard[1].1["state"], "idle");
    }

    #[test]
    fn managed_state_is_kept_once_and_shared() {
        let app = AppHandle::new("/data");
        assert!(app.manage(5_u32));
        assert!(!app.manage(6_u32));
        assert_eq!(*app.state::<u32>(), 5);
        assert!(app.try_state::<String>().is_none());
        assert_eq!(app.path().app_data_dir().unwrap(), PathBuf::from("/data"));
    }

    #[test]
    fn tasks_run_on_the_shared_runtime_and_report_panics() {
        let value = async_runtime::block_on(async { async_runtime::spawn(async { 7 }).await.unwrap() });
        assert_eq!(value, 7);
        let failed = async_runtime::block_on(async_runtime::spawn_blocking(|| panic!("boom")));
        assert!(failed.is_err());
    }

    #[test]
    fn the_opener_only_hands_web_and_mail_links_to_the_handler() {
        let app = AppHandle::new("/data");
        let opened = Arc::new(RwLock::new(Vec::new()));
        let sink = opened.clone();
        app.opener().set_handler(Some(Arc::new(move |url: &str| {
            sink.write().unwrap().push(url.to_owned());
            Ok(())
        })));
        app.opener().open_url("https://login.example.invalid/authorize?a=1&b=2", None::<&str>).unwrap();
        assert!(app.opener().open_url("file:///etc/passwd", None::<&str>).is_err());
        assert!(app.opener().open_url("https://example.invalid", Some("firefox")).is_err());
        assert_eq!(*opened.read().unwrap(), vec!["https://login.example.invalid/authorize?a=1&b=2".to_owned()]);
    }

    #[test]
    fn files_go_to_the_path_handler_and_downloads_where_set() {
        let app = AppHandle::new("/data");
        let opened = Arc::new(RwLock::new(Vec::new()));
        let sink = opened.clone();
        app.opener().set_path_handler(Some(Arc::new(move |path: &std::path::Path| {
            sink.write().unwrap().push(path.to_path_buf());
            Ok(())
        })));
        app.opener().open_path("/data/attachments/report.pdf", None::<&str>).unwrap();
        assert!(app.opener().open_path("/data/x.txt", Some("TextEdit")).is_err());
        assert_eq!(*opened.read().unwrap(), vec![PathBuf::from("/data/attachments/report.pdf")]);

        app.path().set_download_dir(Some(PathBuf::from("/scratch/downloads")));
        assert_eq!(app.path().download_dir().unwrap(), PathBuf::from("/scratch/downloads"));
        app.path().set_download_dir(None);
        assert_eq!(app.path().download_dir().ok(), dirs::download_dir());
    }
}
