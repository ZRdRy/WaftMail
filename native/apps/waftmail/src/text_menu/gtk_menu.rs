//! The field menu on Linux, as a GTK menu: WebKitGTK pops up its own (`gtk_entries` has its
//! items) with `gtk_menu_popup_at_rect` under the pointer, and this pops up the same items the
//! same way, over the window GPUI draws in. GTK can place a menu by another client's window
//! only on X11 (a foreign `GdkWindow`); under Wayland no menu opens.

use std::os::raw::c_ulong;

use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use gtk::glib::translate::{from_glib_full, ToGlibPtr};
use gtk::prelude::*;

use super::Entry;

unsafe extern "C" {
    // libgdk-3, which gdk-sys links.
    fn gdk_x11_window_foreign_new_for_display(display: *mut gtk::gdk::ffi::GdkDisplay, window: c_ulong) -> *mut gtk::gdk::ffi::GdkWindow;
}

/// Whether WebKitGTK speaks Simplified Chinese: gettext's choice of message language
/// (LANGUAGE, then LC_ALL, LC_MESSAGES and LANG) is zh_CN or zh_SG.
pub fn chinese() -> bool {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let locale = var("LC_ALL").or_else(|| var("LC_MESSAGES")).or_else(|| var("LANG")).unwrap_or_default();
    // LANGUAGE counts only when the locale isn't C.
    let language = var("LANGUAGE").filter(|_| !matches!(locale.as_str(), "" | "C" | "POSIX"));
    let first = language.as_deref().and_then(|l| l.split(':').next()).unwrap_or(&locale).to_owned();
    first.starts_with("zh_CN") || first.starts_with("zh_SG") || first == "zh"
}

/// A menu popped up: its widget, and the tags of what was chosen (-1 when it closed).
pub struct Open {
    pub menu: gtk::Menu,
    pub chosen: UnboundedReceiver<i32>,
    window: gtk::gdk::Window,
    rect: gtk::gdk::Rectangle,
}

fn build(entries: &[Entry], send: &futures::channel::mpsc::UnboundedSender<i32>) -> gtk::Menu {
    let menu = gtk::Menu::new();
    for entry in entries {
        let widget: gtk::MenuItem = match entry {
            Entry::Separator => gtk::SeparatorMenuItem::new().upcast(),
            Entry::Item { title, command, enabled, on } => {
                let tag = *command as i32;
                let item: gtk::MenuItem = if matches!(command, super::Command::Bold | super::Command::Italic | super::Command::Underline) {
                    // WebKit's checkable actions; set before the handler, as setting one activates it.
                    let check = gtk::CheckMenuItem::with_mnemonic(title);
                    check.set_active(*on);
                    check.upcast()
                } else {
                    gtk::MenuItem::with_mnemonic(title)
                };
                item.set_sensitive(*enabled);
                let send = send.clone();
                item.connect_activate(move |_| {
                    let _ = send.unbounded_send(tag);
                });
                item
            }
            Entry::Guess { title, index } => {
                let tag = super::GUESS_TAG + *index as i32;
                let item = gtk::MenuItem::with_label(title);
                let send = send.clone();
                item.connect_activate(move |_| {
                    let _ = send.unbounded_send(tag);
                });
                item
            }
            Entry::Menu { title, entries } => {
                let item = gtk::MenuItem::with_mnemonic(title);
                item.set_submenu(Some(&build(entries, send)));
                item
            }
        };
        menu.append(&widget);
    }
    menu
}

/// Pops the menu up under `(x, y)` (the window's coordinates, physical pixels) of the X11
/// window `xid`. None under Wayland or without GTK.
pub fn popup(xid: c_ulong, x: f32, y: f32, entries: &[Entry]) -> Option<Open> {
    if !gtk::is_initialized_main_thread() && gtk::init().is_err() {
        return None;
    }
    let display = gtk::gdk::Display::default()?;
    if display.type_().name() != "GdkX11Display" {
        return None;
    }
    let window: gtk::gdk::Window = unsafe {
        let raw = gdk_x11_window_foreign_new_for_display(display.to_glib_none().0, xid);
        if raw.is_null() {
            return None;
        }
        from_glib_full(raw)
    };
    let (send, chosen) = unbounded();
    let menu = build(entries, &send);
    menu.connect_deactivate(move |_| {
        let _ = send.unbounded_send(-1);
    });
    menu.show_all();
    // GDK's coordinates are the device's over its scale (GDK_SCALE).
    let scale = window.scale_factor().max(1) as f32;
    let rect = gtk::gdk::Rectangle::new((x / scale).round() as i32, (y / scale).round() as i32, 1, 1);
    let open = Open { menu, chosen, window, rect };
    open.again();
    Some(open)
}

impl Open {
    /// Pops it up (again: while the pointer's button is still down the window holds the
    /// pointer, GTK can't grab it and leaves the menu down).
    pub fn again(&self) {
        self.menu.popup_at_rect(&self.window, &self.rect, gtk::gdk::Gravity::SouthWest, gtk::gdk::Gravity::NorthWest, None);
    }

    pub fn shown(&self) -> bool {
        self.menu.is_visible()
    }

    pub fn close(self) {
        self.menu.popdown();
        unsafe { self.menu.destroy() };
    }
}

/// Runs GTK's pending events (the menu's).
pub fn pump() {
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
}
