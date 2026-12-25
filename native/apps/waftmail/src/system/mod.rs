//! Where the app meets the operating system, as the desktop app does in src-tauri/src
//! (lib.rs, tray.rs, menu_bar.rs, main_window.rs, mail_notifications.rs, sign_in_notch.rs,
//! autostart.rs): the main menu, new-mail notifications, the menu bar item and the tray icon,
//! the Dock, closing to the background, one instance per data directory, the window's place
//! between runs, the sign-in notch and launching at login.
//!
//! The rules and words are the desktop's, compiled into waftmail-core
//! (`waftmail_core::system`); the AppKit panels are the desktop's Objective-C, compiled in
//! place (build.rs, macos.rs). What happens off the main thread (the mail code's events, the
//! tray's clicks, a second launch, a click on a notification) arrives here as a
//! [`SystemEvent`] and is handled on GPUI's thread.

pub mod autostart;
pub mod demo;
pub mod explorer_menu;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod memory;
pub mod menu;
pub mod notify;
pub mod release;
pub mod send_files;
pub mod shell;
pub mod single_instance;
pub mod window;
/// The title bar and frame in the window's colours on Windows (windows_appearance.rs).
pub mod windows_appearance;

use std::sync::OnceLock;

use futures::channel::mpsc::{unbounded, UnboundedSender};
use futures::StreamExt;
use gpui::{App, Entity, Global, Window, WindowHandle};
use waftmail_core::models::AppSettings;
use waftmail_core::{Core, MailEvent, NewMail};

use crate::app::WaftApp;

/// Something the operating system or the mail code asked of the app.
#[derive(Debug, Clone, PartialEq)]
pub enum SystemEvent {
    /// Bring the main window back (the tray's 打开 Waft, a second launch, the Dock).
    Show,
    /// A click on a new-mail notification: that conversation, in the main window.
    OpenConversation(Option<String>),
    /// The unread line in the menu bar item's menu: the newest unread conversation (#108).
    OpenNewestUnread,
    /// 写新邮件 in the menu bar item's menu.
    Compose,
    /// 用 Waft 发送 in Explorer's menu, from another launch or this one.
    SendFiles(send_files::SendFiles),
    /// 退出 Waft in the tray's or the menu bar item's menu.
    Quit,
    /// New mail the mail code would notify about (`waftmail://new-mail`).
    NewMail(NewMail),
    /// A sign-in code or link for the notch (`waftmail://sign-in-notch`).
    SignInNotch(waftmail_core::system::SignInNotch),
    /// 复制 in the notch put the code of this letter on the clipboard: it has been read (#138).
    SignInCodeCopied(String),
    /// Mail was stored or changed: the unread count may have moved.
    DataChanged,
    /// The menu bar item moved (item.m).
    ItemMoved,
    /// The notification permission was read.
    Permission(notify::Permission),
    /// Whether macOS shows the count on the Dock icon was read.
    BadgeState(notify::BadgeState),
    /// An agent's `draft open` came while there was no main window (release.rs).
    AgentDraft,
}

static EVENTS: OnceLock<UnboundedSender<SystemEvent>> = OnceLock::new();

/// Hands `event` to the main thread, from any thread.
pub fn send(event: SystemEvent) {
    if let Some(events) = EVENTS.get() {
        let _ = events.unbounded_send(event);
    }
}

/// The main window: its GPUI handle and, on macOS, its `NSView`.
#[derive(Clone)]
pub struct MainWindow {
    pub handle: WindowHandle<WaftApp>,
    #[cfg(target_os = "macos")]
    view: usize,
    #[cfg(target_os = "windows")]
    hwnd: isize,
    /// The X11 window (0 under Wayland).
    #[cfg(target_os = "linux")]
    xid: u32,
}

/// What this module keeps for the run.
pub struct System {
    pub core: Option<Core>,
    /// The settings as last saved; [`settings_changed`] keeps them current.
    pub settings: AppSettings,
    pub main: Option<MainWindow>,
    /// Whether the menu bar has room for the item (`menuBarIconInView`), for Settings.
    pub menu_bar_room: Option<bool>,
    /// The notification permission as last read, for Settings.
    pub permission: Option<notify::Permission>,
    /// Whether macOS shows the count on the Dock icon, as last read, for Settings.
    pub badge_state: Option<notify::BadgeState>,
    /// A state shown whatever the system says (`--demo system-settings-notify-…`).
    pub permission_pinned: bool,
    /// Whether a Waft window is in front, as a test says it is (notify.rs `waft_in_front`);
    /// `None` asks the system.
    pub front: Option<bool>,
    /// The window the Edit menu reads, as a test says (menu.rs); `None`: the one in front.
    pub front_window: Option<gpui::AnyWindowHandle>,
    pub notifier: std::sync::Arc<dyn notify::Notifier>,
    pub autostart: autostart::Backend,
    /// The hidden main window was let go (release.rs); the app runs on without a window
    /// until something asks for it.
    pub released: bool,
    /// 用 Waft 发送 before the main window was there, or while the app is locked.
    waiting_files: Vec<send_files::SendFiles>,
    /// 用 Waft 发送 in Explorer's menu, on or off, for Settings; `None` where there is none.
    pub explorer_menu: Option<bool>,
    _subscription: Option<waftmail_core::Subscription>,
}

impl Global for System {}

/// Sets up everything that does not need the window: the menus, the mail code's events, the
/// menu bar item or tray icon, launching at login. Call once, before the main window opens.
pub fn start(cx: &mut App, core: Option<Core>) {
    let (sender, mut receiver) = unbounded();
    let _ = EVENTS.set(sender);
    let settings = core.as_ref().and_then(|c| c.settings().ok()).unwrap_or_default();
    // The mail code's events, from whichever thread emits them.
    let subscription = core.as_ref().map(|core| {
        core.subscribe(|event| match event {
            MailEvent::NewMail(news) => send(SystemEvent::NewMail(news.clone())),
            MailEvent::DataChanged(_) => send(SystemEvent::DataChanged),
            MailEvent::Other { name, payload } => {
                if let Some(notch) = waftmail_core::system::SignInNotch::decode(name, payload) {
                    send(SystemEvent::SignInNotch(notch));
                }
            }
            _ => {}
        })
    });
    let data_dir = core.as_ref().map(|c| c.data_dir().to_path_buf());
    cx.set_global(System {
        core: core.clone(),
        settings: settings.clone(),
        main: None,
        menu_bar_room: None,
        permission: None,
        badge_state: None,
        permission_pinned: false,
        front: None,
        front_window: None,
        notifier: notify::system_notifier(),
        autostart: autostart::Backend::for_run(data_dir.as_deref()),
        released: false,
        waiting_files: Vec::new(),
        explorer_menu: explorer_menu::refresh(data_dir.as_deref(), &settings),
        _subscription: subscription,
    });
    menu::install(cx);
    #[cfg(target_os = "macos")]
    macos::use_icon(include_bytes!("../../../../../src-tauri/icons/128x128@2x.png"));
    notify::listen();
    notify::identify_process();
    shell::setup(cx, &settings);
    // As the desktop's setup does: the login item is written again, for a moved app.
    if settings.launch_at_login {
        let backend = cx.global::<System>().autostart.clone();
        if let Err(e) = backend.apply(true, settings.start_minimized) {
            eprintln!("[waftmail-native] 刷新开机自启项失败: {e}");
        }
    }
    cx.spawn(async move |cx| {
        while let Some(event) = receiver.next().await {
            cx.update(|cx| handle(event, cx));
        }
    })
    .detach();
    // At quit, whether or not there is a main window (it may have been let go, release.rs,
    // and its own quit handlers with it): what the interface saved is written and the Agent
    // listener stops (the desktop's `RunEvent::Exit`).
    if let Some(core) = core.clone() {
        cx.on_app_quit(move |_| {
            if let Err(e) = core.flush_ui_values() {
                eprintln!("[waftmail-native] could not save interface state: {e}");
            }
            core.set_agent_compose_opener(None);
            core.stop_agent_bridge();
            async {}
        })
        .detach();
    }
    // Like Tauri's: the app ends when its last window has closed (a hidden one still counts).
    // Not GPUI's own rule, which on Windows and Linux quits when the last window is gone,
    // the main window let go in the background included (release.rs).
    cx.set_quit_mode(gpui::QuitMode::Explicit);
    cx.on_window_closed(|cx, _| {
        let released = cx.try_global::<System>().is_some_and(|s| s.released);
        if cx.windows().is_empty() && !released {
            cx.quit();
        }
    })
    .detach();
}

fn handle(event: SystemEvent, cx: &mut App) {
    match event {
        SystemEvent::Show => show_main(cx),
        SystemEvent::OpenConversation(id) => {
            // Built again first if it was let go, then the conversation opened over what it
            // showed.
            show_main(cx);
            release::when_built(cx, move |cx| {
                if let (Some(main), Some(id)) = (main_window(cx), id) {
                    let _ = main.handle.update(cx, |app, window, cx| app.show_conversation(&id, window, cx));
                }
            });
        }
        SystemEvent::OpenNewestUnread => notify::open_newest_unread(cx),
        // Locked: the window comes forward for its password instead (app/lock.rs).
        SystemEvent::Compose if crate::app::lock::locked(cx) => show_main(cx),
        SystemEvent::Compose => {
            shell::window_shown(cx);
            // main_window.rs `request_compose`: a window let go is built, out of sight.
            release::open(release::Then::StayHidden, cx);
            release::when_built(cx, |cx| {
                if let Some(main) = main_window(cx) {
                    let _ = main.handle.update(cx, |app, window, cx| app.compose_from_system(window, cx));
                }
            });
        }
        // Locked: the letter waits for the password, for which the window comes forward.
        SystemEvent::SendFiles(files) if crate::app::lock::locked(cx) => {
            wait_with_files(files, cx);
            show_main(cx);
        }
        SystemEvent::SendFiles(files) => {
            shell::window_shown(cx);
            release::open(release::Then::StayHidden, cx);
            release::when_built(cx, |cx| match main_window(cx) {
                Some(main) => {
                    let _ = main.handle.update(cx, |app, window, cx| app.send_files(files, window, cx));
                }
                // The app is still starting: once its window is there.
                None => wait_with_files(files, cx),
            });
        }
        SystemEvent::Quit => quit(cx),
        SystemEvent::NewMail(news) => notify::announce(news, cx),
        // A sign-in code is mail: it stays out of sight while the app is locked.
        SystemEvent::SignInNotch(_) if crate::app::lock::locked(cx) => {}
        SystemEvent::SignInNotch(notch) => {
            #[cfg(target_os = "macos")]
            macos::notch_show(&notch);
            #[cfg(not(target_os = "macos"))]
            let _ = notch;
        }
        SystemEvent::SignInCodeCopied(message) => {
            // Written by the core, which tells the window if there is one: it may have been
            // let go in the background.
            let Some(core) = cx.try_global::<System>().and_then(|system| system.core.clone()) else { return };
            cx.background_executor().spawn(async move {
                if let Err(e) = core.mark_message_read(&message) {
                    eprintln!("[waftmail-native] could not mark the letter of a copied code read: {e}");
                }
            })
            .detach();
        }
        SystemEvent::DataChanged => shell::data_changed(cx),
        SystemEvent::ItemMoved => shell::check_item_place(cx),
        SystemEvent::Permission(state) => notify::set_permission(state, cx),
        SystemEvent::BadgeState(state) => notify::set_badge_state(state, cx),
        SystemEvent::AgentDraft => release::open_agent_drafts(cx),
    }
}

fn wait_with_files(files: send_files::SendFiles, cx: &mut App) {
    if let Some(system) = system_mut(cx) {
        system.waiting_files.push(files);
    }
}

/// The main window is there, or unlocked: the letters that waited for it open.
pub fn open_waiting_files(cx: &mut App) {
    let waiting = system_mut(cx).map(|system| std::mem::take(&mut system.waiting_files)).unwrap_or_default();
    for files in waiting {
        send(SystemEvent::SendFiles(files));
    }
}

pub fn forget_waiting_files(cx: &mut App) {
    if let Some(system) = system_mut(cx) {
        system.waiting_files.clear();
    }
}

pub fn system_mut(cx: &mut App) -> Option<&mut System> {
    if cx.has_global::<System>() {
        Some(cx.global_mut::<System>())
    } else {
        None
    }
}

pub fn main_window(cx: &App) -> Option<MainWindow> {
    cx.try_global::<System>().and_then(|s| s.main.clone())
}

pub fn settings(cx: &App) -> AppSettings {
    cx.try_global::<System>().map(|s| s.settings.clone()).unwrap_or_default()
}

/// The main window is open: closing it may only hide it, its place is kept, and the
/// notification permission is read again whenever it comes to the front.
pub fn attach_main_window(window: &mut Window, view: &Entity<WaftApp>, cx: &mut App) {
    let main = MainWindow {
        handle: window.window_handle().downcast::<WaftApp>().expect("the main window shows WaftApp"),
        #[cfg(target_os = "macos")]
        view: window::native_view(window),
        #[cfg(target_os = "windows")]
        hwnd: window::native_hwnd(window),
        #[cfg(target_os = "linux")]
        xid: linux::xid(window),
    };
    #[cfg(target_os = "linux")]
    linux::forget();
    window::opened(&main, cx);
    if let Some(system) = system_mut(cx) {
        system.main = Some(main);
    }
    open_waiting_files(cx);
    window.on_window_should_close(cx, |window, cx| window::should_close_main(window, cx));
    window::keep_frame(window, view, cx);
    notify::follow_activation(window, view, cx);
}

/// 退出 Waft (the menu bar item's and the tray's menus, ⌘Q, the app menu): each compose
/// window closes as its close button closes it, saving its draft, and then the app quits.
/// The desktop's quit relies on the compose window's autosave (350 ms after typing stops);
/// here what was typed since is kept too. Quits after six seconds at most even if a window
/// stays (a file still being read), as the desktop would quit.
pub fn quit(cx: &mut App) {
    let closing = crate::compose::close_all_windows(cx);
    cx.spawn(async move |cx| {
        let _ = closing.await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// `tray::show_main`: the Dock icon comes back first, then the window is shown, restored
/// and focused; built again first if it was let go in the background (release.rs).
pub fn show_main(cx: &mut App) {
    shell::window_shown(cx);
    if release::open(release::Then::Show, cx) {
        return;
    }
    if let Some(main) = main_window(cx) {
        window::show(&main, cx);
    }
}

/// After a change saved in Settings: the menu bar item, the tray's words, the Dock.
pub fn settings_changed(settings: &AppSettings, cx: &mut App) {
    let before = match system_mut(cx) {
        Some(system) => std::mem::replace(&mut system.settings, settings.clone()),
        None => return,
    };
    if before.menu_bar_mode != settings.menu_bar_mode
        || before.dock_badge != settings.dock_badge
        || before.language != settings.language
    {
        shell::apply(cx, settings);
    }
    if before.language != settings.language {
        explorer_menu::relabel(cx.global::<System>());
    }
    if settings.dock_badge && !before.dock_badge {
        notify::badge_turned_on(cx);
    }
}

/// The desktop's `save_settings` registers or removes the login item before it saves the
/// change, and saves nothing when that fails.
pub fn before_settings_saved(before: &AppSettings, after: &AppSettings, cx: &App) -> Result<(), String> {
    let Some(system) = cx.try_global::<System>() else { return Ok(()) };
    autostart::before_save(&system.autostart, before, after)
}

/// Whether the main window starts out of sight: asked on the command line or in Settings
/// (启动时最小化到后台), as the desktop's setup decides.
pub fn starts_hidden(cli_minimized: bool, core: Option<&Core>) -> bool {
    cli_minimized || core.and_then(|c| c.settings().ok()).is_some_and(|s| s.start_minimized)
}
