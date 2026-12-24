//! New-mail notifications, as src-tauri/src/mail_notifications.rs shows them. The mail code
//! decides (waftmail-core's `mail_notifications::announce`, compiled from the desktop's): only
//! new unread inbox mail, at most one notification per sync round with the round's count,
//! only with 新邮件通知 on and no Waft window in use, in the interface language. This shows it:
//! title "Waft", the desktop's sentence, the default sound, and a click opens the conversation
//! of the letter that came last in the main window (the desktop's notification opens the app
//! only). With 显示新邮件详情 on, and the app not locked, it says who wrote and about what.
//!
//! The notification centre is reached through a [`Notifier`]: the system's (macOS:
//! UserNotifications, which needs an app bundle; without one, nothing is shown and the
//! permission reads 无法读取系统通知状态, as on the desktop), or, with `WAFT_NOTIFY_LOG=<file>`,
//! one that writes each notification to that file and asks nothing of the system.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, AppContext, Entity, Window};
use waftmail_core::NewMail;

use super::{send, SystemEvent};
use crate::app::WaftApp;

/// The notification permission, as permission.m reads it (`NotificationPermissionState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    NotDetermined,
    Denied,
    Allowed,
    Quiet,
    NoBanners,
    NoSound,
    Unknown,
    Unsupported,
}

impl Permission {
    /// `NotificationPermissionState` as the app names it.
    pub fn parse(name: &str) -> Option<Permission> {
        Some(match name {
            "notDetermined" => Permission::NotDetermined,
            "denied" => Permission::Denied,
            "allowed" => Permission::Allowed,
            "quiet" => Permission::Quiet,
            "noBanners" => Permission::NoBanners,
            "noSound" => Permission::NoSound,
            "unknown" => Permission::Unknown,
            "unsupported" => Permission::Unsupported,
            _ => return None,
        })
    }

    /// permission.m's `WaftPermission` value.
    pub fn from_code(code: i32) -> Permission {
        match code {
            1 => Permission::NotDetermined,
            2 => Permission::Denied,
            3 => Permission::Allowed,
            4 => Permission::Quiet,
            5 => Permission::NoBanners,
            6 => Permission::NoSound,
            _ => Permission::Unknown,
        }
    }

    /// `permissionLabel` (NotificationPermissionRow.tsx), the source text.
    pub fn label(self) -> &'static str {
        match self {
            Permission::NotDetermined => "允许系统通知，Waft 最小化时也能提醒你收新邮件。",
            Permission::Denied => "系统已关闭 Waft 的通知",
            Permission::Allowed => "系统已允许 Waft 发送通知",
            Permission::NoBanners => "系统已关闭通知横幅",
            Permission::NoSound => "系统已关闭通知声音",
            Permission::Quiet => "系统已关闭通知横幅和声音",
            Permission::Unknown | Permission::Unsupported => "无法读取系统通知状态",
        }
    }
}

/// Whether macOS shows the count on the Dock icon (shell.m's `waft_native_badge_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeState {
    Unknown,
    /// macOS hasn't asked the user about Waft's notifications, which the count belongs to.
    NotAsked,
    /// Waft's notifications, or 标记应用程序图标 among them, are off in System Settings.
    Off,
    Shown,
}

impl BadgeState {
    pub fn from_code(code: i32) -> BadgeState {
        match code {
            1 => BadgeState::NotAsked,
            2 => BadgeState::Off,
            3 => BadgeState::Shown,
            _ => BadgeState::Unknown,
        }
    }

    /// Under 在程序坞图标上显示未读数 while it is on: what still has to be allowed, if anything.
    pub fn note(state: Option<BadgeState>) -> &'static str {
        match state {
            Some(BadgeState::NotAsked) => "先允许 Waft 的系统通知，macOS 才会显示这个数字",
            Some(BadgeState::Off) => "macOS 还没放行：点上方“打开系统通知设置”，打开“标记应用程序图标”",
            _ => "只计收件箱里的未读邮件，全部读完后数字会消失",
        }
    }
}

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// The conversation a click opens.
    pub thread: Option<String>,
}

/// The notification centre.
pub trait Notifier: Send + Sync {
    fn deliver(&self, notice: &Notice, done: Box<dyn FnOnce(Result<(), String>) + Send>);
    /// The permission; with `request`, the system asks the user first.
    fn permission(&self, request: bool, done: Box<dyn FnOnce(Permission) + Send>);
    /// Whether macOS shows the count on the Dock icon. Elsewhere there is none.
    fn badge_state(&self, done: Box<dyn FnOnce(BadgeState) + Send>) {
        done(BadgeState::Unknown);
    }
    /// 打开系统通知设置.
    fn open_settings(&self) -> Result<(), String>;
}

/// The notification for `news`: its details when it has them and the app is not `locked`,
/// else "Waft" and the desktop's sentence in the interface language. A click opens the
/// conversation it is about, or `newest_unread` when that isn't known.
pub fn notice_for(news: &NewMail, newest_unread: Option<String>, locked: bool) -> Notice {
    let thread = news.thread.clone().or(newest_unread);
    match news.details.as_ref().filter(|_| !locked) {
        Some(details) => Notice { title: details.title.clone(), body: details.body.clone(), thread },
        None => Notice { title: "Waft".into(), body: news.text.clone(), thread },
    }
}

/// The newest unread conversation in the unified Inbox. Reads the database.
pub(super) fn newest_unread(core: &waftmail_core::Core) -> Option<String> {
    let query = waftmail_core::ThreadQuery { only_unread: true, limit: 1, ..waftmail_core::ThreadQuery::role("inbox") };
    core.list_threads(&query).ok()?.into_iter().next().map(|t| t.id)
}

/// The unread line of the menu bar item's menu: its newest unread conversation, as a click on
/// a notification opens one. Only the window when there is none after all.
pub fn open_newest_unread(cx: &mut App) {
    let core = cx.try_global::<super::System>().and_then(|system| system.core.clone());
    cx.background_spawn(async move { send(SystemEvent::OpenConversation(core.as_ref().and_then(newest_unread))) }).detach();
}

/// The mail code asked for a notification: shown unless a Waft window is in front. The mail
/// code only knows about the main window; a compose window in front counts too, as on the
/// desktop (`is_any_window_in_use`).
pub fn announce(news: NewMail, cx: &mut App) {
    if waft_in_front(cx) {
        return;
    }
    let Some(system) = cx.try_global::<super::System>() else { return };
    let notifier = system.notifier.clone();
    let core = system.core.clone();
    let locked = crate::app::lock::locked(cx);
    cx.background_spawn(async move {
        let newest = if news.thread.is_none() { core.as_ref().and_then(newest_unread) } else { None };
        let notice = notice_for(&news, newest, locked);
        notifier.deliver(
            &notice,
            Box::new(|result| {
                if let Err(e) = result {
                    eprintln!("[waftmail-native] 新邮件通知发送失败: {e}");
                }
            }),
        );
    })
    .detach();
}

/// Whether a Waft window is in front, for [`announce`]: the system's answer, unless a test
/// has said (`System::front`) so that the rule can be checked without winning the focus from
/// other apps (macOS may keep another app in front of one started from a terminal).
pub fn waft_in_front(cx: &App) -> bool {
    match cx.try_global::<super::System>().and_then(|s| s.front) {
        Some(front) => front,
        // The main window closed to the background is not in front, even where Windows keeps
        // it as the active window (window::main_hidden).
        None => cx.active_window().is_some_and(|active| {
            !(super::window::main_hidden(cx) && super::main_window(cx).is_some_and(|main| gpui::AnyWindowHandle::from(main.handle) == active))
        }),
    }
}

#[cfg(target_os = "macos")]
extern "C" fn clicked(thread: *const std::ffi::c_char) {
    let id = (!thread.is_null())
        .then(|| unsafe { std::ffi::CStr::from_ptr(thread) }.to_string_lossy().into_owned())
        .filter(|id| !id.is_empty());
    send(SystemEvent::OpenConversation(id));
}

/// Listens for clicks on notifications (only in an app bundle on macOS).
pub fn listen() {
    #[cfg(target_os = "macos")]
    if std::env::var_os("WAFT_NOTIFY_LOG").is_none() {
        super::macos::notifications_listen(clicked);
    }
}

/// Reads the permission again (Settings shows it), as the app does when its window comes to
/// the front.
pub fn refresh_permission(cx: &mut App) {
    let Some(system) = cx.try_global::<super::System>() else { return };
    let notifier = system.notifier.clone();
    notifier.permission(false, Box::new(|state| send(SystemEvent::Permission(state))));
    if system.settings.dock_badge {
        system.notifier.badge_state(Box::new(|state| send(SystemEvent::BadgeState(state))));
    }
}

/// 在程序坞图标上显示未读数 was turned on: macOS asks about Waft's notifications if it hasn't yet,
/// since the count belongs to them.
pub fn badge_turned_on(cx: &mut App) {
    let Some(system) = cx.try_global::<super::System>() else { return };
    if system.permission == Some(Permission::NotDetermined) {
        request_permission(cx);
    } else {
        refresh_permission(cx);
    }
}

pub fn set_badge_state(state: BadgeState, cx: &mut App) {
    match super::system_mut(cx) {
        Some(system) if !system.permission_pinned => system.badge_state = Some(state),
        _ => return,
    }
    if let Some(main) = super::main_window(cx) {
        let _ = main.handle.update(cx, |_, _, cx| cx.notify());
    }
}

pub fn set_permission(state: Permission, cx: &mut App) {
    crate::app::settings::notification_row::permission_read(cx);
    if let Some(system) = super::system_mut(cx) {
        if system.permission_pinned {
            return;
        }
        system.permission = Some(state);
    }
    if let Some(main) = super::main_window(cx) {
        let _ = main.handle.update(cx, |_, _, cx| cx.notify());
    }
}

/// 允许通知: macOS asks the user (its prompt), then the state is read again.
pub fn request_permission(cx: &mut App) {
    let Some(system) = cx.try_global::<super::System>() else { return };
    let (notifier, badge) = (system.notifier.clone(), system.settings.dock_badge);
    let asked = notifier.clone();
    asked.permission(
        true,
        Box::new(move |state| {
            send(SystemEvent::Permission(state));
            if badge {
                notifier.badge_state(Box::new(|state| send(SystemEvent::BadgeState(state))));
            }
        }),
    );
}

pub fn open_settings(cx: &App) -> Result<(), String> {
    match cx.try_global::<super::System>() {
        Some(system) => system.notifier.open_settings(),
        None => Err("no notifier".into()),
    }
}

/// The permission is read again each time the main window comes to the front.
pub fn follow_activation(window: &mut Window, view: &Entity<WaftApp>, cx: &mut App) {
    refresh_permission(cx);
    view.update(cx, |_, cx| {
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                refresh_permission(cx);
                super::shell::check_room(cx);
            }
        })
        .detach();
    });
}

/// The notifier for this run.
pub fn system_notifier() -> Arc<dyn Notifier> {
    if let Some(path) = std::env::var_os("WAFT_NOTIFY_LOG") {
        let state = std::env::var("WAFT_NOTIFY_PERMISSION").ok().and_then(|s| Permission::parse(&s)).unwrap_or(Permission::Allowed);
        return Arc::new(Recorder::new(PathBuf::from(path), state));
    }
    #[cfg(target_os = "macos")]
    return Arc::new(MacNotifier);
    #[cfg(not(target_os = "macos"))]
    return Arc::new(OtherNotifier);
}

/// Writes each notification as a JSON line to a file, for tests, and asks nothing of the
/// system. The permission starts as `WAFT_NOTIFY_PERMISSION` says (default allowed); asking
/// for it (允许通知) is written down too and answered as a user allowing it, and 打开系统通知设置
/// is written down instead of opening System Settings.
pub struct Recorder {
    pub path: PathBuf,
    state: std::sync::Mutex<Permission>,
}

impl Recorder {
    pub fn new(path: PathBuf, state: Permission) -> Self {
        Recorder { path, state: std::sync::Mutex::new(state) }
    }

    fn write(&self, line: serde_json::Value) -> Result<(), String> {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| writeln!(f, "{line}"))
            .map_err(|e| e.to_string())
    }
}

impl Notifier for Recorder {
    fn deliver(&self, notice: &Notice, done: Box<dyn FnOnce(Result<(), String>) + Send>) {
        done(self.write(serde_json::json!({ "title": notice.title, "body": notice.body, "thread": notice.thread })));
    }

    fn permission(&self, request: bool, done: Box<dyn FnOnce(Permission) + Send>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if request {
            let _ = self.write(serde_json::json!({ "asked": "permission" }));
            if *state == Permission::NotDetermined {
                *state = Permission::Allowed;
            }
        }
        done(*state);
    }

    fn open_settings(&self) -> Result<(), String> {
        self.write(serde_json::json!({ "asked": "open_settings" }))
    }
}

/// UserNotifications, through the desktop's permission.m.
#[cfg(target_os = "macos")]
pub struct MacNotifier;

#[cfg(target_os = "macos")]
impl Notifier for MacNotifier {
    fn deliver(&self, notice: &Notice, done: Box<dyn FnOnce(Result<(), String>) + Send>) {
        super::macos::deliver(&notice.title, &notice.body, notice.thread.as_deref(), done);
    }

    fn permission(&self, request: bool, done: Box<dyn FnOnce(Permission) + Send>) {
        super::macos::notification_permission(request, move |code| done(Permission::from_code(code)));
    }

    fn badge_state(&self, done: Box<dyn FnOnce(BadgeState) + Send>) {
        super::macos::badge_state(move |code| done(BadgeState::from_code(code)));
    }

    /// The desktop's `open_notification_settings`: System Settings at Waft's notifications.
    fn open_settings(&self) -> Result<(), String> {
        let id = super::macos::bundle_identifier();
        let url = if id.is_empty() {
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension".to_owned()
        } else {
            format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}")
        };
        std::process::Command::new("/usr/bin/open").arg(url).status().map_err(|e| e.to_string()).and_then(|s| {
            if s.success() {
                Ok(())
            } else {
                Err(format!("open exited with {s}"))
            }
        })
    }
}

/// Windows: a toast from this client's AppUserModelID with the default sound, as the desktop
/// sends it with notify-rust, which leaves out clicks after the toast has gone to the
/// notification centre; so it is sent with the crate under it, and a click opens the
/// conversation as on macOS. The permission is the toast notifier's setting, read as the
/// desktop's windows_sender.rs reads it (compiled here in place). Linux: notify-rust over
/// D-Bus, as the desktop's notification plugin sends it, without clicks, and the permission
/// reads 无法读取系统通知状态 (the desktop's `Unsupported`).
#[cfg(not(target_os = "macos"))]
pub struct OtherNotifier;

#[cfg(target_os = "windows")]
#[path = "../../../../../src-tauri/src/mail_notifications/windows_sender.rs"]
mod windows_sender;

/// Windows: names the process as the sender of its toasts (the desktop's lib.rs does this at
/// start), so they show under this client and its permission can be read.
pub fn identify_process() {
    #[cfg(target_os = "windows")]
    windows_sender::identify_process(super::autostart::IDENTIFIER);
}

#[cfg(not(target_os = "macos"))]
impl Notifier for OtherNotifier {
    fn deliver(&self, notice: &Notice, done: Box<dyn FnOnce(Result<(), String>) + Send>) {
        let notice = notice.clone();
        // D-Bus and WinRT calls wait on the system: off the UI thread, as the desktop's
        // `spawn_blocking`.
        std::thread::spawn(move || {
            #[cfg(target_os = "windows")]
            {
                use tauri_winrt_notification::{Duration, Sound, Toast};
                // The subject and the first words on rows of their own; the plain sentence
                // where notify-rust puts it.
                let (first, second) = notice.body.split_once('\n').unwrap_or(("", &notice.body));
                let thread = notice.thread.clone();
                let toast = Toast::new(super::autostart::IDENTIFIER)
                    .title(&notice.title)
                    .text1(first)
                    .text2(second)
                    .sound(Some(Sound::Default))
                    .duration(Duration::Short)
                    // The conversation stays in this process: nothing about the mail is put in
                    // the toast's own arguments.
                    .on_activated(move |_| {
                        send(SystemEvent::OpenConversation(thread.clone()));
                        Ok(())
                    });
                done(toast.show().map_err(|e| e.to_string()));
            }
            #[cfg(not(target_os = "windows"))]
            {
                // Notification servers may read the body as markup.
                let body = notice.body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                let mut n = notify_rust::Notification::new();
                n.summary(&notice.title).body(&body).appname("Waft");
                done(n.show().map(|_| ()).map_err(|e| e.to_string()));
            }
        });
    }

    fn permission(&self, _request: bool, done: Box<dyn FnOnce(Permission) + Send>) {
        #[cfg(target_os = "windows")]
        std::thread::spawn(move || {
            use windows::UI::Notifications::NotificationSetting as S;
            done(match windows_sender::setting(super::autostart::IDENTIFIER) {
                Ok(S::Enabled) => Permission::Allowed,
                Ok(S::DisabledForApplication | S::DisabledForUser | S::DisabledByGroupPolicy | S::DisabledByManifest) => Permission::Denied,
                _ => Permission::Unknown,
            })
        });
        #[cfg(not(target_os = "windows"))]
        done(Permission::Unsupported);
    }

    /// The desktop's `open_notification_settings`: Settings at 通知 on Windows; none on Linux.
    fn open_settings(&self) -> Result<(), String> {
        #[cfg(target_os = "windows")]
        return std::process::Command::new("explorer.exe").arg("ms-settings:notifications").spawn().map(|_| ()).map_err(|e| e.to_string());
        #[cfg(not(target_os = "windows"))]
        Err("System notification settings unavailable".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn the_notification_is_the_desktops_and_opens_the_newest_unread_conversation() {
        let news = NewMail { count: 3, text: "You have new mail.".into(), ..Default::default() };
        let notice = notice_for(&news, Some("t42".into()), false);
        assert_eq!(notice, Notice { title: "Waft".into(), body: "You have new mail.".into(), thread: Some("t42".into()) });
    }

    /// #93: the details, when the mail code gives them, and none of them while the app is locked.
    #[test]
    fn a_locked_app_says_only_that_there_is_new_mail() {
        let news = NewMail {
            count: 1,
            text: "You have new mail.".into(),
            thread: Some("t7".into()),
            details: Some(waftmail_core::NewMailDetails { title: "Sam Lee".into(), body: "Lunch on Friday\nSee you at noon".into() }),
        };
        let notice = notice_for(&news, Some("t42".into()), false);
        assert_eq!(notice, Notice { title: "Sam Lee".into(), body: "Lunch on Friday\nSee you at noon".into(), thread: Some("t7".into()) });
        let locked = notice_for(&news, Some("t42".into()), true);
        assert_eq!(locked, Notice { title: "Waft".into(), body: "You have new mail.".into(), thread: Some("t7".into()) });
    }

    #[test]
    fn the_permission_codes_are_permission_ms() {
        let states: Vec<_> = (0..=7).map(Permission::from_code).collect();
        assert_eq!(
            states,
            [
                Permission::Unknown,
                Permission::NotDetermined,
                Permission::Denied,
                Permission::Allowed,
                Permission::Quiet,
                Permission::NoBanners,
                Permission::NoSound,
                Permission::Unknown
            ]
        );
    }

    #[test]
    fn the_dock_count_says_what_macos_still_has_to_allow() {
        let states: Vec<_> = (0..=4).map(BadgeState::from_code).collect();
        assert_eq!(states, [BadgeState::Unknown, BadgeState::NotAsked, BadgeState::Off, BadgeState::Shown, BadgeState::Unknown]);
        let plain = BadgeState::note(None);
        assert_eq!(BadgeState::note(Some(BadgeState::Unknown)), plain);
        assert_eq!(BadgeState::note(Some(BadgeState::Shown)), plain);
        let (ask, off) = (BadgeState::note(Some(BadgeState::NotAsked)), BadgeState::note(Some(BadgeState::Off)));
        assert!(ask != plain && off != plain && ask != off);
        for lang in [Lang::ZhHant, Lang::En, Lang::Ja, Lang::Fr, Lang::Es] {
            for source in [plain, ask, off] {
                assert_ne!(lang.t(source), source, "{lang:?} has no words for {source}");
            }
        }
    }

    #[test]
    fn the_permission_row_reads_in_every_interface_language() {
        let states = [
            Permission::NotDetermined,
            Permission::Denied,
            Permission::Allowed,
            Permission::Quiet,
            Permission::NoBanners,
            Permission::NoSound,
            Permission::Unknown,
        ];
        let words: Vec<&str> = states
            .iter()
            .map(|s| s.label())
            .chain(["允许通知", "打开系统通知设置", "无法打开系统通知设置，请在系统设置中查看 Waft 的通知。"])
            .collect();
        for lang in [Lang::ZhHant, Lang::En, Lang::Ja, Lang::Fr, Lang::Es] {
            for source in &words {
                assert_ne!(lang.t(source), *source, "{lang:?} has no words for {source}");
            }
        }
    }

    #[test]
    fn the_recorder_writes_one_line_per_notification() {
        let dir = std::env::temp_dir().join(format!("waft-notify-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("log.jsonl");
        let _ = std::fs::remove_file(&path);
        let recorder = Recorder::new(path.clone(), Permission::Allowed);
        let (tx, rx) = std::sync::mpsc::channel();
        recorder.deliver(&notice_for(&NewMail { count: 1, text: "你有新邮件。".into(), ..Default::default() }, None, false), Box::new(move |r| tx.send(r).unwrap()));
        assert_eq!(rx.recv().unwrap(), Ok(()));
        let text = std::fs::read_to_string(&path).unwrap();
        let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(line["title"], "Waft");
        assert_eq!(line["body"], "你有新邮件。");
        assert!(line["thread"].is_null());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_recorder_answers_a_request_as_a_user_allowing_it() {
        let dir = std::env::temp_dir().join(format!("waft-notify-ask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("log.jsonl");
        let _ = std::fs::remove_file(&path);
        let recorder = Recorder::new(path.clone(), Permission::NotDetermined);
        let read = |request: bool| {
            let (tx, rx) = std::sync::mpsc::channel();
            recorder.permission(request, Box::new(move |p| tx.send(p).unwrap()));
            rx.recv().unwrap()
        };
        assert_eq!(read(false), Permission::NotDetermined);
        assert_eq!(read(true), Permission::Allowed);
        assert_eq!(read(false), Permission::Allowed);
        assert_eq!(recorder.open_settings(), Ok(()));
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().collect::<Vec<_>>(), [r#"{"asked":"permission"}"#, r#"{"asked":"open_settings"}"#]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
