//! `--demo settings-prefs-e2e` and `settings-prefs-e2e-check:<lang>:<preset>`, driven by
//! tests/settings_prefs_e2e.rs on a seeded data directory: 界面语言, 文字大小's preview and the
//! 快捷键方案 used as a person would, the keys pressed through the window's key bindings. Each
//! check prints `[settings-prefs-e2e] <step>: ok …` or `… FAIL …`, then `PASS` at the end.

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, ClipboardItem, Context, Focusable, Keystroke, WeakEntity, Window};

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

    // 列表密度 chosen with the pointer: the select clicked, the pointer moved onto another row
    // and a little within it, then the click. The list must stay where it opened, so the row
    // under the pointer is still the one it reached.
    this.update_in(cx, |app, window, cx| app.open_settings(Some("general"), window, cx))?;
    wait(cx, 400).await;
    let pointer = |cx: &mut AsyncWindowContext, at: gpui::Point<gpui::Pixels>, click: bool| {
        use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
        cx.update(|window, cx| {
            let modifiers = Modifiers::default();
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
            if click {
                let button = MouseButton::Left;
                window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent { button, position: at, modifiers, click_count: 1, first_mouse: false }), cx);
                window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button, position: at, modifiers, click_count: 1 }), cx);
            }
        })
    };
    let (anchor, viewport, choices, was) = this.update_in(cx, |app, window, _| {
        let anchor = app.settings.select_bounds.borrow().get("density").copied().unwrap_or_default();
        (anchor, window.viewport_size(), values::density_choices(), app.settings.values.list_density.clone())
    })?;
    pointer(cx, anchor.center(), true)?;
    wait(cx, 200).await;
    let opened = this.update(cx, |app, _| app.settings.select.as_ref().map(|p| p.highlighted))?;
    let chosen = choices.iter().position(|(value, _)| *value == was).unwrap_or(0);
    let target = (chosen + 1) % choices.len();
    let height = choices.len() as f32 * super::SELECT_ITEM + 2. * super::SELECT_PAD;
    let top = super::select_list_top(f32::from(anchor.top()), f32::from(anchor.size.height), chosen, height, f32::from(viewport.height));
    let row = gpui::point(anchor.left() + gpui::px(24.), gpui::px(top + super::SELECT_PAD + (target as f32 + 0.5) * super::SELECT_ITEM));
    pointer(cx, row, false)?;
    wait(cx, 150).await;
    pointer(cx, row + gpui::point(gpui::px(2.), gpui::px(1.)), false)?;
    wait(cx, 150).await;
    let lit = this.update(cx, |app, _| app.settings.select.as_ref().map(|p| p.highlighted))?;
    pointer(cx, row + gpui::point(gpui::px(2.), gpui::px(1.)), true)?;
    wait(cx, 200).await;
    let (now, open) = this.update(cx, |app, _| (app.settings.values.list_density.clone(), app.settings.select.is_some()))?;
    ok &= say(
        opened == Some(chosen) && lit == Some(target) && now == choices[target].0 && !open,
        "pointer select",
        format!("opened on {opened:?} (value {was:?}), over row {target} lit {lit:?}, clicked: {now:?}, list open {open}"),
    );
    this.update_in(cx, |app, window, cx| app.choose_setting("density", was.clone(), window, cx))?;

    ok &= field_clipboard_steps(this, cx).await?;

    // 文字大小: the preview moves to the new size over 150 ms.
    this.update_in(cx, |app, window, cx| {
        app.open_settings(Some("reading"), window, cx);
    })?;
    wait(cx, 300).await;
    let set_at = this.update_in(cx, |app, window, cx| {
        app.choose_setting("zoom", "1.25".into(), window, cx);
        Instant::now()
    })?;
    // Judged by time, not by frames: a slow machine may draw few frames (or none) inside the
    // 150 ms, and the size at a given time is what matters. Polled until the preview has the
    // new size as its target, then the transition itself is read: it must have set off when
    // the size was chosen (by the next frame), last 150 ms (0 would mean Reduce Motion), be
    // between the two sizes halfway through and at the new size at the end. Any poll that
    // lands while it moves must see a size between the two as well.
    let target = values::preview_size(1.25);
    let mut transition = None;
    let mut moving_seen = Vec::new();
    for _ in 0..200 {
        let (t, at) = this.update(cx, |app, _| (app.settings.preview.get(), Instant::now()))?;
        if let Some(t) = t.filter(|t| t.target() == target) {
            if t.remaining(at) > Duration::ZERO {
                moving_seen.push((at - t.started(), t.sample(at).0));
            }
            transition.get_or_insert(t);
            if t.remaining(at) == Duration::ZERO {
                break;
            }
        }
        wait(cx, 5).await;
    }
    wait(cx, 200).await;
    let end = this.update(cx, |app, _| app.settings.preview.get().map(|t| (t.target(), t.sample(Instant::now()).0)))?;
    let verdict = match transition {
        None => Err("the preview never took the new size as its target".to_string()),
        Some(t) => {
            let start = t.started();
            let from = t.sample(start).0;
            let half = t.sample(start + Duration::from_millis(75)).0;
            let last = t.sample(start + Duration::from_millis(150)).0;
            let between = |v: f32| (from.min(target) < v) && (v < from.max(target));
            let lag = start.saturating_duration_since(set_at);
            if t.span() != Duration::from_millis(150) {
                Err(format!("lasts {:?}, not 150 ms (Reduce Motion on?)", t.span()))
            } else if start < set_at || lag > Duration::from_millis(500) {
                Err(format!("set off {lag:?} after the size was chosen"))
            } else if !(between(half) && last == target) {
                Err(format!("from {from} at 75 ms {half}, at 150 ms {last}"))
            } else if let Some(bad) = moving_seen.iter().find(|(_, v)| !between(*v)) {
                Err(format!("at {:?} it showed {}", bad.0, bad.1))
            } else {
                Ok(format!("from {from}: {half} at 75 ms, {last} at 150 ms; set off {lag:?} after the choice; {} polls while moving: {moving_seen:?}", moving_seen.len()))
            }
        }
    };
    let verdict = verdict.and_then(|v| if end == Some((target, target)) { Ok(v) } else { Err(format!("then {end:?}")) });
    ok &= say(verdict.is_ok(), "preview size", match verdict { Ok(v) | Err(v) => v });

    // 界面语言: each of the six, saved and shown at once, the menu bar item's words too.
    #[cfg(target_os = "macos")]
    {
        this.update(cx, |app, cx| app.change_setting(Change::MenuBarMode(true), cx))?;
        wait(cx, 500).await;
    }
    this.update_in(cx, |app, window, cx| app.select_settings_page(Page::General, window, cx))?;
    // 显示新邮件详情: off until asked for, then saved.
    ok &= this.update(cx, |app, cx| {
        let stored = |app: &WaftApp| app.mailbox.core.as_ref().and_then(|c| c.settings().ok()).map(|s| s.show_notification_details);
        let before = stored(app);
        app.change_setting(Change::NotificationDetails(true), cx);
        let on = stored(app);
        app.change_setting(Change::NotificationDetails(false), cx);
        say((before, on, stored(app)) == (Some(false), Some(true), Some(false)), "notification details", format!("{before:?} then {on:?}"))
    })?;
    // 在程序坞图标上显示未读数: on by default; off clears the Dock icon at once, on counts again,
    // and mail read in the window comes off the count without waiting for the server.
    #[cfg(target_os = "macos")]
    {
        use crate::system::macos::dock_badge_label;
        let count = |this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext| {
            this.update(cx, |app, _| app.mailbox.core.as_ref().and_then(|c| c.unread_inbox_count().ok()).unwrap_or(0))
        };
        let unread = count(this, cx)?;
        let shown = dock_badge_label();
        this.update(cx, |app, cx| app.change_setting(Change::DockBadge(false), cx))?;
        let off = dock_badge_label();
        let stored = this.update(cx, |app, _| app.mailbox.core.as_ref().and_then(|c| c.settings().ok()).map(|s| s.dock_badge))?;
        this.update(cx, |app, cx| app.change_setting(Change::DockBadge(true), cx))?;
        wait(cx, 1000).await;
        let on = dock_badge_label();
        let ids = this.update(cx, |app, _| {
            let ids: Vec<String> = app.mailbox.threads.iter().filter(|t| t.unread && t.folder == "inbox").take(1).map(|t| t.id.clone()).collect();
            let _ = app.mailbox.apply(&ids, crate::app::ThreadAction::Read, "inbox");
            ids
        })?;
        wait(cx, 1000).await;
        let (left, read) = (count(this, cx)?, dock_badge_label());
        this.update(cx, |app, _| app.mailbox.apply(&ids, crate::app::ThreadAction::Unread, "inbox"))?.map_err(anyhow::Error::msg)?;
        wait(cx, 1000).await;
        let back = dock_badge_label();
        let label = unread.to_string();
        ok &= say(
            unread > 1 && shown == label && off.is_empty() && stored == Some(false) && on == label && left + 1 == unread && read == left.to_string() && back == label,
            "dock badge",
            format!("{unread} unread: shown {shown:?}, off {off:?} (stored {stored:?}), on {on:?}, one read {read:?}, unread again {back:?}"),
        );
    }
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

async fn field_clipboard_steps(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> anyhow::Result<bool> {
    let (name, body, clipboard) = this.update_in(cx, |app, window, cx| {
        app.select_settings_page(Page::Compose, window, cx);
        let editor = app.settings.signature.as_ref().expect("seeded account has signature fields");
        (editor.name.clone(), editor.body.clone(), cx.read_from_clipboard())
    })?;
    let (select, copy, cut, paste) = if cfg!(target_os = "macos") {
        ("cmd-a", "cmd-c", "cmd-x", "cmd-v")
    } else {
        ("ctrl-a", "ctrl-c", "ctrl-x", "ctrl-v")
    };
    let mut ok = true;
    for (field, text, expected) in [
        (name, "测试😀\r\n粘贴", "测试😀粘贴"),
        (body, "测试😀\r\n粘贴", "测试😀\n粘贴"),
    ] {
        cx.update(|window, cx| {
            field.update(cx, |f, cx| f.set_text("replace me", cx));
            window.focus(&field.focus_handle(cx), cx);
            cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
        })?;
        wait(cx, 150).await;
        press(select, cx)?;
        press(paste, cx)?;
        ok &= cx.update(|_, cx| {
            say(field.read(cx).text() == expected, "field paste", format!("expected {expected:?}"))
        })?;
        press(select, cx)?;
        press(copy, cx)?;
        ok &= cx.update(|_, cx| {
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            say(copied.as_deref() == Some(expected), "field copy", format!("copied {copied:?}"))
        })?;
        press(cut, cx)?;
        ok &= cx.update(|_, cx| say(field.read(cx).text().is_empty(), "field cut", "selection removed".into()))?;
        press(paste, cx)?;
        press(paste, cx)?;
        ok &= cx.update(|_, cx| {
            say(field.read(cx).text() == expected.repeat(2), "field paste at caret", "inserted twice".into())
        })?;
    }
    let password = this.update_in(cx, |app, window, cx| {
        app.accounts_demo("accounts-password", window, cx);
        app.mail.settings_password.as_ref().unwrap().input.clone()
    })?;
    ok &= edit_shortcuts("update password", password, crate::compose::input::TextInput::text, cx).await?;
    let host = this.update_in(cx, |app, window, cx| {
        app.accounts_demo("accounts-servers", window, cx);
        app.mail.accounts_page.servers.as_ref().unwrap().host.clone()
    })?;
    ok &= edit_shortcuts("server host", host, super::Field::text, cx).await?;
    let alias = this.update_in(cx, |app, window, cx| {
        app.accounts_demo("accounts-edit", window, cx);
        app.mail.accounts_page.editor.as_ref().unwrap().alias.clone()
    })?;
    ok &= edit_shortcuts("account alias", alias.clone(), super::Field::text, cx).await?;
    let original = cx.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("邮".repeat(61)));
        alias.read(cx).text().to_owned()
    })?;
    press(select, cx)?;
    press(paste, cx)?;
    let limited = cx.update(|_, cx| alias.read(cx).text() == "邮".repeat(60))?;
    press(if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" }, cx)?;
    let restored = cx.update(|_, cx| alias.read(cx).text() == original)?;
    ok &= say(limited && restored, "alias limit", format!("truncated {limited}, undo {restored}"));
    let username = this.update_in(cx, |app, window, cx| {
        app.webdav_demo("webdav-form", window, cx);
        app.settings.webdav.form.as_ref().unwrap().username.clone()
    })?;
    ok &= edit_shortcuts("WebDAV username", username.clone(), crate::compose::input::TextInput::text, cx).await?;
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("邮".repeat(257))))?;
    press(paste, cx)?;
    let limited = cx.update(|_, cx| username.read(cx).text() == "邮".repeat(256))?;
    press(if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" }, cx)?;
    let restored = cx.update(|_, cx| username.read(cx).text().is_empty())?;
    ok &= say(limited && restored, "WebDAV limit", format!("truncated {limited}, undo {restored}"));
    let (model, key) = this.update_in(cx, |app, window, cx| {
        app.select_settings_page(Page::Ai, window, cx);
        let page = app.settings.ai.page.as_ref().unwrap();
        (page.model.clone(), page.key.clone())
    })?;
    ok &= edit_shortcuts("AI model", model, super::Field::text, cx).await?;
    ok &= edit_shortcuts("AI key", key, super::Field::text, cx).await?;
    ok &= ai_feature_shortcuts(this, cx).await?;

    // Exercise a regular single-line input outside Settings with the mail shortcuts active.
    this.update_in(cx, |app, window, cx| {
        app.close_settings(window, cx);
        app.open_palette(window, cx);
    })?;
    wait(cx, 300).await;
    let search = cx.update(|window, cx| crate::compose::input::focused(window, cx))?
        .ok_or_else(|| anyhow::anyhow!("search field has no focus"))?;
    ok &= edit_shortcuts("mail search", search, crate::compose::input::TextInput::text, cx).await?;
    this.update_in(cx, |app, window, cx| {
        app.close_palette(window, cx);
        app.open_move_picker(app.targets(), window, cx);
    })?;
    wait(cx, 300).await;
    let filter = cx.update(|window, cx| crate::compose::input::focused(window, cx))?
        .ok_or_else(|| anyhow::anyhow!("folder filter has no focus"))?;
    ok &= edit_shortcuts("folder filter", filter, crate::compose::input::TextInput::text, cx).await?;
    this.update_in(cx, |app, window, cx| app.close_move_picker(window, cx))?;
    cx.update(|_, cx| cx.write_to_clipboard(clipboard.unwrap_or_else(|| ClipboardItem::new_string(String::new()))))?;
    Ok(ok)
}

async fn ai_feature_shortcuts(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> anyhow::Result<bool> {
    use super::ai::AiDetail;
    use super::ai_reply_page::PresetList;

    this.update_in(cx, |app, window, cx| app.show_ai_detail(Some(AiDetail::Reply), false, window, cx))?;
    wait(cx, 500).await;
    let mut ok = true;
    for (list, id, name) in [
        (PresetList::QuickReplies, "confirm", "quick reply"),
        (PresetList::Tones, "professional", "tone"),
    ] {
        let (label, prompt) = this.update_in(cx, |app, window, cx| {
            app.edit_ai_reply_preset(Some((list, id.into())), window, cx);
            app.ai_reply_page_fields().and_then(|(_, editing)| editing)
        })?.ok_or_else(|| anyhow::anyhow!("missing {name} fields"))?;
        ok &= edit_shortcuts(&format!("{name} name"), label, super::Field::text, cx).await?;
        ok &= edit_shortcuts(&format!("{name} prompt"), prompt, super::Field::text, cx).await?;
    }
    let guidance = this.update(cx, |app, _| app.ai_reply_page_fields().unwrap().0)?;
    ok &= edit_shortcuts("reply guidance", guidance, super::Field::text, cx).await?;

    this.update_in(cx, |app, window, cx| app.show_ai_detail(Some(AiDetail::Todos), false, window, cx))?;
    wait(cx, 500).await;
    let rules = this.update(cx, |app, _| app.settings.decision.todos.as_ref().unwrap().rules.clone())?;
    ok &= edit_shortcuts("todo rules", rules, super::Field::text, cx).await?;
    Ok(ok)
}

async fn edit_shortcuts<T: Focusable + 'static>(
    label: &str,
    field: gpui::Entity<T>,
    text: fn(&T) -> &str,
    cx: &mut AsyncWindowContext,
) -> anyhow::Result<bool> {
    let (select, copy, cut, paste, undo) = if cfg!(target_os = "macos") {
        ("cmd-a", "cmd-c", "cmd-x", "cmd-v", "cmd-z")
    } else {
        ("ctrl-a", "ctrl-c", "ctrl-x", "ctrl-v", "ctrl-z")
    };
    let original = cx.update(|window, cx| {
        window.focus(&field.focus_handle(cx), cx);
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
        text(field.read(cx)).to_owned()
    })?;
    wait(cx, 200).await;
    press(select, cx)?;
    press("t", cx)?;
    press(select, cx)?;
    press(copy, cx)?;
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()).as_deref() == Some("t"))?;
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into())))?;
    press(cut, cx)?;
    let removed = cx.update(|_, cx| {
        text(field.read(cx)).is_empty() && cx.read_from_clipboard().and_then(|item| item.text()).as_deref() == Some("t")
    })?;
    press(undo, cx)?;
    let restored = cx.update(|_, cx| text(field.read(cx)) == "t")?;
    // Whitespace never starts a connection test in the API key field.
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("  ".into())))?;
    press(paste, cx)?;
    let replaced = cx.update(|_, cx| text(field.read(cx)) == "  ")?;
    // Let the AI feature pages' 400 ms autosave run before undoing the paste.
    wait(cx, 600).await;
    press(undo, cx)?;
    let paste_undone = cx.update(|_, cx| text(field.read(cx)) == "t")?;
    press(undo, cx)?;
    let reset = cx.update(|_, cx| text(field.read(cx)) == original)?;
    Ok(say(
        copied && removed && restored && replaced && paste_undone && reset,
        label,
        format!("copy {copied}, cut {removed}, undo {restored}, replace selection {replaced}, undo paste {paste_undone}, multi-undo {reset}"),
    ))
}
