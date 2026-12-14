//! `waftmail.layout.v1` (useWaftmailStore.ts `readLayout` / `writeLayout`): the list's width
//! and whether the sidebar is folded, kept between runs. The window opens on them; folding or
//! unfolding the sidebar from its button or ⌘\ saves it, the other keys kept as they were. The
//! sidebar folding itself when the window narrows is not saved, as in the app. Kept in
//! `kv_settings` (`ui.layout.v1`); a move from the desktop app brings its value over
//! (src/web_storage.rs).

use gpui::Context;

use super::WaftApp;

const LAYOUT_KEY: &str = "layout.v1";

/// `{ listWidth?, sidebarCollapsed? }`, as `readLayout` reads it: what isn't there (or isn't a
/// number or a boolean) stays as it was.
fn parse(saved: &str) -> (Option<f32>, Option<bool>) {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(saved) else { return (None, None) };
    let width = map.get("listWidth").and_then(|v| v.as_f64()).filter(|w| w.is_finite()).map(|w| w as f32);
    let folded = map.get("sidebarCollapsed").and_then(|v| v.as_bool());
    (width, folded)
}

/// `{ ...readLayout(), ...patch }`.
fn merged(saved: Option<&str>, folded: bool) -> String {
    let mut map = match saved.and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()) {
        Some(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    map.insert("sidebarCollapsed".into(), folded.into());
    serde_json::Value::Object(map).to_string()
}

/// `{ ...readLayout(), listWidth }` (`setListWidth`, app/columns.rs).
fn merged_width(saved: Option<&str>, width: f32) -> String {
    let mut map = match saved.and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()) {
        Some(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    // A whole number as JSON.stringify writes it (`368`, not `368.0`).
    let value = if width.fract() == 0. && width.abs() < 1e9 { serde_json::json!(width as i64) } else { serde_json::json!(width) };
    map.insert("listWidth".into(), value);
    serde_json::Value::Object(map).to_string()
}

impl WaftApp {
    /// The saved layout, read before the first frame (as the store reads it at start).
    pub(super) fn load_layout(&mut self) {
        let Some(core) = self.mailbox.core.clone() else { return };
        let Some(saved) = core.ui_value(LAYOUT_KEY).ok().flatten() else { return };
        let (width, folded) = parse(&saved);
        if let Some(width) = width {
            self.list_width = width;
        }
        if let Some(folded) = folded {
            self.sidebar_collapsed = folded;
        }
    }

    /// `toggleSidebar`: fold or unfold, and remember it.
    pub(super) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        if let Some(core) = &self.mailbox.core {
            let saved = core.ui_value(LAYOUT_KEY).ok().flatten();
            core.save_ui_value(LAYOUT_KEY, &merged(saved.as_deref(), self.sidebar_collapsed));
        }
        cx.notify();
    }

    /// `writeLayout({ listWidth })`, the other keys kept.
    pub(super) fn save_list_width(&self) {
        if let Some(core) = &self.mailbox.core {
            let saved = core.ui_value(LAYOUT_KEY).ok().flatten();
            core.save_ui_value(LAYOUT_KEY, &merged_width(saved.as_deref(), self.list_width));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_reads_and_writes_as_the_store_does() {
        assert_eq!(parse(r#"{"listWidth":420,"sidebarCollapsed":true}"#), (Some(420.), Some(true)));
        assert_eq!(parse(r#"{"listWidth":"wide"}"#), (None, None));
        assert_eq!(parse("not json"), (None, None));
        // The width stays when the sidebar is folded (`{ ...readLayout(), ...patch }`).
        let saved = merged(Some(r#"{"listWidth":420}"#), true);
        assert_eq!(parse(&saved), (Some(420.), Some(true)));
        assert_eq!(parse(&merged(None, false)), (None, Some(false)));
        // The fold stays when the width is set (`setListWidth`).
        assert_eq!(parse(&merged_width(Some(r#"{"sidebarCollapsed":true}"#), 428.)), (Some(428.), Some(true)));
        assert_eq!(merged_width(None, 368.), r#"{"listWidth":368}"#);
    }
}
