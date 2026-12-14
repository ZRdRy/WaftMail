//! The in-app update, as the desktop app runs it (src/hooks/useDesktopUpdater.ts, mounted in
//! App.tsx; the card and its notes dialog are DesktopUpdateCard.tsx, app/updater/view.rs here).
//!
//! - Where updates are supported (`desktop_update_target`, waftmail_core::updater::target: a
//!   Mac or 64-bit Windows, and a build with the updater's public key), the manifest is looked
//!   at 5 seconds after launch and then every hour, and from Settings › 关于 › 检查更新.
//! - A newer version is downloaded at once (the card says 正在下载更新…) and its signature
//!   checked; then the card offers 重启更新, which opens the notes first. A download or a
//!   signature that fails leaves 下载或验证失败，可以重新下载 and 重新下载.
//! - 重启更新 asks the manifest again (the update may have been withdrawn or replaced), closes
//!   the compose windows (each saves its draft, `closeComposeWindows`), takes the update gate
//!   (refused while a send or an account change runs: 正在发信或处理邮箱账号，请稍后重启更新),
//!   installs, and on macOS reopens the installed app once this copy has quit. Windows'
//!   installer restarts Waft itself.
//! - While it installs, the window takes no keys or clicks (`inert`, `useHotkeys(installing)`):
//!   the root drops its `MailWindow` key context, so none of the window's shortcuts apply, and
//!   a clear layer takes the pointer. The notes dialog stays usable, as its portal does.

mod demo;
mod e2e;
pub(crate) mod notes;
mod view;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{Context, FocusHandle, ScrollHandle, Window};
use waftmail_core::updater as core;

use super::toast::ToastKind;
use super::WaftApp;
use crate::i18n::Lang;

/// The version this copy is (`getVersion()`), which the manifest's must be newer than.
pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Looked for shortly after launch and then every hour (`AUTOMATIC_CHECK_INTERVAL`).
const FIRST_CHECK: Duration = Duration::from_secs(5);
const AUTOMATIC_CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// `NoticePhase`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Downloading,
    Ready,
    DownloadFailed,
    RestartRequired,
}

/// `UpdateNotice`: the update the card shows.
#[derive(Clone, Debug)]
pub(crate) struct Notice {
    pub version: String,
    /// The version it replaces.
    pub from: String,
    pub notes: Option<String>,
    /// The manifest's `history`, as received (notes::update_history).
    pub history: serde_json::Value,
    pub phase: Phase,
}

/// An update downloaded and checked, ready to install (`downloaded.current`).
struct Downloaded {
    update: core::Update,
    bytes: Arc<Vec<u8>>,
}

/// The notes dialog while it is open: when it opened (its entrance), its focus and scroll.
pub(crate) struct NotesDialog {
    opened: Instant,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

/// What the download has received: bytes so far, the length announced, the chunks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Progress {
    pub received: u64,
    pub total: Option<u64>,
    pub chunks: usize,
}

#[derive(Default)]
pub(crate) struct UpdaterState {
    /// `desktop_update_target`.
    target: Option<&'static str>,
    /// The screenshot demos: Settings › 关于 drawn as on a build with updates (its 检查更新).
    shown_supported: bool,
    pub(crate) notice: Option<Notice>,
    pub(crate) checking: bool,
    pub(crate) installing: bool,
    downloaded: Option<Downloaded>,
    /// A check or an install is under way (`operation.current`).
    operation: bool,
    /// 稍后: the card folds to its icon for this version (DesktopUpdateCard's `deferredVersion`).
    deferred_version: Option<String>,
    notes: Option<NotesDialog>,
    /// The download under way, or the last one.
    progress: Arc<Mutex<Progress>>,
    /// The screenshot demos: the spinners stand still, as the reference stops them.
    still_spin: bool,
    /// The end-to-end run: the quit after an install waits for it (app/updater/e2e.rs).
    hold_quit: bool,
    quit_held: bool,
}

impl UpdaterState {
    pub(crate) fn new() -> Self {
        Self { target: core::target(), ..Default::default() }
    }

    /// `updater.supported`: Settings › 关于 shows 检查更新.
    pub(crate) fn supported(&self) -> bool {
        self.target.is_some() || self.shown_supported
    }

    /// The root drops `MailWindow` while an update installs, so none of the window's keys apply.
    pub(crate) fn key_context(&self) -> Option<&'static str> {
        self.installing.then_some("UpdateInstalling")
    }

    pub(crate) fn progress(&self) -> Progress {
        *self.progress.lock().unwrap()
    }
}

/// The language `updateHistory` is given (`useUiLanguage()`).
fn language_tag(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhCn => "zh-CN",
        Lang::ZhHant => "zh-Hant",
        Lang::En => "en",
        Lang::Ja => "ja",
        Lang::Fr => "fr",
        Lang::Es => "es",
    }
}

/// What 重启更新 ended with, besides an error.
enum Outcome {
    /// The manifest no longer offers this package.
    Withdrawn,
    /// A compose window is still open (a file being read, a save that failed).
    DraftsOpen,
    /// A send or an account change holds the gate.
    Busy,
    /// Installed; on macOS this copy restarts into it.
    Installed(Option<core::Installed>),
}

impl WaftApp {
    /// The checks at launch and every hour, where updates are supported. The Settings
    /// screenshots show 检查更新 as the desktop's do.
    pub(super) fn start_updater(&mut self, demo: Option<&str>, cx: &mut Context<Self>) {
        if demo.is_some_and(|d| d.starts_with("settings")) {
            self.updater.shown_supported = true;
        }
        if self.updater.target.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK).await;
            let _ = this.update(cx, |app, cx| app.check_for_update(false, cx));
        })
        .detach();
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(AUTOMATIC_CHECK_INTERVAL).await;
            if this.update(cx, |app, cx| app.check_for_update(false, cx)).is_err() {
                break;
            }
        })
        .detach();
    }

    /// `checkForUpdate(manual)`: asks the manifest; a newer version is downloaded and checked
    /// at once. `manual` (检查更新, 重新下载) says how it went in a toast.
    pub(crate) fn check_for_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        let Some(target) = self.updater.target else { return };
        if self.updater.operation {
            return;
        }
        if self.updater.notice.as_ref().is_some_and(|n| n.phase == Phase::RestartRequired) {
            if manual {
                self.toast(ToastKind::Info, self.lang.t("更新已安装，请在侧栏重启 Waft"), None, cx);
            }
            return;
        }
        self.updater.operation = true;
        self.updater.checking = true;
        cx.notify();
        let check = core::check(CURRENT_VERSION, CHECK_TIMEOUT);
        cx.spawn(async move |this, cx| {
            let result = check.await;
            let next = this.update(cx, |app, cx| app.update_checked(result, manual, target, cx)).ok().flatten();
            if let Some(next) = next {
                let progress = this.update(cx, |app, _| app.updater.progress.clone()).ok();
                let download = next.download(
                    DOWNLOAD_TIMEOUT,
                    Box::new(move |chunk, total| {
                        if let Some(progress) = &progress {
                            let mut p = progress.lock().unwrap();
                            p.received += chunk as u64;
                            p.total = total;
                            p.chunks += 1;
                        }
                    }),
                );
                let bytes = download.await;
                let _ = this.update(cx, |app, cx| app.update_downloaded(next, bytes, manual, cx));
            }
            let _ = this.update(cx, |app, cx| {
                app.updater.operation = false;
                app.updater.checking = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// The manifest's answer: the update to download, if there is a new one.
    fn update_checked(
        &mut self,
        result: waftmail_core::Result<Option<core::Update>>,
        manual: bool,
        target: &str,
        cx: &mut Context<Self>,
    ) -> Option<core::Update> {
        let next = match result {
            Ok(next) => next,
            Err(e) => {
                eprintln!("[updater] the check failed: {}", e.message());
                if manual {
                    self.toast(ToastKind::Error, self.lang.t("无法检查更新，请稍后重试"), None, cx);
                }
                return None;
            }
        };
        if let (Some(current), Some(next)) = (&self.updater.downloaded, &next) {
            if current.update.same_package(next, target) {
                if manual {
                    self.toast(ToastKind::Info, self.lang.t("更新已下载，可在侧栏重启更新"), None, cx);
                }
                return None;
            }
        }
        self.updater.downloaded = None;
        let Some(next) = next else {
            self.updater.notice = None;
            if manual {
                self.toast(ToastKind::Success, self.lang.t("Waft 已是最新版本"), None, cx);
            }
            cx.notify();
            return None;
        };
        self.updater.notice = Some(Notice {
            version: next.version.clone(),
            from: next.current_version.clone(),
            notes: next.notes.clone(),
            history: next.raw_json.get("history").cloned().unwrap_or_default(),
            phase: Phase::Downloading,
        });
        *self.updater.progress.lock().unwrap() = Progress::default();
        cx.notify();
        Some(next)
    }

    fn update_downloaded(&mut self, next: core::Update, bytes: waftmail_core::Result<Vec<u8>>, manual: bool, cx: &mut Context<Self>) {
        let phase = match bytes {
            Ok(bytes) => {
                self.updater.downloaded = Some(Downloaded { update: next.clone(), bytes: Arc::new(bytes) });
                if manual {
                    self.toast(ToastKind::Info, self.lang.t("更新已下载，可在侧栏重启更新"), None, cx);
                }
                Phase::Ready
            }
            Err(e) => {
                eprintln!("[updater] the download failed: {}", e.message());
                Phase::DownloadFailed
            }
        };
        self.updater.notice = Some(Notice {
            version: next.version.clone(),
            from: next.current_version.clone(),
            notes: next.notes.clone(),
            history: next.raw_json.get("history").cloned().unwrap_or_default(),
            phase,
        });
        cx.notify();
    }

    /// `restartToUpdate`: the downloaded update installed, then Waft restarted into it.
    pub(crate) fn restart_to_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.updater.target else { return };
        let Some(notice) = self.updater.notice.clone() else { return };
        if self.updater.operation {
            return;
        }
        let candidate = self.updater.downloaded.as_ref().map(|d| (d.update.clone(), d.bytes.clone()));
        if candidate.is_none() && notice.phase != Phase::RestartRequired {
            return;
        }
        self.updater.operation = true;
        self.updater.installing = true;
        // `inert`: whatever had the keyboard in the window lets go of it.
        window.focus(&self.focus, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut reserved = false;
            let outcome = install(&this, cx, target, candidate, &mut reserved).await;
            let restart = match outcome {
                Ok(Outcome::Installed(installed)) => Some(installed),
                Ok(other) => {
                    let _ = this.update(cx, |app, cx| {
                        let lang = app.lang;
                        match other {
                            Outcome::Withdrawn => {
                                app.updater.downloaded = None;
                                app.updater.notice = None;
                                app.toast(ToastKind::Info, lang.t("这次更新已撤回或更换，请重新检查"), None, cx);
                            }
                            Outcome::DraftsOpen => app.toast(ToastKind::Info, lang.t("请等草稿或附件处理完成后再重启"), None, cx),
                            Outcome::Busy => app.toast(ToastKind::Info, lang.t("正在发信或处理邮箱账号，请稍后重启更新"), None, cx),
                            Outcome::Installed(_) => {}
                        }
                    });
                    None
                }
                Err(e) => {
                    eprintln!("[updater] the install failed: {e}");
                    let _ = this.update(cx, |app, cx| {
                        app.toast(ToastKind::Error, app.lang.t("更新未完成，请重试或从发布页下载"), None, cx)
                    });
                    None
                }
            };
            // Windows is restarted by its installer, which is running now: this copy quits at
            // once. On macOS Waft restarts itself, in front (`restart_after_update`).
            let quit = match restart {
                Some(Some(core::Installed::InstallerStarted)) => true,
                Some(_) if target.starts_with("darwin-") => {
                    #[cfg(target_os = "macos")]
                    if !core::restart_after_update() {
                        relaunch();
                    }
                    true
                }
                _ => false,
            };
            if reserved {
                core::release();
            }
            let _ = this.update(cx, |app, cx| {
                app.updater.operation = false;
                app.updater.installing = false;
                if quit {
                    if app.updater.hold_quit {
                        app.updater.quit_held = true;
                    } else {
                        cx.quit();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 稍后: the card folds to its icon for this version, the dialog closes.
    pub(crate) fn defer_update(&mut self, cx: &mut Context<Self>) {
        self.updater.notes = None;
        self.updater.deferred_version = self.updater.notice.as_ref().map(|n| n.version.clone());
        cx.notify();
    }

    pub(crate) fn open_update_notes(&mut self, cx: &mut Context<Self>) {
        if self.updater.notes.is_none() {
            self.updater.notes = Some(NotesDialog { opened: Instant::now(), focus: cx.focus_handle(), scroll: ScrollHandle::new() });
        }
        cx.notify();
    }

    pub(crate) fn close_update_notes(&mut self, cx: &mut Context<Self>) {
        self.updater.notes = None;
        cx.notify();
    }

    /// The card's and the dialog's main button: 重新下载 checks again, anything else installs.
    fn run_update_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.updater.notice.as_ref().is_some_and(|n| n.phase == Phase::DownloadFailed) {
            self.check_for_update(true, cx);
        } else {
            self.restart_to_update(window, cx);
        }
    }

    /// `openReleases`: the releases page, where every version can be downloaded.
    fn open_releases(&mut self, cx: &mut Context<Self>) {
        match core::releases_page() {
            Some(url) => cx.open_url(&url),
            None => self.toast(ToastKind::Error, self.lang.t("无法打开发布页"), None, cx),
        }
    }
}

/// `restartToUpdate`'s steps up to the restart.
async fn install(
    this: &gpui::WeakEntity<WaftApp>,
    cx: &mut gpui::AsyncApp,
    target: &'static str,
    candidate: Option<(core::Update, Arc<Vec<u8>>)>,
    reserved: &mut bool,
) -> Result<Outcome, String> {
    if let Some((update, _)) = &candidate {
        let offered = core::check(CURRENT_VERSION, CHECK_TIMEOUT).await.map_err(|e| e.message().to_owned())?;
        if !offered.is_some_and(|offered| update.same_package(&offered, target)) {
            return Ok(Outcome::Withdrawn);
        }
    }
    // `closeComposeWindows`: each saves its draft and closes, as when closed by hand.
    let closing = cx.update(crate::compose::close_all_windows);
    if !closing.await {
        return Ok(Outcome::DraftsOpen);
    }
    *reserved = core::reserve().map_err(|e| e.message().to_owned())?;
    if !*reserved {
        return Ok(Outcome::Busy);
    }
    let Some((update, bytes)) = candidate else {
        return Ok(Outcome::Installed(None));
    };
    let installed = cx
        .background_executor()
        .spawn(async move { update.install(&bytes) })
        .await
        .map_err(|e| e.message().to_owned())?;
    let _ = this.update(cx, |app, cx| {
        app.updater.downloaded = None;
        if let Some(notice) = app.updater.notice.as_mut() {
            notice.phase = Phase::RestartRequired;
        }
        cx.notify();
    });
    Ok(Outcome::Installed(Some(installed)))
}

/// Tauri's `request_restart`, where the helper that reopens the installed app could not be
/// started: this program started again, with the same arguments.
#[cfg(target_os = "macos")]
fn relaunch() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(std::env::args_os().skip(1)).spawn();
    }
}
