//! What the interface keeps between runs (`Core::ui_value`): kept across reopening the data
//! directory, under its own key, without touching the app's settings.

use std::path::{Path, PathBuf};

use waftmail_core::Core;

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("waftmail-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn ui_values_survive_reopening_and_stay_apart_from_settings() {
    let dir = scratch("ui-values");
    let core = Core::open(&dir).unwrap();
    assert_eq!(core.ui_value("snooze.last").unwrap(), None);
    core.set_ui_value("snooze.last", "evening").unwrap();
    core.set_ui_value("snooze.last", "monday").unwrap();
    assert_eq!(core.ui_value("snooze.last").unwrap().as_deref(), Some("monday"));
    drop(core);

    let core = Core::open(&dir).unwrap();
    assert_eq!(core.ui_value("snooze.last").unwrap().as_deref(), Some("monday"));
    assert_eq!(core.ui_value("layout").unwrap(), None);
    // Stored as the JSON string, under `ui.`: the app's own rows are left alone.
    let conn = rusqlite::Connection::open(core.database_path()).unwrap();
    let json: String = conn
        .query_row("SELECT value_json FROM kv_settings WHERE key = 'ui.snooze.last'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(json, "\"monday\"");
    let plain: i64 = conn
        .query_row("SELECT COUNT(*) FROM kv_settings WHERE key = 'snooze.last'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(plain, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `get_settings`: the defaults until the app saves its settings, then what it saved. The
/// desktop app writes them as camelCase JSON under `app_settings`.
#[test]
fn settings_read_what_the_app_saved() {
    let dir = scratch("settings");
    let core = Core::open(&dir).unwrap();
    assert!(!core.settings().unwrap().confirm_before_trash);

    let mut saved = serde_json::to_value(core.settings().unwrap()).unwrap();
    saved["confirmBeforeTrash"] = serde_json::Value::Bool(true);
    let conn = rusqlite::Connection::open(core.database_path()).unwrap();
    conn.execute(
        "INSERT INTO kv_settings (key, value_json) VALUES ('app_settings', ?1)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        [saved.to_string()],
    )
    .unwrap();
    assert!(core.settings().unwrap().confirm_before_trash);

    // A change saved here is what the app reads next, the rest kept.
    let mut settings = core.settings().unwrap();
    assert!(settings.darken_messages);
    settings.darken_messages = false;
    core.save_settings(&settings).unwrap();
    drop(core);
    let core = Core::open(&dir).unwrap();
    let read = core.settings().unwrap();
    assert!(!read.darken_messages);
    assert!(read.confirm_before_trash);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `save_ui_value` (what the window uses): reads back at once, lands in the order it was set,
/// and is in the database once flushed, also after reopening.
#[test]
fn background_ui_saves_read_back_at_once_and_land_in_order() {
    let dir = scratch("ui-background");
    let core = Core::open(&dir).unwrap();
    for i in 0..50 {
        core.save_ui_value("moveTargets.v1", &format!("[{i}]"));
        assert_eq!(core.ui_value("moveTargets.v1").unwrap().as_deref(), Some(format!("[{i}]").as_str()));
    }
    // A value set now, while others may still be waiting, is not overwritten by them.
    core.save_ui_value("snooze.last", "evening");
    core.set_ui_value("snooze.last", "monday").unwrap();
    core.flush_ui_values().unwrap();
    assert_eq!(core.ui_value("snooze.last").unwrap().as_deref(), Some("monday"));
    drop(core);

    let core = Core::open(&dir).unwrap();
    assert_eq!(core.ui_value("moveTargets.v1").unwrap().as_deref(), Some("[49]"));
    assert_eq!(core.ui_value("snooze.last").unwrap().as_deref(), Some("monday"));
    let _ = std::fs::remove_dir_all(&dir);
}
