//! Waft's icon outside its window: on the Mac the menu bar item of 轻量模式 and the Dock icon
//! that comes and goes with it (src-tauri/src/menu_bar.rs), elsewhere the notification-area
//! icon (tray.rs). The words, the count beside the glyph, the unread dot and the bubble's text
//! are the desktop's (`waftmail_core::system`); the item is built with the crates the
//! desktop's Tauri tray uses (tray-icon, muda), and item.m (the desktop's) watches where macOS
//! put it and shows the first-time bubble.

use std::time::Duration;

use gpui::{App, Global};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use waftmail_core::models::AppSettings;
use waftmail_core::system as words;

use super::{send, System, SystemEvent};

/// The menu bar glyph (the desktop's `menubar@2x.png`, a template image).
#[cfg(target_os = "macos")]
const GLYPH: &[u8] = include_bytes!("../../../../../src-tauri/icons/menubar@2x.png");
/// The notification-area icon on Linux (Tauri's default window icon there, the first PNG in
/// tauri.conf.json), and the fallback on Windows.
#[cfg(any(not(target_os = "macos"), test))]
const TRAY_ICON: &[u8] = include_bytes!("../../../../../src-tauri/icons/32x32.png");
/// The notification-area icon on Windows. There Tauri's default window icon is the program's
/// own icon (icon.ico), whose small sizes fill their square; the PNGs keep a margin around the
/// mark, which made the icon a size smaller than its neighbours.
#[cfg(any(target_os = "windows", test))]
const TRAY_ICO: &[u8] = include_bytes!("../../../../../src-tauri/icons/icon.ico");

/// Hiding the Dock icon straight after showing it can leave a stale icon behind, so it goes
/// only once no Waft window has been on screen for this long (menu_bar.rs).
const DOCK_HIDE_DELAY: Duration = Duration::from_millis(1200);
/// A burst of changes (a sync landing) is counted once (menu_bar.rs's 400 ms).
const COUNT_SETTLE: Duration = Duration::from_millis(400);

/// The menu bar item's entries (menu_bar.rs's `Entries`).
struct Item {
    icon: TrayIcon,
    /// The menu itself, for a test to choose an entry as a click does.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    menu: Menu,
    unread: MenuItem,
    open: MenuItem,
    compose: MenuItem,
    quit: MenuItem,
}

/// The notification-area icon's entries (tray.rs's `TrayMenu`).
struct Tray {
    icon: TrayIcon,
    open: MenuItem,
    quit: MenuItem,
    plain: Icon,
    marked: Icon,
    unread_marked: bool,
}

#[derive(Default)]
struct Shell {
    /// 轻量模式.
    on: bool,
    language: String,
    item: Option<Item>,
    tray: Option<Tray>,
    unread: u64,
    /// Whether Waft has taken its icon out of the Dock.
    dock_hidden: bool,
    /// Moves on every change of what is on screen; a pending Dock change acts only if it has
    /// not moved.
    dock_turn: u64,
    /// Moves each time the item moves.
    move_turn: u64,
    counting: bool,
    count_again: bool,
    /// The unread count on the Dock icon (在程序坞图标上显示未读数, on a Mac).
    badge: bool,
}

impl Global for Shell {}

fn shell(cx: &mut App) -> &mut Shell {
    cx.default_global::<Shell>()
}

fn decode_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut rgba).ok()?;
    (frame.color_type == png::ColorType::Rgba).then(|| {
        rgba.truncate(frame.buffer_size());
        (rgba, frame.width, frame.height)
    })
}

fn icon(bytes: &[u8]) -> Icon {
    decode_png(bytes)
        .and_then(|(rgba, w, h)| Icon::from_rgba(rgba, w, h).ok())
        .unwrap_or_else(|| Icon::from_rgba(vec![0; 4], 1, 1).expect("a 1x1 icon"))
}

/// The picture of an .ico that is `want` pixels wide: that size, else the next larger one, else
/// the largest (Windows scales down better than up). `None` unless the entry is a PNG.
#[cfg(any(target_os = "windows", test))]
fn ico_entry(ico: &[u8], want: u32) -> Option<(Vec<u8>, u32, u32)> {
    let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?) as usize;
    let mut best: Option<(u32, &[u8])> = None;
    for i in 0..count {
        let entry = ico.get(6 + 16 * i..22 + 16 * i)?;
        // A width of 0 stands for 256.
        let width = if entry[0] == 0 { 256 } else { u32::from(entry[0]) };
        let len = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let at = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        let data = ico.get(at..at.checked_add(len)?)?;
        let better = match best {
            None => true,
            Some((had, _)) if had >= want => width >= want && width < had,
            Some((had, _)) => width > had,
        };
        if better {
            best = Some((width, data));
        }
    }
    decode_png(best?.1)
}

/// The notification-area icon's pixels. On Windows the program's icon at the system's icon
/// size (32 at 100%, more on a scaled display), as the desktop's tray took it
/// (`default_window_icon`); the shell draws it at the notification area's size.
#[cfg(target_os = "windows")]
fn tray_image() -> Option<(Vec<u8>, u32, u32)> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSystemMetrics(index: i32) -> i32;
    }
    const SM_CXICON: i32 = 11;
    let want = match unsafe { GetSystemMetrics(SM_CXICON) } {
        n if n > 0 => n as u32,
        _ => 32,
    };
    ico_entry(TRAY_ICO, want).or_else(|| decode_png(TRAY_ICON))
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn tray_image() -> Option<(Vec<u8>, u32, u32)> {
    decode_png(TRAY_ICON)
}

/// The entries' clicks, from whichever thread the menu reports them on.
fn listen_for_clicks() {
    MenuEvent::set_event_handler(Some(|event: MenuEvent| match event.id().as_ref() {
        "menubar-open" | "tray-open" => send(SystemEvent::Show),
        "menubar-unread" => send(SystemEvent::OpenNewestUnread),
        "menubar-compose" => send(SystemEvent::Compose),
        "menubar-quit" | "tray-quit" => send(SystemEvent::Quit),
        _ => {}
    }));
    #[cfg(not(target_os = "macos"))]
    tray_icon::TrayIconEvent::set_event_handler(Some(|event: tray_icon::TrayIconEvent| {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
        | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = event
        {
            send(SystemEvent::Show);
        }
    }));
}

/// At startup: the menu bar item if 轻量模式 is on (Mac), the tray icon (elsewhere).
pub fn setup(cx: &mut App, settings: &AppSettings) {
    listen_for_clicks();
    #[cfg(not(target_os = "macos"))]
    create_tray(cx, &settings.language);
    // The indicator's menu runs on GTK, which Tauri's event loop drives on the desktop; here
    // its events are handled on GPUI's thread ten times a second.
    #[cfg(target_os = "linux")]
    if shell(cx).tray.is_some() {
        cx.spawn(async |cx| {
            let pump = |_: &mut App| {
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
                true
            };
            while cx.update(pump) {
                cx.background_executor().timer(Duration::from_millis(100)).await;
            }
        })
        .detach();
    }
    apply(cx, settings);
}

/// Follows the settings: puts the item up or takes it down, in the interface language, shows
/// or clears the Dock icon's count, and settles the Dock icon (menu_bar.rs's `apply`, tray.rs's
/// `relabel`).
pub fn apply(cx: &mut App, settings: &AppSettings) {
    let s = shell(cx);
    s.on = cfg!(target_os = "macos") && settings.menu_bar_mode;
    s.language = settings.language.clone();
    let badge = cfg!(target_os = "macos") && settings.dock_badge;
    // Turned on, the count below puts it up.
    if std::mem::replace(&mut s.badge, badge) && !badge {
        #[cfg(target_os = "macos")]
        super::macos::dock_badge(None);
    }
    if s.on {
        if s.item.is_none() {
            match build_item(&settings.language) {
                Ok(item) => {
                    #[cfg(target_os = "macos")]
                    if let Some(status) = item.icon.ns_status_item() {
                        super::macos::item_watch(&*status as *const _ as *const _);
                    }
                    s.item = Some(item);
                }
                Err(e) => eprintln!("[waftmail-native] could not put Waft in the menu bar: {e}"),
            }
        }
        relabel(s);
    } else if s.item.take().is_some() {
        #[cfg(target_os = "macos")]
        super::macos::item_unwatch();
    }
    relabel_tray(s);
    data_changed(cx);
    settle_dock(cx, DOCK_HIDE_DELAY);
    // Settings says whether the item has room, once macOS has placed it.
    cx.spawn(async |cx| {
        cx.background_executor().timer(Duration::from_millis(900)).await;
        let _ = cx.update(check_room);
    })
    .detach();
}

fn build_item(language: &str) -> Result<Item, String> {
    let (open_label, quit_label) = words::tray_labels(language);
    let unread = MenuItem::with_id("menubar-unread", words::menu_bar_unread_line(language, 0), false, None);
    let open = MenuItem::with_id("menubar-open", open_label, true, None);
    let compose = MenuItem::with_id("menubar-compose", words::menu_bar_compose_label(language), true, None);
    let quit = MenuItem::with_id("menubar-quit", quit_label, true, "CmdOrCtrl+Q".parse().ok());
    let menu = Menu::with_items(&[
        &unread,
        &PredefinedMenuItem::separator(),
        &open,
        &compose,
        &PredefinedMenuItem::separator(),
        &quit,
    ])
    .map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    let glyph = icon(GLYPH);
    #[cfg(not(target_os = "macos"))]
    let glyph = tray_image().and_then(|(rgba, w, h)| Icon::from_rgba(rgba, w, h).ok()).unwrap_or_else(|| icon(TRAY_ICON));
    let icon = TrayIconBuilder::new()
        .with_id("waft-menu-bar")
        .with_icon(glyph)
        .with_icon_as_template(true)
        .with_tooltip("Waft")
        .with_menu(Box::new(menu.clone()))
        .with_menu_on_left_click(true)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Item { icon, menu, unread, open, compose, quit })
}

/// Chooses `entry` ("open", "unread" or "compose") in the menu bar item's menu, as a click on it does
/// (tests); false without the item.
#[cfg(target_os = "macos")]
pub fn choose_in_item_menu(cx: &App, entry: &str) -> bool {
    use tray_icon::menu::ContextMenu as _;
    let Some(item) = cx.try_global::<Shell>().and_then(|s| s.item.as_ref()) else { return false };
    let title = match entry {
        "open" => item.open.text(),
        // As the menu itself, which passes over an entry that is off.
        "unread" if item.unread.is_enabled() => item.unread.text(),
        "compose" => item.compose.text(),
        _ => return false,
    };
    super::macos::menu_choose(item.menu.ns_menu(), &title)
}

/// The words the menu bar item's menu shows now (its unread line, Open, Compose, Quit), or
/// the notification-area icon's (Open, Quit); none without either. For tests.
pub fn shown_labels(cx: &App) -> Vec<String> {
    let Some(s) = cx.try_global::<Shell>() else { return Vec::new() };
    if let Some(item) = &s.item {
        return vec![item.unread.text(), item.open.text(), item.compose.text(), item.quit.text()];
    }
    match &s.tray {
        Some(tray) => vec![tray.open.text(), tray.quit.text()],
        None => Vec::new(),
    }
}

fn relabel(s: &Shell) {
    let Some(item) = &s.item else { return };
    let (open, quit) = words::tray_labels(&s.language);
    item.open.set_text(open);
    item.compose.set_text(words::menu_bar_compose_label(&s.language));
    item.quit.set_text(quit);
    item.unread.set_text(words::menu_bar_unread_line(&s.language, s.unread));
    // With unread mail the line opens the newest (`OpenNewestUnread`); without, it only says so.
    item.unread.set_enabled(s.unread > 0);
}

// ---- The notification-area icon (Windows, Linux) -------------------------------------------

/// tray.rs's `create`: Open, a line, Quit; a left click opens the window. On Linux the
/// indicator library is loaded at run time and its absence panics, as on the desktop.
#[cfg(not(target_os = "macos"))]
fn create_tray(cx: &mut App, language: &str) {
    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build_tray(language)));
    match built {
        Ok(Ok(tray)) => shell(cx).tray = Some(tray),
        Ok(Err(e)) => eprintln!("[waftmail-native] 无法创建托盘图标，关闭窗口将直接退出: {e}"),
        Err(_) => eprintln!("[waftmail-native] 系统缺少托盘图标支持，关闭窗口将直接退出"),
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn build_tray(language: &str) -> Result<Tray, String> {
    #[cfg(target_os = "linux")]
    gtk::init().map_err(|e| e.to_string())?;
    let (open_label, quit_label) = words::tray_labels(language);
    let open = MenuItem::with_id("tray-open", open_label, true, None);
    let quit = MenuItem::with_id("tray-quit", quit_label, true, None);
    let menu = Menu::with_items(&[&open, &PredefinedMenuItem::separator(), &quit]).map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let (rgba, w, h) = tray_image().ok_or("the tray icon is not a PNG")?;
    #[cfg(target_os = "macos")]
    let (rgba, w, h) = decode_png(GLYPH).ok_or("the glyph is not a PNG")?;
    let marked_rgba = unread_mark(&rgba, w, h);
    let plain = Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?;
    let marked = Icon::from_rgba(marked_rgba, w, h).map_err(|e| e.to_string())?;
    let icon = TrayIconBuilder::new()
        .with_id("waft")
        .with_tooltip(words::tray_tooltip(language, false))
        .with_icon(plain.clone())
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Tray { icon, open, quit, plain, marked, unread_marked: false })
}

/// The desktop's red dot in the icon's corner (tray.rs's `unread_icon`).
#[cfg(not(target_os = "macos"))]
fn unread_mark(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    words::tray_unread_icon(rgba, w, h)
}

#[cfg(target_os = "macos")]
fn unread_mark(rgba: &[u8], _w: u32, _h: u32) -> Vec<u8> {
    rgba.to_vec()
}

fn relabel_tray(s: &Shell) {
    let Some(tray) = &s.tray else { return };
    let (open, quit) = words::tray_labels(&s.language);
    tray.open.set_text(open);
    tray.quit.set_text(quit);
    let _ = tray.icon.set_tooltip(Some(words::tray_tooltip(&s.language, tray.unread_marked)));
}

/// Whether a tray icon exists to bring the window back (tray.rs's `is_ready`).
pub fn tray_ready(cx: &App) -> bool {
    cx.try_global::<Shell>().is_some_and(|s| s.tray.is_some())
}

// ---- The unread count ------------------------------------------------------------------------

/// Mail was stored or changed: the count beside the glyph, the unread line, the tray's dot and
/// the Dock badge follow, at most once per 400 ms.
pub fn data_changed(cx: &mut App) {
    let s = shell(cx);
    if s.counting {
        s.count_again = true;
        return;
    }
    let wanted = s.item.is_some() || s.tray.is_some() || s.badge;
    let Some(core) = cx.try_global::<System>().and_then(|s| s.core.clone()) else { return };
    if !wanted {
        return;
    }
    shell(cx).counting = true;
    cx.spawn(async move |cx| {
        let count = cx.background_executor().spawn(async move { unread_count(&core) }).await;
        let _ = cx.update(|cx| {
            if let Some(unread) = count {
                show_count(cx, unread);
            }
        });
        cx.background_executor().timer(COUNT_SETTLE).await;
        let _ = cx.update(|cx| {
            let s = shell(cx);
            s.counting = false;
            if std::mem::take(&mut s.count_again) {
                data_changed(cx);
            }
        });
    })
    .detach();
}

#[cfg(target_os = "macos")]
fn unread_count(core: &waftmail_core::Core) -> Option<u64> {
    core.unread_inbox_count().ok()
}

#[cfg(not(target_os = "macos"))]
fn unread_count(core: &waftmail_core::Core) -> Option<u64> {
    core.has_unread_inbox().ok().map(u64::from)
}

fn show_count(cx: &mut App, unread: u64) {
    let s = shell(cx);
    s.unread = unread;
    if let Some(item) = &s.item {
        item.icon.set_title(words::menu_bar_count(unread));
    }
    relabel(s);
    if let Some(tray) = &mut s.tray {
        let marked = unread > 0;
        if marked != tray.unread_marked {
            let next = if marked { &tray.marked } else { &tray.plain };
            if tray.icon.set_icon(Some(next.clone())).is_ok() {
                tray.unread_marked = marked;
            }
        }
    }
    relabel_tray(s);
    #[cfg(target_os = "macos")]
    if s.badge {
        let label = words::menu_bar_count(unread);
        super::macos::dock_badge(label.as_deref());
    }
}

/// The count shown now (for the demo and its test).
pub fn shown_count(cx: &App) -> Option<(u64, bool)> {
    cx.try_global::<Shell>().map(|s| (s.unread, s.item.is_some()))
}

// ---- The Dock icon (Mac) ---------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn item_pointer(s: &Shell) -> Option<*const std::ffi::c_void> {
    let status = s.item.as_ref()?.icon.ns_status_item()?;
    Some(&*status as *const _ as *const std::ffi::c_void)
}

/// Whether macOS shows the item: on a menu bar and clear of the camera housing.
pub fn icon_in_view(cx: &mut App) -> Option<bool> {
    let s = shell(cx);
    if !s.on {
        return None;
    }
    #[cfg(target_os = "macos")]
    return item_pointer(s).map(super::macos::item_in_view);
    #[cfg(not(target_os = "macos"))]
    None
}

/// Settings' 轻量模式 description says when the menu bar has no room (`menuBarIconInView`).
pub fn check_room(cx: &mut App) {
    let room = icon_in_view(cx);
    if let Some(system) = super::system_mut(cx) {
        if system.menu_bar_room == room {
            return;
        }
        system.menu_bar_room = room;
    }
    if let Some(main) = super::main_window(cx) {
        let _ = main.handle.update(cx, |_, _, cx| cx.notify());
    }
}

#[cfg(target_os = "macos")]
fn set_dock(cx: &mut App, hidden: bool) {
    let policy = if hidden { gpui::ActivationPolicy::Accessory } else { gpui::ActivationPolicy::Regular };
    cx.set_activation_policy(policy);
}

/// Whether a Waft window is on screen or in the Dock: the main window shown or minimized, or
/// any other window (a compose window). The menu bar item's own window does not count.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn any_window_on_screen(cx: &App) -> bool {
    let main = super::main_window(cx);
    let main_id = main.as_ref().map(|m| m.handle.window_id());
    main.as_ref().is_some_and(super::window::on_screen) || cx.windows().iter().any(|w| Some(w.window_id()) != main_id)
}

/// A Waft window is about to be shown: the Dock icon comes back first.
pub fn window_shown(cx: &mut App) {
    let s = shell(cx);
    s.dock_turn += 1;
    if std::mem::take(&mut s.dock_hidden) {
        #[cfg(target_os = "macos")]
        set_dock(cx, false);
    }
}

/// A Waft window has been hidden or closed.
pub fn window_hidden(cx: &mut App) {
    settle_dock(cx, DOCK_HIDE_DELAY);
}

/// In 轻量模式, once no window has been on screen for `delay` and the item is in view, the
/// Dock icon goes; otherwise it comes back (menu_bar.rs's `settle_dock`).
pub fn settle_dock(cx: &mut App, delay: Duration) {
    let s = shell(cx);
    s.dock_turn += 1;
    let turn = s.dock_turn;
    if !s.on {
        if std::mem::take(&mut s.dock_hidden) {
            #[cfg(target_os = "macos")]
            set_dock(cx, false);
        }
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        let _ = cx.update(|cx| {
            let s = shell(cx);
            if s.dock_turn != turn || !s.on {
                return;
            }
            #[cfg(target_os = "macos")]
            {
                // A minimized window lives in the Dock and needs its icon there.
                if any_window_on_screen(cx) {
                    return;
                }
                if icon_in_view(cx) != Some(true) {
                    // Without a visible item the Dock is the only way back.
                    if std::mem::take(&mut shell(cx).dock_hidden) {
                        set_dock(cx, false);
                    }
                    return;
                }
                if !std::mem::replace(&mut shell(cx).dock_hidden, true) {
                    set_dock(cx, true);
                    first_bubble(cx);
                }
            }
        });
    })
    .detach();
}

/// The first time Waft leaves the Dock, a bubble under the item says where it went.
fn first_bubble(cx: &mut App) {
    let Some(core) = cx.try_global::<System>().and_then(|s| s.core.clone()) else { return };
    cx.spawn(async move |cx| {
        let first = cx
            .background_executor()
            .spawn({
                let core = core.clone();
                async move { take_first_bubble(&core) }
            })
            .await;
        if !first {
            return;
        }
        let _ = cx.update(|cx| {
            let language = shell(cx).language.clone();
            let (title, detail) = words::menu_bar_bubble_text(&language);
            #[cfg(target_os = "macos")]
            if let Some(item) = item_pointer(shell(cx)) {
                super::macos::item_bubble(item, title, detail);
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (title, detail);
        });
    })
    .detach();
}

#[cfg(target_os = "macos")]
fn take_first_bubble(core: &waftmail_core::Core) -> bool {
    core.take_first_menu_bar_bubble().unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
fn take_first_bubble(_core: &waftmail_core::Core) -> bool {
    false
}

/// item.m: the item moved, changed size or changed screen.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn item_moved() {
    send(SystemEvent::ItemMoved);
}

/// If the move took the item out of view while Waft is out of the Dock, the Dock icon comes
/// back (after 500 ms: a rearranged menu bar moves items in a burst).
pub fn check_item_place(cx: &mut App) {
    let s = shell(cx);
    if !s.dock_hidden {
        return;
    }
    s.move_turn += 1;
    let turn = s.move_turn;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(500)).await;
        let _ = cx.update(|cx| {
            if shell(cx).move_turn != turn || icon_in_view(cx) != Some(false) {
                return;
            }
            if std::mem::take(&mut shell(cx).dock_hidden) {
                #[cfg(target_os = "macos")]
                set_dock(cx, false);
            }
        });
    })
    .detach();
}

/// Whether Waft is out of the Dock now (for the demo and its test).
pub fn dock_hidden(cx: &App) -> bool {
    cx.try_global::<Shell>().is_some_and(|s| s.dock_hidden)
}

/// The item's frame in points from the main screen's top left (the demo's picture).
#[cfg(target_os = "macos")]
pub fn item_frame(cx: &mut App) -> Option<[f64; 4]> {
    item_pointer(shell(cx)).map(super::macos::item_frame)
}

/// Shows the first-time bubble now, whether or not it was shown before (the demo).
pub fn show_bubble_now(cx: &mut App) -> bool {
    let language = shell(cx).language.clone();
    let (title, detail) = words::menu_bar_bubble_text(&language);
    #[cfg(target_os = "macos")]
    if let Some(item) = item_pointer(shell(cx)) {
        super::macos::item_bubble(item, title, detail);
        return true;
    }
    let _ = (title, detail);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much of the picture's width and height its mark covers (alpha above a faint edge).
    fn covered(rgba: &[u8], w: u32, h: u32) -> (u32, u32) {
        let solid = |x: u32, y: u32| rgba[((y * w + x) * 4 + 3) as usize] > 40;
        let columns = (0..w).filter(|&x| (0..h).any(|y| solid(x, y))).count() as u32;
        let rows = (0..h).filter(|&y| (0..w).any(|x| solid(x, y))).count() as u32;
        (columns, rows)
    }

    /// Whether the mark reaches the picture's edges, give or take the soft pixel around it.
    fn fills(rgba: &[u8], w: u32, h: u32) -> bool {
        let (columns, rows) = covered(rgba, w, h);
        columns * 100 >= w * 95 && rows * 100 >= h * 95
    }

    #[test]
    fn the_windows_tray_icon_fills_its_square_as_the_desktops_did() {
        // The sizes Windows asks for at 100%, 125%, 150% and 200%.
        for want in [32, 40, 48, 64] {
            let (rgba, w, h) = ico_entry(TRAY_ICO, want).expect("the size is in icon.ico as a PNG");
            assert_eq!((w, h), (want, want));
            assert!(fills(&rgba, w, h), "{want}: the mark covers {:?}", covered(&rgba, w, h));
        }
        // The PNG the tray showed in 0.5.0 to 0.5.3 keeps a margin: a size smaller on screen.
        let (rgba, w, h) = decode_png(TRAY_ICON).unwrap();
        assert_eq!(covered(&rgba, w, h), (28, 28));
        assert_eq!((w, h), (32, 32));
        assert!(!fills(&rgba, w, h));
    }

    /// What the notification area is given on this computer.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_tray_shows_the_programs_icon_at_the_systems_size() {
        let (rgba, w, h) = tray_image().expect("the tray icon");
        assert_eq!(w, h);
        assert!(w >= 32, "{w}");
        assert!(fills(&rgba, w, h), "the mark covers {:?} of {w}x{h}", covered(&rgba, w, h));
        assert_eq!(unread_mark(&rgba, w, h).len(), rgba.len());
        Icon::from_rgba(rgba, w, h).expect("an icon Windows accepts");
    }

    #[test]
    fn an_ico_size_that_is_missing_takes_the_next_larger_one() {
        let width = |want| ico_entry(TRAY_ICO, want).map(|(_, w, _)| w);
        assert_eq!(width(16), Some(16));
        assert_eq!(width(33), Some(36));
        assert_eq!(width(100), Some(128));
        assert_eq!(width(600), Some(256));
        assert_eq!(ico_entry(&[0, 0, 1, 0, 0, 0], 32), None);
        assert_eq!(ico_entry(&[0, 0, 1, 0, 1, 0, 32], 32), None);
    }
}
