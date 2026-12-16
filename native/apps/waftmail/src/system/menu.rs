//! The macOS main menu: Tauri's default menu, which the shipping app shows (tauri 2's
//! `Menu::default`, muda's predefined items), with its titles, order and key equivalents.
//! The shipping app's menu is in English whatever the interface language, and so is this.
//!
//! GPUI builds the menu; macos/shell.m then gives the items AppKit carries out (hide, close,
//! minimize, zoom, full screen) their AppKit actions, as muda's predefined items have, and
//! sets every key equivalent. Undo, Redo, Cut, Copy, Paste and Select All type their shortcut
//! into the window in front, so a text field or the mail body handles them as it handles the
//! keys themselves (the keys reach the window first; the menu only acts when nothing there
//! did).
//!
//! The Edit items are enabled as WebKit enables them in the shipping app ([`edit_enabled`],
//! through the vendored GPUI's `set_menu_validator`): Cut with text selected in a field, Copy
//! with text selected anywhere, Paste with a field focused, Undo and Redo with something to
//! undo or redo, Select All always; nothing without a Waft window in front.

use gpui::{actions, Action, App, Keystroke, Menu, MenuItem, OsAction, SystemMenuType};

actions!(
    waft_menu,
    [AboutWaft, HideWaft, HideOthers, CloseWindow, Undo, Redo, Cut, Copy, Paste, SelectAll, ToggleFullScreen, Minimize, Zoom]
);

/// The app's name in the menu (Tauri's `package_info().name`, the product name).
pub const APP_NAME: &str = "Waft";

/// The menus, as Tauri's default menu lists them on macOS.
pub fn menus() -> Vec<Menu> {
    vec![
        Menu {
            name: APP_NAME.into(),
            items: vec![
                MenuItem::action(format!("About {APP_NAME}"), AboutWaft),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(format!("Hide {APP_NAME}"), HideWaft),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::separator(),
                MenuItem::action(format!("Quit {APP_NAME}"), crate::app::Quit),
            ],
            disabled: false,
        },
        Menu { name: "File".into(), items: vec![MenuItem::action("Close Window", CloseWindow)], disabled: false },
        Menu {
            name: "Edit".into(),
            items: vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            ],
            disabled: false,
        },
        Menu { name: "View".into(), items: vec![MenuItem::action("Toggle Full Screen", ToggleFullScreen)], disabled: false },
        Menu {
            name: "Window".into(),
            items: vec![
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
                MenuItem::separator(),
                MenuItem::action("Close Window", CloseWindow),
            ],
            disabled: false,
        },
        Menu { name: "Help".into(), items: vec![], disabled: false },
    ]
}

/// The shortcut each Edit item types into the window in front.
pub const EDIT_KEYS: [(&str, &str); 6] =
    [("Undo", "cmd-z"), ("Redo", "cmd-shift-z"), ("Cut", "cmd-x"), ("Copy", "cmd-c"), ("Paste", "cmd-v"), ("Select All", "cmd-a")];

fn type_into_front_window(key: &'static str, cx: &mut App) {
    let Some(window) = cx.active_window() else { return };
    let Ok(keystroke) = Keystroke::parse(key) else { return };
    let _ = window.update(cx, |_, window, cx| {
        window.dispatch_keystroke(keystroke, cx);
    });
}

/// What the Edit menu's items depend on, in the window in front.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditState {
    /// The focus is in a text field (it takes text input).
    pub field: bool,
    /// Text is selected in that field.
    pub field_selection: bool,
    /// Text is selected outside the fields (a mail body, the translation panel's answer).
    pub plain_selection: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

impl EditState {
    /// What the window in front holds now; `None` without a Waft window in front.
    pub fn read(cx: &mut App) -> Option<EditState> {
        // The window in front, or the one a test names (it holds whoever has the focus).
        let window = cx.try_global::<super::System>().and_then(|s| s.front_window).or_else(|| cx.active_window())?;
        window
            .update(cx, |root, window, cx| {
                let selection = window.focused_text_selection(cx);
                let mut state = EditState {
                    field: selection.is_some(),
                    field_selection: selection.is_some_and(|s| !s.range.is_empty()),
                    ..EditState::default()
                };
                if let Ok(main) = root.clone().downcast::<crate::app::WaftApp>() {
                    state.plain_selection = main.read(cx).has_plain_selection(window, cx);
                }
                // Undo history is kept by the compose window's body (the plain fields keep none).
                if window.context_stack().iter().any(|c| c.contains("RichTextEditor")) {
                    if let Ok(compose) = root.downcast::<crate::compose::ComposeWindow>() {
                        (state.can_undo, state.can_redo) = compose.read(cx).body_history(cx);
                    }
                }
                state
            })
            .ok()
    }

    /// Whether `item` (one of [`EDIT_KEYS`]' titles) is enabled, as WebKit's editor commands
    /// enable them (`enabledCut`, `enabledCopy`, `enabledPaste`, `enabledUndo`, `enabledRedo`;
    /// Select All always).
    pub fn allows(&self, item: &str) -> bool {
        match item {
            "Undo" => self.can_undo,
            "Redo" => self.can_redo,
            "Cut" => self.field && self.field_selection,
            "Copy" => (self.field && self.field_selection) || self.plain_selection,
            "Paste" => self.field,
            _ => true,
        }
    }
}

/// The Edit item `action` stands for, by its title in [`EDIT_KEYS`].
fn edit_item(action: &dyn Action) -> Option<&'static str> {
    let any = action.as_any();
    let titles = EDIT_KEYS.map(|(title, _)| title);
    [any.is::<Undo>(), any.is::<Redo>(), any.is::<Cut>(), any.is::<Copy>(), any.is::<Paste>(), any.is::<SelectAll>()]
        .iter()
        .position(|is| *is)
        .map(|i| titles[i])
}

/// The menu validator: the Edit items by [`EditState`], every other item left to GPUI.
pub fn edit_enabled(action: &dyn Action, cx: &mut App) -> Option<bool> {
    let item = edit_item(action)?;
    Some(EditState::read(cx).is_some_and(|state| state.allows(item)))
}

/// Puts the menu up (macOS only: the desktop shows no menu bar elsewhere).
pub fn install(cx: &mut App) {
    // Undo … Select All.
    cx.on_action(|_: &Undo, cx| type_into_front_window(EDIT_KEYS[0].1, cx));
    cx.on_action(|_: &Redo, cx| type_into_front_window(EDIT_KEYS[1].1, cx));
    cx.on_action(|_: &Cut, cx| type_into_front_window(EDIT_KEYS[2].1, cx));
    cx.on_action(|_: &Copy, cx| type_into_front_window(EDIT_KEYS[3].1, cx));
    cx.on_action(|_: &Paste, cx| type_into_front_window(EDIT_KEYS[4].1, cx));
    cx.on_action(|_: &SelectAll, cx| type_into_front_window(EDIT_KEYS[5].1, cx));
    // What AppKit carries out on macOS (shell.m); here in case the menu is ever shown
    // without it.
    cx.on_action(|_: &HideWaft, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &AboutWaft, _| {});
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
    cx.on_action(|_: &ToggleFullScreen, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.toggle_fullscreen());
        }
    });
    cx.on_action(|_: &Minimize, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.minimize_window());
        }
    });
    cx.on_action(|_: &Zoom, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.zoom_window());
        }
    });
    cx.set_menu_validator(edit_enabled);
    #[cfg(target_os = "macos")]
    {
        cx.set_menus(menus());
        super::macos::dress_main_menu(APP_NAME, env!("WAFT_DESKTOP_VERSION"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edit_items_are_enabled_as_webkit_enables_them() {
        let enabled = |state: EditState| -> Vec<&str> { EDIT_KEYS.iter().map(|(t, _)| *t).filter(|t| state.allows(t)).collect() };
        // Nothing focused, nothing selected: only Select All.
        assert_eq!(enabled(EditState::default()), ["Select All"]);
        // A mail body's selection: Copy.
        assert_eq!(enabled(EditState { plain_selection: true, ..Default::default() }), ["Copy", "Select All"]);
        // A field with the caret: Paste.
        assert_eq!(enabled(EditState { field: true, ..Default::default() }), ["Paste", "Select All"]);
        // A field with text selected: Cut, Copy, Paste.
        assert_eq!(enabled(EditState { field: true, field_selection: true, ..Default::default() }), ["Cut", "Copy", "Paste", "Select All"]);
        // The compose body after typing: Undo; after undoing: Redo.
        assert_eq!(enabled(EditState { field: true, can_undo: true, ..Default::default() }), ["Undo", "Paste", "Select All"]);
        assert_eq!(enabled(EditState { field: true, can_redo: true, ..Default::default() }), ["Redo", "Paste", "Select All"]);
        assert_eq!(edit_item(&Cut), Some("Cut"));
        assert_eq!(edit_item(&Zoom), None);
    }

    fn titles(menu: &Menu) -> Vec<String> {
        menu.items
            .iter()
            .map(|item| match item {
                MenuItem::Separator => "---".to_owned(),
                MenuItem::Action { name, .. } => name.to_string(),
                MenuItem::Submenu(m) => m.name.to_string(),
                MenuItem::SystemMenu(m) => m.name.to_string(),
            })
            .collect()
    }

    /// Tauri 2's `Menu::default` on macOS, item for item (tauri-2.12.7 src/menu/menu.rs with
    /// muda 0.20's predefined titles).
    #[test]
    fn the_menus_are_the_shipping_apps() {
        let menus = menus();
        let names: Vec<_> = menus.iter().map(|m| m.name.to_string()).collect();
        assert_eq!(names, ["Waft", "File", "Edit", "View", "Window", "Help"]);
        assert_eq!(titles(&menus[0]), ["About Waft", "---", "Services", "---", "Hide Waft", "Hide Others", "---", "Quit Waft"]);
        assert_eq!(titles(&menus[1]), ["Close Window"]);
        assert_eq!(titles(&menus[2]), ["Undo", "Redo", "---", "Cut", "Copy", "Paste", "Select All"]);
        assert_eq!(titles(&menus[3]), ["Toggle Full Screen"]);
        assert_eq!(titles(&menus[4]), ["Minimize", "Zoom", "---", "Close Window"]);
        assert!(titles(&menus[5]).is_empty());
    }

    #[test]
    fn the_edit_items_type_the_system_shortcuts() {
        for (title, key) in EDIT_KEYS {
            let keystroke = Keystroke::parse(key).unwrap();
            assert!(keystroke.modifiers.platform, "{title}");
        }
        assert!(Keystroke::parse(EDIT_KEYS[1].1).unwrap().modifiers.shift);
    }
}
