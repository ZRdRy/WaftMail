// Injected into system/ on hosted runners only. All UI work stays on GPUI's main thread.
use super::{main_window, notify::{self, Permission}, System};
use gpui::{App, AsyncApp};
use serde_json::json;
use std::{path::Path, sync::atomic::{AtomicUsize, Ordering}, time::Duration};
use waftmail_core::notification_desktop as fixture;

static REQUESTS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn requested() {
    REQUESTS.fetch_add(1, Ordering::SeqCst);
}

fn record(name: &str, value: serde_json::Value) {
    let dir = Path::new(env!("WAFT_NOTIFICATION_SMOKE_DIR"));
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, value.to_string()).unwrap();
    std::fs::rename(tmp, dir.join(format!("{name}.json"))).unwrap();
}

async fn wait(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

async fn permission(cx: &mut AsyncApp) -> String {
    let (tx, rx) = futures::channel::oneshot::channel();
    cx.update(|cx| cx.global::<System>().notifier.permission(false, Box::new(move |p| { let _ = tx.send(p); })));
    match rx.await.unwrap() {
        Permission::NotDetermined => "notDetermined".into(),
        state => format!("{state:?}").to_ascii_lowercase(),
    }
}

fn window_state(cx: &mut AsyncApp) -> serde_json::Value {
    cx.update(|cx| {
        let main = main_window(cx).unwrap();
        #[cfg(target_os = "macos")]
        let minimized = super::macos::window_minimized(main.view as *mut _);
        #[cfg(target_os = "windows")]
        let minimized = unsafe { super::window::IsIconic(main.hwnd) != 0 };
        json!({"minimized": minimized, "focused": notify::waft_in_front(cx), "visible": super::window::on_screen(&main)})
    })
}

pub(super) fn start(cx: &mut App) {
    assert!(!crate::identity::production());
    assert!(std::env::var_os("WAFT_NOTIFY_LOG").is_none());
    let core = cx.global::<System>().core.clone().unwrap();
    assert!(core.mail_started());
    cx.spawn(async move |cx| {
        let dir = Path::new(env!("WAFT_NOTIFICATION_SMOKE_DIR"));
        let initial = permission(cx).await;
        if dir.join("check-system-off").exists() {
            record("system-off", json!({"state": initial}));
            cx.update(|cx| cx.quit());
            return;
        }
        record("permission-before", json!({"state": initial, "identifier": crate::identity::IDENTIFIER}));
        if initial == "notDetermined" {
            for _ in 0..120 {
                if dir.join("request-permission").exists() { break; }
                wait(cx, 250).await;
            }
            cx.update(notify::request_permission);
        }
        #[cfg(target_os = "macos")]
        for _ in 0..130 {
            if permission(cx).await == "allowed" { break; }
            wait(cx, 500).await;
        }
        record("permission-after", json!({"state": permission(cx).await}));
        fixture::prepare(&core);
        cx.update(|cx| {
            main_window(cx).unwrap().handle.update(cx, |_, window, _| window.minimize_window()).unwrap();
        });
        for _ in 0..80 {
            if window_state(cx)["minimized"] == true && window_state(cx)["focused"] == false { break; }
            wait(cx, 100).await;
        }
        for (n, trigger) in [(1, "import"), (2, "deliver")] {
            let window = window_state(cx);
            assert_eq!(window["minimized"], true);
            assert_eq!(window["focused"], false);
            record(&format!("ready-{trigger}"), window);
            for _ in 0..240 {
                if dir.join(trigger).exists() { break; }
                wait(cx, 250).await;
            }
            assert!(dir.join(trigger).exists(), "missing observer trigger");
            let before = REQUESTS.load(Ordering::SeqCst);
            assert_eq!(before, 0);
            let timestamp = chrono::Utc::now().timestamp_millis();
            fixture::sync(core.clone(), n).await;
            for _ in 0..80 {
                if n == 1 || REQUESTS.load(Ordering::SeqCst) >= 1 { break; }
                wait(cx, 25).await;
            }
            let requests = REQUESTS.load(Ordering::SeqCst);
            assert_eq!(requests, n - 1);
            fixture::sync(core.clone(), n).await;
            wait(cx, 200).await;
            let duplicate = REQUESTS.load(Ordering::SeqCst) > requests;
            let window = window_state(cx);
            assert_eq!(window["minimized"], true);
            record(trigger, json!({"rows": n, "otherFolderFailed": true, "window": window,
                "requested": requests == 1, "timeMs": timestamp, "duplicate": duplicate, "entryPoint": "sync_account_now"}));
            assert!(!duplicate);
        }
        wait(cx, 10000).await;
        assert_eq!(REQUESTS.load(Ordering::SeqCst), 1);
        record("finished", json!({"ok": true}));
        cx.update(|cx| cx.quit());
    }).detach();
}
