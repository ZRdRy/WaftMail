//! `--demo settings-prefs-e2e` and `settings-prefs-e2e-check:<lang>:<preset>`, driven by
//! tests/settings_prefs_e2e.rs on a seeded data directory: 界面语言, 文字大小's preview and the
//! 快捷键方案 used as a person would, the keys pressed through the window's key bindings. Each
//! check prints `[settings-prefs-e2e] <step>: ok …` or `… FAIL …`, then `PASS` at the end.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, Context, Keystroke, WeakEntity, Window};

use super::values::{self, Change, Page};
use super::WaftApp;

const TAG: &str = "[settings-prefs-e2e]";

fn say(ok: bool, step: &str, detail: String) -> bool {
    println!("{TAG} {step}: {} {detail}", if ok { "ok" } else { "FAIL" });
    ok
}

/// The keys bound to `action` where the mail list has the focus, as `shift-i`.
fn keys_for(window: &Window, app: &WaftApp, action: &dyn gpui::Action) -> Vec<String> {
    let mut keys: Vec<String> = window
        .bindings_for_action_in(action, &app.focus)
        .iter()
        .filter_map(|b| b.keystrokes().first().map(|k| k.inner().clone()))
        .filter(|k| !k.modifiers.platform && !k.modifiers.control)
        .map(|k| format!("{}{}", if k.modifiers.shift { "shift-" } else { "" }, k.key))
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

async fn wait(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

fn press(key: &'static str, cx: &mut AsyncWindowContext) -> anyhow::Result<bool> {
    let keystroke = Keystroke::parse(key)?;
    cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx))
}

fn stored_language(app: &WaftApp) -> String {
    app.mailbox.core.as_ref().and_then(|c| c.settings().ok()).map(|s| s.language).unwrap_or_default()
}

impl WaftApp {
    pub(super) fn run_prefs_e2e(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let passed = prefs_steps(&this, cx).await.unwrap_or_else(|e| say(false, "run", format!("{e:#}")));
            println!("{TAG} {}", if passed { "PASS" } else { "FAIL" });
        })
        .detach();
    }

    /// A later launch on the same data directory: the language `lang` (`system`: the one a
    /// first run adopts from this system) and the scheme `preset` are what the window opens with.
    pub(super) fn run_prefs_check(&mut self, args: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            wait(cx, 800).await;
            let passed = this
                .update_in(cx, |app, window, _| {
                    let (lang, preset) = args.split_once(':').unwrap_or((args.as_str(), "modern"));
                    let expected = if lang == "system" { values::detect_ui_language(&values::system_languages()) } else { lang };
                    let stored = stored_language(app);
                    let mut ok = say(
                        stored == expected && app.lang.tag() == expected,
                        "reopened language",
                        format!("stored {stored:?}, shown {}, expected {expected}", app.lang.tag()),
                    );
                    let next = keys_for(window, app, &super::super::NextMail);
                    let wanted: &[&str] = if preset == "gmail" { &["j"] } else { &["down", "j"] };
                    ok &= say(
                        app.settings.values.shortcut_preset == preset && next == wanted,
                        "reopened scheme",
                        format!("{} with next-mail keys {next:?}", app.settings.values.shortcut_preset),
                    );
                    ok
                })
                .unwrap_or(false);
            println!("{TAG} {}", if passed { "PASS" } else { "FAIL" });
        })
        .detach();
    }
}

async fn prefs_steps(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> anyhow::Result<bool> {
    // Started with `--lang ja` on a new data directory: that language was saved (`adoptSettings`).
    let mut ok = this.update(cx, |app, _| {
        let stored = stored_language(app);
        say(stored == "ja" && app.lang.tag() == "ja", "adopted", format!("stored {stored:?}, shown {}", app.lang.tag()))
    })?;
    wait(cx, 1000).await;
    this.update_in(cx, |app, window, cx| window.focus(&app.focus.clone(), cx))?;
    wait(cx, 100).await;

    // Waft 现代: ↑ ↓ (and J K) move, A and ⇧I do nothing.
    ok &= this.update_in(cx, |app, window, _| {
        let next = keys_for(window, app, &super::super::NextMail);
        let all = keys_for(window, app, &crate::compose::ReplyAllMail);
        let read = keys_for(window, app, &super::super::ToggleRead);
        say(next == ["down", "j"] && all == ["shift-r"] && read == ["u"], "modern keys", format!("next {next:?}, reply all {all:?}, read {read:?}"))
    })?;
    let before = this.update(cx, |app, _| app.selected.clone())?;
    press("down", cx)?;
    wait(cx, 150).await;
    let after = this.update(cx, |app, _| app.selected.clone())?;
    ok &= say(before.is_some() && after != before, "modern down", format!("{before:?} -> {after:?}"));

    // Gmail 经典 chosen on 快捷键.
    this.update_in(cx, |app, window, cx| {
        app.open_settings(Some("shortcuts"), window, cx);
        app.choose_setting("shortcut-preset", "gmail".into(), window, cx);
        app.close_settings(window, cx);
    })?;
    wait(cx, 300).await;
    ok &= this.update_in(cx, |app, window, _| {
        let next = keys_for(window, app, &super::super::NextMail);
        let previous = keys_for(window, app, &super::super::PreviousMail);
        let all = keys_for(window, app, &crate::compose::ReplyAllMail);
        let read = keys_for(window, app, &super::super::ToggleRead);
        say(
            next == ["j"] && previous == ["k"] && all == ["a", "shift-a", "shift-r"] && read == ["shift-i", "u"],
            "gmail keys",
            format!("next {next:?}, previous {previous:?}, reply all {all:?}, read {read:?}"),
        )
    })?;
    let before = this.update(cx, |app, _| app.selected.clone())?;
    let down = press("down", cx)?;
    wait(cx, 150).await;
    let after_down = this.update(cx, |app, _| app.selected.clone())?;
    press("j", cx)?;
    wait(cx, 150).await;
    let after_j = this.update(cx, |app, _| app.selected.clone())?;
    ok &= say(
        after_down == before && after_j != before && after_j.is_some(),
        "gmail down and j",
        format!("down handled {down}: {before:?} -> {after_down:?}; j -> {after_j:?}"),
    );
    let unread = |app: &WaftApp| app.selected.as_ref().and_then(|id| app.mailbox.threads.iter().find(|t| &t.id == id)).map(|t| t.unread);
    let was = this.update(cx, |app, _| unread(app))?;
    press("shift-i", cx)?;
    wait(cx, 200).await;
    let now = this.update(cx, |app, _| unread(app))?;
    ok &= say(was.is_some() && now == was.map(|u| !u), "gmail shift-i", format!("unread {was:?} -> {now:?}"));

    // 文字大小: the preview moves to the new size over 150 ms.
    this.update_in(cx, |app, window, cx| {
        app.open_settings(Some("reading"), window, cx);
    })?;
    wait(cx, 300).await;
    let set_at = this.update_in(cx, |app, window, cx| {
        app.choose_setting("zoom", "1.25".into(), window, cx);
        Instant::now()
    })?;
    wait(cx, 50).await;
    let sample = |app: &WaftApp| app.settings.preview.get().map(|t| (t.target(), t.sample(Instant::now()).0));
    let mid = this.update(cx, |app, _| sample(app))?;
    let mid_at = set_at.elapsed();
    wait(cx, 400).await;
    let end = this.update(cx, |app, _| sample(app))?;
    let target = values::preview_size(1.25);
    ok &= say(
        matches!(mid, Some((t, v)) if t == target && v > 13.5 && v < target) && end == Some((target, target)),
        "preview size",
        format!("{mid:?} after {mid_at:?}, then {end:?}"),
    );

    // 界面语言: each of the six, saved and shown at once, the menu bar item's words too.
    #[cfg(target_os = "macos")]
    {
        this.update(cx, |app, cx| app.change_setting(Change::MenuBarMode(true), cx))?;
        wait(cx, 500).await;
    }
    this.update_in(cx, |app, window, cx| app.select_settings_page(Page::General, window, cx))?;
    for tag in ["en", "zh-Hant", "es", "zh-CN", "ja", "fr"] {
        this.update_in(cx, |app, window, cx| app.choose_setting("language", tag.into(), window, cx))?;
        wait(cx, 120).await;
        ok &= this.update(cx, |app, cx| {
            let stored = stored_language(app);
            let title = app.lang.t("通用");
            let labels = crate::system::shell::shown_labels(cx);
            let (open, quit) = waftmail_core::system::tray_labels(tag);
            let words_ok = if cfg!(target_os = "macos") {
                labels.get(1) == Some(&open.to_string())
                    && labels.get(2) == Some(&waftmail_core::system::menu_bar_compose_label(tag).to_string())
                    && labels.get(3) == Some(&quit.to_string())
            } else {
                labels.is_empty() || (labels.first() == Some(&open.to_string()) && labels.get(1) == Some(&quit.to_string()))
            };
            say(
                stored == tag && app.lang.tag() == tag && app.settings.values.language == tag && words_ok,
                &format!("language {tag}"),
                format!("stored {stored:?}, shown {}, page title {title:?}, menu {labels:?}", app.lang.tag()),
            )
        })?;
    }
    this.update(cx, |app, cx| {
        #[cfg(target_os = "macos")]
        app.change_setting(Change::MenuBarMode(false), cx);
        let _ = (app, cx);
    })?;
    Ok(ok)
}
