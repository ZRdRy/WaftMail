//! Each message being written gets its own desktop window, like other Mac mail apps: it can be
//! moved beside the original message, several can be open at once, and the system's window
//! commands (close, minimise, full screen, window switching) apply to it.
//!
//! The main window hands over the draft to edit; the new window asks for it by its own label.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

use crate::commands::AppState;

pub const LABEL_PREFIX: &str = "compose-";
const WIDTH: f64 = 720.0;
const HEIGHT: f64 = 640.0;
const CASCADE: f64 = 26.0;

/// Drafts handed to compose windows, keyed by window label. An entry lives as long as its window.
#[derive(Default)]
pub struct ComposeWindows {
    drafts: Mutex<HashMap<String, Value>>,
    next: AtomicU64,
}

#[cfg(target_os = "macos")]
impl ComposeWindows {
    pub(crate) fn is_editing(&self, id: &str) -> bool {
        self.drafts.lock().map_or(true, |drafts| window_for_draft(&drafts, id).is_some())
    }
}

fn draft_id(draft: &Value) -> Option<&str> {
    draft.get("draftId").and_then(Value::as_str).filter(|id| !id.is_empty())
}

/// The window already editing this draft, if any. Two windows saving the same draft would
/// overwrite each other's work.
fn window_for_draft(drafts: &HashMap<String, Value>, id: &str) -> Option<String> {
    drafts
        .iter()
        .find(|(_, draft)| draft_id(draft) == Some(id))
        .map(|(label, _)| label.clone())
}

fn bring_forward(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
pub async fn open_compose_window(
    app: AppHandle,
    windows: State<'_, ComposeWindows>,
    state: State<'_, AppState>,
    draft: Value,
    title: String,
) -> Result<(), String> {
    // The main window's page does the follow-up once this message is sent or saved. If it was
    // released in the background, bring it back, still out of sight.
    let _ = crate::main_window::open(&app, crate::main_window::Then::StayHidden);
    let (label, cascade) = {
        let mut drafts = windows.drafts.lock().map_err(|_| "写信窗口状态异常")?;
        drafts.retain(|label, _| app.get_webview_window(label).is_some());
        if let Some(existing) = draft_id(&draft).and_then(|id| window_for_draft(&drafts, id)) {
            if let Some(window) = app.get_webview_window(&existing) {
                bring_forward(&window);
                return Ok(());
            }
        }
        let label = format!("{LABEL_PREFIX}{}", windows.next.fetch_add(1, Ordering::Relaxed) + 1);
        let cascade = (drafts.len() % 8) as f64 * CASCADE;
        drafts.insert(label.clone(), draft);
        (label, cascade)
    };

    // In lightweight mode the Dock icon comes back for the window about to appear.
    #[cfg(target_os = "macos")]
    crate::menu_bar::window_shown(&app);
    // Shown by the page once it has drawn, so the window never flashes blank.
    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("index.html".into()))
        // Let WebView2 deliver dropped files to the editor's HTML5 drop handler.
        .disable_drag_drop_handler()
        .title(title)
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(520.0, 420.0)
        .visible(false);
    builder = match app.get_webview_window("main").and_then(|main| {
        let scale = main.scale_factor().ok()?;
        let pos = main.outer_position().ok()?.to_logical::<f64>(scale);
        let size = main.outer_size().ok()?.to_logical::<f64>(scale);
        Some((pos, size))
    }) {
        Some((pos, size)) => builder.position(
            pos.x + ((size.width - WIDTH) / 2.0).max(24.0) + cascade,
            pos.y + ((size.height - HEIGHT) / 2.0).max(36.0) + cascade,
        ),
        None => builder.center(),
    };
    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .traffic_light_position(tauri::LogicalPosition::new(16.0, 20.0));
    }

    let window = match builder.build() {
        Ok(window) => window,
        Err(e) => {
            if let Ok(mut drafts) = windows.drafts.lock() {
                drafts.remove(&label);
            }
            return Err(format!("无法打开写信窗口: {e}"));
        }
    };

    if let Ok(settings) = state.db.get_settings() {
        crate::apply_window_theme(&app, &settings.theme);
    }

    let forget = app.clone();
    let closed = label.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            if let Some(windows) = forget.try_state::<ComposeWindows>() {
                if let Ok(mut drafts) = windows.drafts.lock() {
                    drafts.remove(&closed);
                }
            }
            #[cfg(target_os = "macos")]
            crate::menu_bar::window_hidden(&forget);
        }
    });

    // If the page fails to load it never asks to be shown; show it anyway so it can be closed.
    let fallback = window.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        if !fallback.is_visible().unwrap_or(true) {
            let _ = fallback.show();
            let _ = fallback.set_focus();
        }
    });
    Ok(())
}

/// The draft this compose window was opened with.
#[tauri::command]
pub fn compose_window_draft(window: WebviewWindow, windows: State<'_, ComposeWindows>) -> Option<Value> {
    windows.drafts.lock().ok()?.get(window.label()).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_the_window_already_editing_a_draft() {
        let mut drafts = HashMap::new();
        drafts.insert("compose-1".to_owned(), json!({ "draftId": "draft:a" }));
        drafts.insert("compose-2".to_owned(), json!({ "draftId": "draft:b" }));
        drafts.insert("compose-3".to_owned(), json!({ "draftId": "" }));
        assert_eq!(window_for_draft(&drafts, "draft:b").as_deref(), Some("compose-2"));
        assert_eq!(window_for_draft(&drafts, "draft:c"), None);
    }

    #[test]
    fn blank_draft_ids_never_match() {
        assert_eq!(draft_id(&json!({ "draftId": "" })), None);
        assert_eq!(draft_id(&json!({ "draftId": null })), None);
        assert_eq!(draft_id(&json!({})), None);
        assert_eq!(draft_id(&json!({ "draftId": "draft:x" })), Some("draft:x"));
    }
}
