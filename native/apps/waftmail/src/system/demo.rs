//! `--demo system-…`: this module's pieces run in the real app, for tests/system_e2e.rs and
//! for screenshots. Each prints what it saw (`system: …` lines) and quits.
//!
//! - `system-menu`: the main menu as AppKit holds it.
//! - `system-notch-preview`: the sign-in notch measured for a screen with and without a camera
//!   housing, a code and a link, in every language; then each put on this screen in turn for
//!   a screenshot.
//! - `system-notch`: the real panel on this screen, timed until it folds away.
//! - `system-menu-bar`: 轻量模式 for this run (not saved): the item, its count, the
//!   first-time bubble, the Dock icon leaving when the window is closed and coming back.
//! - `system-close`: the window's close button with 关闭窗口后继续在后台收信, then the window
//!   brought back as the Dock does.
//! - `system-frame`: the window's place as it opened, kept for the next run.
//! - `system-background:<imap>:<smtp>`: an account on loopback servers, synced, then the
//!   window closed to the background; the run goes on (tests/system_e2e.rs measures it).
//!   Once something was announced (`WAFT_NOTIFY_LOG` written), the sign-in notch is watched
//!   (macOS): each change is said, and after it first folds, 刘海验证码 is turned off.
//! - `system-notify`: new mail with "a Waft window is in front" told to the app (nothing
//!   shown), then hidden (a notification, through `WAFT_NOTIFY_LOG`), then a click on it; then
//!   once more with the window really in front, if macOS lets it come forward.
//! - `system-permission-row`: 通用's NotificationPermissionRow, its buttons clicked where they
//!   are drawn, against the recording notifier.
//! - `system-notch-buttons`: the live notch panel's 复制 and 打开链接, clicked.
//! - `system-edit-menu`: the Edit menu as AppKit validates it, for a mail body's selection, a
//!   compose field and the compose body.
//! - `system-quit-keeps-drafts`: ⌘Q right after typing in a compose window; `system-draft:<id>`
//!   says what is stored for that draft.
//! - `system-release`: the hidden window let go after the wait and built again, as it was,
//!   by the Dock, the menu bar item and a notification; held by a dialog and a compose window;
//!   built out of sight for 写新邮件 (release.rs).
//! - `system-release-send:<imap>:<smtp>`: a delayed send going out while there is no window,
//!   its result shown once in the window built again.
//! - `system-release-probe`: the process's memory with the window shown, hidden, let go and
//!   built again.
//! - `system-send-files:<n>`: `n` letters other starts bring files for (send_files.rs): what is
//!   in each, what is stored once it is closed, and what is in it opened again. The files go
//!   to `WAFT_SEND_FILES_OUT`. With `:locked`, the last one comes while the app is locked.
//! - `system-explorer-menu:<n>`: Explorer's menu turned on, `n` letters from it, and off.
//! - `system-settings-notify-<state>`: 通用 with the permission row in that state (screenshots).

use std::time::{Duration, Instant};

use gpui::{App, AsyncApp};

use super::{send, window, SystemEvent};

async fn wait(cx: &mut AsyncApp, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Runs `name` if it is one of these; returns whether it was.
pub fn run(name: &str, cx: &mut App) -> bool {
    match name {
        #[cfg(target_os = "macos")]
        "system-menu" => {
            cx.spawn(async |cx| {
                wait(cx, 500).await;
                cx.update(|cx| {
                    for line in super::macos::describe_main_menu().lines() {
                        println!("system: menu {line}");
                    }
                    cx.quit();
                });
            })
            .detach();
        }
        #[cfg(target_os = "macos")]
        "system-notch-preview" => {
            cx.spawn(async |cx| {
                wait(cx, 300).await;
                cx.update(|_| notch_measures());
                notch_pins(cx).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        #[cfg(target_os = "macos")]
        "system-notch" => {
            cx.spawn(async |cx| {
                wait(cx, 500).await;
                let notch = sample_notch(false, "zh-CN");
                send(SystemEvent::SignInNotch(notch));
                wait(cx, 300).await;
                let started = Instant::now();
                println!("system: notch shown {}", cx.update(|_| super::macos::notch_showing()));
                while cx.update(|_| super::macos::notch_showing()) && started.elapsed() < Duration::from_secs(40) {
                    wait(cx, 250).await;
                }
                println!("system: notch folded after {:.1}s", started.elapsed().as_secs_f64());
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        "system-menu-bar" => {
            cx.spawn(async |cx| {
                wait(cx, 600).await;
                cx.update(|cx| {
                    let mut settings = super::settings(cx);
                    settings.menu_bar_mode = true;
                    settings.close_to_tray = true;
                    if let Some(system) = super::system_mut(cx) {
                        system.settings = settings.clone();
                    }
                    super::shell::apply(cx, &settings);
                });
                wait(cx, 1500).await;
                cx.update(|cx| {
                    let (unread, item) = super::shell::shown_count(cx).unwrap_or((0, false));
                    println!("system: menu bar item {item} unread {unread} in view {:?}", super::shell::icon_in_view(cx));
                    #[cfg(target_os = "macos")]
                    println!("system: dock badge {:?}", super::macos::dock_badge_label());
                    println!("system: bubble {}", super::shell::show_bubble_now(cx));
                    #[cfg(target_os = "macos")]
                    if let Some([x, y, w, h]) = super::shell::item_frame(cx) {
                        println!("system: item frame {x} {y} {w} {h}");
                    }
                });
                wait(cx, 2500).await;
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |_, w, cx| window::should_close_main(w, cx));
                    }
                });
                wait(cx, 2500).await;
                cx.update(|cx| println!("system: after close dock hidden {}", super::shell::dock_hidden(cx)));
                // 打开 Waft in the item's menu, chosen as a click chooses it.
                #[cfg(target_os = "macos")]
                cx.update(|cx| println!("system: chose open {}", super::shell::choose_in_item_menu(cx, "open")));
                #[cfg(not(target_os = "macos"))]
                send(SystemEvent::Show);
                wait(cx, 800).await;
                cx.update(|cx| {
                    let shown = super::main_window(cx).is_some_and(|m| window::on_screen(&m));
                    println!("system: after show dock hidden {} window shown {shown}", super::shell::dock_hidden(cx));
                });
                // The unread line in the item's menu: the newest unread conversation opens.
                let selected = |cx: &mut AsyncApp| {
                    cx.update(|cx| super::main_window(cx)?.handle.read_with(cx, |app, _| app.selected_conversation()).ok().flatten())
                };
                let newest = cx.update(|cx| super::system_mut(cx).and_then(|system| system.core.as_ref().and_then(super::notify::newest_unread)));
                // From another conversation: the sample mailbox may start on that one.
                let other = cx.update(|cx| {
                    let query = waftmail_core::ThreadQuery { limit: 10, ..waftmail_core::ThreadQuery::role("inbox") };
                    let threads = super::system_mut(cx)?.core.as_ref()?.list_threads(&query).ok()?;
                    threads.into_iter().map(|t| t.id).find(|id| Some(id) != newest.as_ref())
                });
                send(SystemEvent::OpenConversation(other.clone()));
                let started = Instant::now();
                while selected(cx) != other && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                println!("system: unread before {}", newest.is_some() && other.is_some() && selected(cx) == other);
                #[cfg(target_os = "macos")]
                cx.update(|cx| println!("system: chose unread {}", super::shell::choose_in_item_menu(cx, "unread")));
                #[cfg(not(target_os = "macos"))]
                send(SystemEvent::OpenNewestUnread);
                let started = Instant::now();
                while selected(cx) != newest && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                println!("system: unread opened {}", selected(cx) == newest);
                // 写新邮件 in the item's menu: a compose window, the main window staying where
                // it is.
                let before = cx.update(|cx| cx.windows().len());
                #[cfg(target_os = "macos")]
                cx.update(|cx| println!("system: chose compose {}", super::shell::choose_in_item_menu(cx, "compose")));
                #[cfg(not(target_os = "macos"))]
                send(SystemEvent::Compose);
                let started = Instant::now();
                while cx.update(|cx| cx.windows().len()) <= before && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                wait(cx, 500).await;
                cx.update(|cx| {
                    let main = super::main_window(cx).map(|m| gpui::AnyWindowHandle::from(m.handle).window_id());
                    let compose = cx.windows().into_iter().filter(|w| Some(w.window_id()) != main).count();
                    println!("system: compose windows {compose}");
                    cx.quit();
                });
            })
            .detach();
        }
        name if name.starts_with("system-send-files:") || name.starts_with("system-explorer-menu:") => {
            let mut parts = name.split(':');
            let menu = parts.next() == Some("system-explorer-menu");
            let letters = parts.next().and_then(|n| n.parse().ok()).unwrap_or(1);
            let locked = parts.next() == Some("locked");
            cx.spawn(async move |cx| {
                if menu {
                    println!("system: menu on {:?}", cx.update(|cx| super::explorer_menu::set(true, cx)));
                }
                if let Err(e) = letters_with_files(cx, letters, locked).await {
                    println!("system: FAIL: {e}");
                }
                if menu {
                    println!("system: menu off {:?}", cx.update(|cx| super::explorer_menu::set(false, cx)));
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        "system-close" => {
            cx.spawn(async |cx| {
                wait(cx, 800).await;
                cx.update(|cx| {
                    let Some(main) = super::main_window(cx) else { return };
                    let closes = main.handle.update(cx, |_, w, cx| window::should_close_main(w, cx)).unwrap_or(true);
                    println!("system: close lets the window close {closes} shown {}", window::on_screen(&main));
                });
                wait(cx, 1500).await;
                send(SystemEvent::Show);
                wait(cx, 800).await;
                cx.update(|cx| {
                    let shown = super::main_window(cx).is_some_and(|m| window::on_screen(&m));
                    println!("system: reopened shown {shown}");
                    cx.quit();
                });
            })
            .detach();
        }
        "system-frame" => {
            cx.spawn(async |cx| {
                wait(cx, 800).await;
                cx.update(|cx| {
                    let Some(main) = super::main_window(cx) else { return };
                    let _ = main.handle.update(cx, |_, w, cx| {
                        // What was asked, what AppKit gave, and the screen (for a machine where
                        // the frame differs).
                        if let Some((asked, got)) = window::last_opening() {
                            let display = w.display(cx).map(|d| (d.bounds(), d.visible_bounds()));
                            println!("system: place asked {asked:?} opened {got:?} screen {display:?} scale {}", w.scale_factor());
                        }
                        if let Some(frame) = window::current_frame(w, cx) {
                            println!("system: frame {}", frame.place());
                            println!("system: frame-screen {}", if frame.screen.is_some() { "kept" } else { "unknown" });
                        }
                        window::save_frame(w, cx);
                    });
                    if let Some(core) = cx.try_global::<super::System>().and_then(|s| s.core.clone()) {
                        let _ = core.flush_ui_values();
                    }
                    cx.quit();
                });
            })
            .detach();
        }
        "system-notify" => {
            cx.spawn(async |cx| {
                let log = std::env::var_os("WAFT_NOTIFY_LOG").map(std::path::PathBuf::from);
                let log_path = log.clone();
                let lines = move || log.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
                let news = || waftmail_core::NewMail { count: 2, text: "你有新邮件。".into(), ..Default::default() };
                let front = |cx: &mut AsyncApp, front: Option<bool>| {
                    cx.update(|cx| {
                        if let Some(system) = super::system_mut(cx) {
                            system.front = front;
                        }
                    })
                };
                wait(cx, 1000).await;
                // The rule, with "a Waft window is in front" said rather than won from the
                // system: in front, nothing is shown.
                front(cx, Some(true));
                send(SystemEvent::NewMail(news()));
                wait(cx, 800).await;
                println!("system: notify in front {}", lines().lines().count());
                let _ = log_reset(&log_path);
                // Hidden: one notification.
                front(cx, Some(false));
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        window::hide(&main, cx);
                    }
                });
                wait(cx, 1200).await;
                send(SystemEvent::NewMail(news()));
                wait(cx, 1200).await;
                let text = lines();
                println!("system: notify hidden {}", text.lines().count());
                let last = text.lines().last().and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok());
                let thread = last.as_ref().and_then(|l| l["thread"].as_str().map(str::to_owned));
                println!("system: notify body {:?} thread {:?}", last.as_ref().map(|l| l["body"].clone()), thread);
                // A click on it.
                front(cx, None);
                send(SystemEvent::OpenConversation(thread));
                wait(cx, 2500).await;
                cx.update(|cx| {
                    let Some(main) = super::main_window(cx) else { return };
                    let selected = main.handle.read_with(cx, |app, _| app.selected_conversation()).ok().flatten();
                    println!("system: notify opened {selected:?} shown {}", window::on_screen(&main));
                });
                // The same rule with the window really in front, when macOS lets Waft come
                // forward (another app may keep the focus; then that is said, not passed over).
                let _ = log_reset(&log_path);
                cx.update(|cx| {
                    cx.activate(true);
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |_, w, _| w.activate_window());
                    }
                });
                let started = Instant::now();
                while !cx.update(|cx| cx.active_window().is_some()) && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                if cx.update(|cx| cx.active_window().is_some()) {
                    send(SystemEvent::NewMail(news()));
                    wait(cx, 800).await;
                    println!("system: notify really in front active true shown {}", lines().lines().count());
                } else {
                    #[cfg(target_os = "macos")]
                    let frontmost = super::macos::frontmost_app();
                    #[cfg(not(target_os = "macos"))]
                    let frontmost = String::from("another app");
                    println!("system: notify really in front active false frontmost {frontmost}");
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        // The live panel's button, clicked: 复制 puts the code on the clipboard (kept and put
        // back around the test), turns to 已复制 and folds the panel 2.1 s later (kCopiedFor),
        // the pointer coming and going around the click as the desktop's own test moves it;
        // 打开链接 opens the link (recorded, not opened: a loopback address all the same) and
        // folds it.
        #[cfg(target_os = "macos")]
        "system-notch-buttons" => {
            use super::macos;
            cx.spawn(async |cx| {
                wait(cx, 500).await;
                send(SystemEvent::SignInNotch(sample_notch(false, "zh-CN")));
                wait(cx, 700).await;
                cx.update(|_| {
                    println!("system: notch code word {}", macos::notch_button_word());
                    macos::clipboard_save();
                    macos::notch_hover(true);
                    let clicked = macos::notch_click();
                    macos::notch_hover(false);
                    macos::notch_hover(true);
                    let copied = macos::clipboard_text();
                    macos::clipboard_restore();
                    println!("system: notch copy clicked {clicked} word {} clipboard {copied}", macos::notch_button_word());
                });
                let started = Instant::now();
                while cx.update(|_| macos::notch_showing()) && started.elapsed() < Duration::from_secs(20) {
                    wait(cx, 50).await;
                }
                println!("system: notch folded after copy {:.1}s", started.elapsed().as_secs_f64());
                let link = "https://127.0.0.1:9/waft-notch-test";
                let notch = waftmail_core::system::SignInNotch::for_letter("GitHub", None, Some(link), "en").expect("a notch for a link");
                cx.update(|_| macos::capture_opened_links(true));
                send(SystemEvent::SignInNotch(notch));
                wait(cx, 700).await;
                cx.update(|_| {
                    println!("system: notch link word {}", macos::notch_button_word());
                    println!("system: notch open clicked {}", macos::notch_click());
                });
                let started = Instant::now();
                while cx.update(|_| macos::notch_showing()) && started.elapsed() < Duration::from_secs(20) {
                    wait(cx, 50).await;
                }
                cx.update(|cx| {
                    println!("system: notch folded after open {:.1}s", started.elapsed().as_secs_f64());
                    println!("system: notch opened {}", macos::opened_links());
                    macos::capture_opened_links(false);
                    cx.quit();
                });
            })
            .detach();
        }
        // NotificationPermissionRow's buttons clicked where they are drawn (mouse events through
        // the window, as a click arrives), against the recording notifier
        // (`WAFT_NOTIFY_LOG`, `WAFT_NOTIFY_PERMISSION=notDetermined`): 允许通知 asks, and the
        // row follows the answer; 打开系统通知设置 opens the settings.
        "system-permission-row" => {
            use crate::app::settings::notification_row;
            cx.spawn(async |cx| {
                wait(cx, 800).await;
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |app, w, cx| app.open_general_settings(w, cx));
                    }
                });
                fn drawn(cx: &mut AsyncApp, id: &'static str) -> Option<gpui::Bounds<gpui::Pixels>> {
                    cx.update(|cx| notification_row::button_bounds(cx, id))
                }
                fn state(cx: &mut AsyncApp) -> Option<super::notify::Permission> {
                    cx.update(|cx| cx.try_global::<super::System>().and_then(|s| s.permission))
                }
                let started = Instant::now();
                while drawn(cx, "allow-notifications").is_none() && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                wait(cx, 300).await;
                println!(
                    "system: permission row {:?} allow {} open {}",
                    state(cx),
                    drawn(cx, "allow-notifications").is_some(),
                    drawn(cx, "open-notification-settings").is_some()
                );
                if let Some(bounds) = drawn(cx, "allow-notifications") {
                    cx.update(|cx| click(cx, bounds.center()));
                }
                let started = Instant::now();
                while state(cx) != Some(super::notify::Permission::Allowed) && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                wait(cx, 400).await;
                println!(
                    "system: permission after allow {:?} pending {} allow {} open {}",
                    state(cx),
                    cx.update(|cx| notification_row::row_state(cx).0),
                    drawn(cx, "allow-notifications").is_some(),
                    drawn(cx, "open-notification-settings").is_some()
                );
                if let Some(bounds) = drawn(cx, "open-notification-settings") {
                    cx.update(|cx| click(cx, bounds.center()));
                }
                wait(cx, 400).await;
                cx.update(|cx| {
                    println!("system: permission open failed {}", notification_row::row_state(cx).1);
                    let log = std::env::var_os("WAFT_NOTIFY_LOG").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
                    println!("system: permission asked {}", log.lines().collect::<Vec<_>>().join(" "));
                    cx.quit();
                });
            })
            .detach();
        }
        // The Edit menu as AppKit validates it (`update`, outside any GPUI update, as AppKit
        // does), for the window the test names (it holds whoever has the focus): nothing
        // selected; a mail body's selection; a compose field with the caret, then with text
        // selected; the compose body after typing, then after ⌘Z.
        #[cfg(target_os = "macos")]
        "system-edit-menu" => {
            use gpui::{AnyWindowHandle, Keystroke};
            fn front(cx: &mut AsyncApp, window: Option<AnyWindowHandle>) {
                cx.update(|cx| {
                    if let Some(system) = super::system_mut(cx) {
                        system.front_window = window;
                    }
                })
            }
            fn keys(cx: &mut AsyncApp, window: AnyWindowHandle, keys: &[&'static str]) {
                cx.update(|cx| {
                    let _ = window.update(cx, |_, w, cx| {
                        for key in keys {
                            w.dispatch_keystroke(Keystroke::parse(key).expect("a keystroke"), cx);
                        }
                    });
                })
            }
            cx.spawn(async |cx| {
                wait(cx, 2000).await;
                let Some(main) = cx.update(|cx| super::main_window(cx)) else { return };
                front(cx, Some(main.handle.into()));
                wait(cx, 300).await;
                println!("system: edit nothing {}", super::macos::edit_menu_state());
                // The body is read and laid out after the conversation is chosen: on a slow
                // machine that can take longer than the pause above.
                for _ in 0..150 {
                    if cx.update(|cx| main.handle.update(cx, |app, _, _| app.first_body_painted()).unwrap_or(false)) {
                        break;
                    }
                    wait(cx, 100).await;
                }
                let selected = cx.update(|cx| main.handle.update(cx, |app, _, cx| app.select_all_in_first_body(cx)).unwrap_or(false));
                wait(cx, 300).await;
                println!("system: edit body selection {selected} {}", super::macos::edit_menu_state());
                let open = cx.update(|cx| cx.windows().len());
                cx.update(|cx| {
                    let _ = main.handle.update(cx, |app, window, cx| app.compose_from_system(window, cx));
                });
                let started = Instant::now();
                while cx.update(|cx| cx.windows().len()) <= open && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                let main_id = AnyWindowHandle::from(main.handle).window_id();
                let Some(compose) = cx.update(|cx| cx.windows().into_iter().find(|w| w.window_id() != main_id)) else {
                    println!("system: edit no compose window");
                    cx.update(|cx| cx.quit());
                    return;
                };
                front(cx, Some(compose));
                wait(cx, 800).await;
                println!("system: edit field {}", super::macos::edit_menu_state());
                keys(cx, compose, &["h", "e", "l", "l", "o", "cmd-a"]);
                wait(cx, 300).await;
                println!("system: edit field selection {}", super::macos::edit_menu_state());
                cx.update(|cx| {
                    let _ = compose.update(cx, |root, window, cx| {
                        if let Ok(view) = root.downcast::<crate::compose::ComposeWindow>() {
                            view.update(cx, |view, cx| view.focus_body(window, cx));
                        }
                    });
                });
                wait(cx, 300).await;
                keys(cx, compose, &["x"]);
                wait(cx, 300).await;
                println!("system: edit body typed {}", super::macos::edit_menu_state());
                keys(cx, compose, &["cmd-z"]);
                wait(cx, 300).await;
                println!("system: edit body undone {}", super::macos::edit_menu_state());
                front(cx, None);
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        // What the hidden main window costs: the process's memory with the window shown
        // (after opening `WAFT_PROBE_OPEN` conversations in turn), hidden, and let go.
        // Prints `system: probe <phase>` and waits `WAFT_PROBE_PAUSE` ms (default 6000) for
        // the caller to measure.
        // ⌘Q right after typing in a compose window opened from the menu bar item's 写新邮件,
        // before the window's own autosave: the draft is kept (mod.rs `quit`).
        #[cfg(target_os = "macos")]
        "system-quit-keeps-drafts" => {
            cx.spawn(async |cx| {
                wait(cx, 1500).await;
                send(SystemEvent::Compose);
                let started = Instant::now();
                let compose = loop {
                    if let Some(handle) = cx.update(|cx| crate::compose::open_windows(cx).first().copied()) {
                        break Some(handle);
                    }
                    if started.elapsed() > Duration::from_secs(10) {
                        break None;
                    }
                    wait(cx, 100).await;
                };
                let Some(compose) = compose else {
                    println!("system: quit no compose window");
                    cx.update(|cx| cx.quit());
                    return;
                };
                wait(cx, 800).await;
                let id = cx.update(|cx| {
                    compose
                        .update(cx, |view, window, cx| {
                            view.type_message(&["quit@example.test"], "Kept on quit", "<p>Typed just now.</p>", window, cx);
                            view.draft_id().to_owned()
                        })
                        .unwrap_or_default()
                });
                println!("system: quit draft {id}");
                // Through the untyped handle, which doesn't hold the compose window: quitting
                // closes it.
                let window: gpui::AnyWindowHandle = compose.into();
                cx.update(|cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        window.dispatch_keystroke(gpui::Keystroke::parse("cmd-q").expect("a keystroke"), cx);
                    });
                });
            })
            .detach();
        }
        // What is stored for draft `<id>` (`draft_request`).
        name if name.starts_with("system-draft:") => {
            let id = name["system-draft:".len()..].to_owned();
            cx.spawn(async move |cx| {
                wait(cx, 800).await;
                let core = cx.update(|cx| cx.try_global::<super::System>().and_then(|s| s.core.clone()));
                let subject = match core {
                    Some(core) => cx.background_executor().spawn(async move { core.draft_request(&id) }).await.ok().flatten().map(|r| r.subject),
                    None => None,
                };
                println!("system: draft stored {subject:?}");
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        // The hidden window let go after the wait and built again by the Dock, the menu bar
        // item's 打开 Waft and a click on a notification, as it was; held by an open dialog
        // and by a compose window; built out of sight for 写新邮件; kept when shown in time
        // (release.rs). Each wait is on what it waits for, with a limit, not a fixed time.
        #[cfg(target_os = "macos")]
        "system-release" => {
            cx.spawn(async |cx| {
                let log = std::env::var_os("WAFT_NOTIFY_LOG").map(std::path::PathBuf::from);
                // Somewhere else than where it opens: a mailbox, its third conversation, scrolled.
                if !wait_until(cx, 15_000, |cx| on_main(cx, |app, _, _| app.first_body_painted()).unwrap_or(false)).await {
                    println!("system: release initial body did not paint");
                    cx.update(|cx| cx.quit());
                    return;
                }
                for step in 0..3u8 {
                    cx.update(|cx| on_main(cx, |app, _, cx| app.place_for_release_demo(step, cx)));
                    wait(cx, 1500).await;
                }
                if !ready_for_shot(cx, 1000).await {
                    println!("system: release before did not settle");
                    cx.update(|cx| cx.quit());
                    return;
                }
                let before = cx.update(|cx| {
                    println!("system: release before {}", describe(cx));
                    println!("system: release frame before {}", frame(cx));
                    window_shot(cx, "before")
                });
                // Hidden: let go after the wait; the database trimmed 15 s after hiding.
                let trims = super::release::trims();
                let gone = let_go(cx).await;
                cx.update(|cx| {
                    println!(
                        "system: release let go {gone} windows {} view alive {:?}",
                        cx.windows().len(),
                        super::release::released_view_alive(cx)
                    );
                    println!("system: release held view {}", super::release::held_view(cx).unwrap_or_default());
                });
                let trimmed = wait_until(cx, 60_000, |_| super::release::trims() > trims).await;
                println!("system: release trimmed {trimmed} {}", super::release::trims() - trims);
                // The Dock icon clicked (application.on_reopen).
                cx.update(super::show_main);
                let back = rebuilt(cx, 1).await;
                if !back || !ready_for_shot(cx, 1500).await {
                    println!("system: release dock did not settle");
                    cx.update(|cx| cx.quit());
                    return;
                }
                cx.update(|cx| {
                    let after = window_shot(cx, "dock");
                    let changed = match (&before, &after) {
                        (Some(a), Some(b)) => differs(a, b).map_or("other size".into(), |p| format!("{p:.2}%")),
                        _ => "no shot".into(),
                    };
                    println!("system: release back by dock {back} shown {} {}", shown(cx), describe(cx));
                    println!("system: release frame after {}", frame(cx));
                    println!("system: release dock differs {changed}");
                });
                // 打开 Waft in the menu bar item's menu (轻量模式 for this run, not saved).
                cx.update(|cx| {
                    let mut settings = super::settings(cx);
                    settings.menu_bar_mode = true;
                    settings.close_to_tray = true;
                    if let Some(system) = super::system_mut(cx) {
                        system.settings = settings.clone();
                    }
                    super::shell::apply(cx, &settings);
                });
                wait(cx, 1000).await;
                let gone = let_go(cx).await;
                cx.update(|cx| println!("system: release menu bar let go {gone} chose open {}", super::shell::choose_in_item_menu(cx, "open")));
                let back = back_again(cx, 2).await;
                cx.update(|cx| println!("system: release back by menu bar {back} shown {} {}", shown(cx), describe(cx)));
                // A click on a new-mail notification: that conversation, in the window built again.
                let gone = let_go(cx).await;
                let _ = log_reset(&log);
                cx.update(|cx| {
                    if let Some(system) = super::system_mut(cx) {
                        system.front = Some(false);
                    }
                });
                send(SystemEvent::NewMail(waftmail_core::NewMail { count: 2, text: "你有新邮件。".into(), ..Default::default() }));
                let read = log.clone();
                let notified = move || read.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
                let seen = notified.clone();
                wait_until(cx, 10_000, move |_| !seen().trim().is_empty()).await;
                let thread = notified()
                    .lines()
                    .last()
                    .and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                    .and_then(|l| l["thread"].as_str().map(str::to_owned));
                cx.update(|cx| {
                    if let Some(system) = super::system_mut(cx) {
                        system.front = None;
                    }
                });
                send(SystemEvent::OpenConversation(thread.clone()));
                let back = back_again(cx, 3).await;
                let wanted = thread.clone();
                wait_until(cx, 10_000, move |cx| on_main(cx, |app, _, _| app.selected_conversation()).flatten() == wanted).await;
                cx.update(|cx| {
                    let selected = on_main(cx, |app, _, _| app.selected_conversation()).flatten();
                    println!("system: release back by notification {gone} {back} wanted {thread:?} selected {selected:?} shown {}", shown(cx));
                });
                // Held while a dialog is open; let go once it is closed.
                cx.update(|cx| on_main(cx, |app, window, cx| app.open_general_settings(window, cx)));
                wait(cx, 800).await;
                hide(cx);
                wait_until(cx, 15_000, |cx| !super::release::last_holds(cx).is_empty()).await;
                wait(cx, 2500).await;
                cx.update(|cx| {
                    println!("system: release held by {:?} window there {}", super::release::last_holds(cx), super::main_window(cx).is_some());
                });
                cx.update(|cx| on_main(cx, |app, window, cx| app.close_settings(window, cx)));
                let gone = wait_until(cx, 15_000, |cx| super::main_window(cx).is_none()).await;
                println!("system: release after the dialog let go {gone}");
                // 写新邮件 in the menu bar item's menu: built out of sight, the compose window open.
                cx.update(|cx| println!("system: release chose compose {}", super::shell::choose_in_item_menu(cx, "compose")));
                let composing = wait_until(cx, 15_000, |cx| !crate::compose::open_windows(cx).is_empty()).await;
                let built = super::release::counts().1;
                cx.update(|cx| println!("system: release compose {composing} built {built} main shown {}", shown(cx)));
                // Held while it is open (wait a few turns).
                wait(cx, 3500).await;
                cx.update(|cx| println!("system: release with compose window there {} holds {:?}", super::main_window(cx).is_some(), super::release::last_holds(cx)));
                let closing = cx.update(crate::compose::close_all_windows);
                let _ = closing.await;
                let gone = wait_until(cx, 15_000, |cx| super::main_window(cx).is_none()).await;
                println!("system: release after compose let go {gone}");
                // Shown again in time: kept.
                cx.update(super::show_main);
                back_again(cx, built + 1).await;
                let released = super::release::counts().0;
                hide(cx);
                wait(cx, 300).await;
                cx.update(super::show_main);
                wait(cx, 3500).await;
                cx.update(|cx| println!("system: release shown in time let go {} shown {}", super::release::counts().0 - released, shown(cx)));
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        // A message sent with 撤销发送's delay, the window let go before it went out: the send
        // goes out on time and its result shows once, in the window built again.
        name if name.starts_with("system-release-send:") => {
            let ports: Vec<u16> = name.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
            cx.spawn(async move |cx| {
                let Some(core) = cx.update(|cx| cx.try_global::<super::System>().and_then(|s| s.core.clone())) else {
                    println!("system: send failed: no data directory");
                    return cx.update(|cx| cx.quit());
                };
                if ports.len() != 2 || !core.mail_started() {
                    println!("system: send failed: needs a new --data-dir and <imap>:<smtp>");
                    return cx.update(|cx| cx.quit());
                }
                if let Err(e) = add_loopback_account(&core, &ports).await {
                    println!("system: send failed: {e}");
                    return cx.update(|cx| cx.quit());
                }
                let inbox = waftmail_core::ThreadQuery::role("inbox");
                let listed = core.clone();
                wait_until(cx, 30_000, move |_| listed.list_threads(&inbox).is_ok_and(|t| !t.is_empty())).await;
                // Someone past the first run: the window built again reads that, as a reloaded
                // page does, and does not start the welcome over.
                let seen = core.clone();
                let _ = cx
                    .background_executor()
                    .spawn(async move { ["firstRun.intro", "firstRun.tour"].iter().try_for_each(|key| seen.set_ui_value(key, "1")) })
                    .await;
                // The empty directory asked for an account (app/mail.rs); it was added, and the
                // dialog closed, as after adding one there.
                cx.update(|cx| on_main(cx, |app, window, cx| app.close_add_account(window, cx)));
                let _ = core.update_settings(|s| s.send_delay_seconds = 5);
                send(SystemEvent::Compose);
                wait_until(cx, 10_000, |cx| !crate::compose::open_windows(cx).is_empty()).await;
                wait(cx, 800).await;
                cx.update(|cx| {
                    if let Some(compose) = crate::compose::open_windows(cx).first().copied() {
                        let _ = compose.update(cx, |view, window, cx| {
                            view.type_message(&["friend@example.test"], "Sent while away", "<p>Out while the window was away.</p>", window, cx);
                            view.press_send(window, cx);
                        });
                    }
                });
                let sent = wait_until(cx, 10_000, |cx| crate::compose::open_windows(cx).is_empty()).await;
                let counting = wait_until(cx, 5_000, |cx| on_main(cx, |app, _, _| app.shown_toasts().len()).unwrap_or(0) > 0).await;
                println!("system: send queued {sent} countdown {counting}");
                let gone = let_go(cx).await;
                let kept = wait_until(cx, 30_000, |cx| super::release::kept_send_results(cx) > 0).await;
                cx.update(|cx| println!("system: send let go {gone} result kept {kept} {}", super::release::kept_send_results(cx)));
                cx.update(super::show_main);
                back_again(cx, 1).await;
                wait(cx, 1500).await;
                cx.update(|cx| {
                    let toasts = on_main(cx, |app, _, _| app.shown_toasts()).unwrap_or_default();
                    println!("system: send back kept {} toasts {toasts:?}", super::release::kept_send_results(cx));
                });
                // The result is heard once: not again after another release.
                let gone = let_go(cx).await;
                cx.update(super::show_main);
                back_again(cx, 2).await;
                wait(cx, 1500).await;
                cx.update(|cx| {
                    let toasts = on_main(cx, |app, _, _| app.shown_toasts()).unwrap_or_default();
                    println!("system: send again {gone} toasts {toasts:?}");
                    cx.quit();
                });
            })
            .detach();
        }
        "system-release-probe" => {
            let pause = std::env::var("WAFT_PROBE_PAUSE").ok().and_then(|v| v.parse().ok()).unwrap_or(6000);
            let open = std::env::var("WAFT_PROBE_OPEN").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            cx.spawn(async move |cx| {
                wait(cx, 2500).await;
                let ids = cx.update(|cx| {
                    super::main_window(cx).and_then(|m| m.handle.read_with(cx, |app, _| app.listed_conversations(open)).ok()).unwrap_or_default()
                });
                for id in ids {
                    cx.update(|cx| {
                        if let Some(main) = super::main_window(cx) {
                            let _ = main.handle.update(cx, |app, window, cx| app.show_conversation(&id, window, cx));
                        }
                    });
                    wait(cx, 700).await;
                }
                wait(cx, 1500).await;
                println!("system: probe shown");
                wait(cx, pause).await;
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        window::hide(&main, cx);
                    }
                });
                wait(cx, 3000).await;
                println!("system: probe hidden");
                wait(cx, pause).await;
                // Let go as after the wait (release.rs), at once.
                let released = cx.update(super::release::release_now);
                wait(cx, 3000).await;
                println!("system: probe released {released} windows {}", cx.update(|cx| cx.windows().len()));
                wait(cx, pause).await;
                // Built again by the Dock, as it was.
                cx.update(super::show_main);
                let built = back_again(cx, 1).await;
                println!("system: probe rebuilt {built}");
                wait(cx, pause).await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        // 通用 with NotificationPermissionRow in a given state (`notDetermined`, `denied`, …).
        name if name.starts_with("system-settings-notify-") => {
            // `badgeOff`: notifications allowed, 标记应用程序图标 off.
            use super::notify::{BadgeState, Permission};
            let named = &name["system-settings-notify-".len()..];
            let badge_off = named == "badgeOff";
            let Some(state) = (if badge_off { Some(Permission::Allowed) } else { Permission::parse(named) }) else { return false };
            if let Some(system) = super::system_mut(cx) {
                system.permission = Some(state);
                system.badge_state = Some(match state {
                    Permission::NotDetermined => BadgeState::NotAsked,
                    Permission::Allowed if !badge_off => BadgeState::Shown,
                    _ => BadgeState::Off,
                });
                system.permission_pinned = true;
            }
            cx.spawn(async |cx| {
                wait(cx, 300).await;
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |app, w, cx| app.open_general_settings(w, cx));
                    }
                });
            })
            .detach();
        }
        name if name.starts_with("system-background:") => {
            let ports: Vec<u16> = name.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
            cx.spawn(async move |cx| {
                let Some(core) = cx.update(|cx| cx.try_global::<super::System>().and_then(|s| s.core.clone())) else {
                    println!("system: background failed: no data directory");
                    return cx.update(|cx| cx.quit());
                };
                if ports.len() != 2 || !core.mail_started() {
                    println!("system: background failed: needs a new --data-dir and <imap>:<smtp>");
                    return cx.update(|cx| cx.quit());
                }
                if let Err(e) = add_loopback_account(&core, &ports).await {
                    println!("system: background failed: {e}");
                    return cx.update(|cx| cx.quit());
                }
                // The Inbox synced once, with the window in front.
                let started = Instant::now();
                let inbox = waftmail_core::ThreadQuery::role("inbox");
                while core.list_threads(&inbox).map(|t| t.is_empty()).unwrap_or(true) && started.elapsed() < Duration::from_secs(30) {
                    wait(cx, 200).await;
                }
                println!("system: background synced {}", core.list_threads(&inbox).map(|t| t.len()).unwrap_or(0));
                // Closed to the background; the test watches the process from here. On Linux
                // 关闭时最小化到托盘 is off by default (models.rs `default_close_to_tray`): turned on
                // for this run, as a reader who wants mail in the background does; it needs the
                // tray icon to come back by, as on the desktop.
                let stays = cx.update(|cx| {
                    let mut settings = super::settings(cx);
                    settings.close_to_tray = true;
                    if let Some(system) = super::system_mut(cx) {
                        system.settings = settings.clone();
                    }
                    window::keeps_running(&settings, super::shell::tray_ready(cx))
                });
                if !stays {
                    println!("system: background failed: no tray icon to come back by, so closing quits (as on the desktop)");
                    return cx.update(|cx| cx.quit());
                }
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |_, w, cx| window::should_close_main(w, cx));
                    }
                });
                wait(cx, 300).await;
                let shown = cx.update(|cx| super::main_window(cx).is_some_and(|m| window::on_screen(&m)));
                println!("system: background hidden {}", !shown);
                // Whether the system still reports the hidden window as active, and whether a
                // Waft window counts as in front (notify::waft_in_front), for the test's report.
                let (active, front) = cx.update(|cx| (cx.active_window().is_some(), super::notify::waft_in_front(cx)));
                println!("system: background active {active} in front {front}");
                #[cfg(target_os = "macos")]
                watch_notch(core, cx).await;
            })
            .detach();
        }
        _ => return false,
    }
    true
}

/// Runs `f` with the main window's view, if there is a main window.
fn on_main<R>(cx: &mut App, f: impl FnOnce(&mut crate::app::WaftApp, &mut gpui::Window, &mut gpui::Context<crate::app::WaftApp>) -> R) -> Option<R> {
    let main = super::main_window(cx)?;
    main.handle.update(cx, f).ok()
}

/// Waits until `done` (checked every 100 ms, up to `limit_ms`); whether it came.
async fn wait_until(cx: &mut AsyncApp, limit_ms: u64, done: impl Fn(&mut App) -> bool) -> bool {
    let started = Instant::now();
    loop {
        if cx.update(|cx| done(cx)) {
            return true;
        }
        if started.elapsed() > Duration::from_millis(limit_ms) {
            return false;
        }
        wait(cx, 100).await;
    }
}

fn hide(cx: &mut AsyncApp) {
    cx.update(|cx| {
        if let Some(main) = super::main_window(cx) {
            window::hide(&main, cx);
        }
    });
}

/// Hides the main window and waits for it to be let go.
async fn let_go(cx: &mut AsyncApp) -> bool {
    let before = super::release::counts().0;
    hide(cx);
    wait_until(cx, 20_000, move |cx| super::release::counts().0 > before && super::main_window(cx).is_none()).await
}

async fn rebuilt(cx: &mut AsyncApp, n: u64) -> bool {
    wait_until(cx, 20_000, move |cx| super::release::counts().1 >= n && super::main_window(cx).is_some()).await
}

/// Waits for the window to have been built `n` times, and its letter laid out.
async fn back_again(cx: &mut AsyncApp, n: u64) -> bool {
    let built = rebuilt(cx, n).await;
    wait_until(cx, 15_000, |cx| on_main(cx, |app, _, _| app.first_body_painted()).unwrap_or(false)).await;
    // The list and the letter put back where they were (each within a few frames).
    wait(cx, 1500).await;
    built
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn shown(cx: &App) -> bool {
    super::main_window(cx).is_some_and(|m| window::on_screen(&m))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn describe(cx: &mut App) -> String {
    on_main(cx, |app, _, _| app.capture_view().describe()).unwrap_or_else(|| "no window".into())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn frame(cx: &mut App) -> String {
    on_main(cx, |_, w, cx| window::current_frame(w, cx).map(|f| f.place())).flatten().unwrap_or_default()
}

/// `system-background`'s notch watch: nothing until the idle measurement is over (the first
/// announcement, a look at the log every 2 s), then the panel looked at every 100 ms. After
/// it first folds, 刘海验证码 is turned off as Settings saves it; once the next code was announced
/// instead, it is turned on again and 复制 is clicked in the panel that opens.
#[cfg(target_os = "macos")]
async fn watch_notch(core: waftmail_core::Core, cx: &mut AsyncApp) {
    let Some(log) = std::env::var_os("WAFT_NOTIFY_LOG").map(std::path::PathBuf::from) else { return };
    while !log.exists() {
        cx.background_executor().timer(Duration::from_secs(2)).await;
    }
    let save_switch = |on: bool, cx: &mut AsyncApp| {
        let core = core.clone();
        cx.background_executor().spawn(async move {
            let mut settings = core.settings()?;
            settings.sign_in_notch = on;
            core.save_settings(&settings)
        })
    };
    let announced = || std::fs::read_to_string(&log).unwrap_or_default().lines().count();
    let (mut was, mut switched, mut copying) = (false, false, false);
    loop {
        cx.background_executor().timer(Duration::from_millis(100)).await;
        if switched && !copying && announced() >= 2 {
            copying = true;
            // The panel must stay shut for the code just announced (the test listens 2 s).
            cx.background_executor().timer(Duration::from_secs(4)).await;
            println!("system: background notch switch on {}", save_switch(true, cx).await.is_ok());
        }
        let now = super::macos::notch_showing();
        // This case measures the 15-second unattended notification. A real pointer
        // resting over the panel pauses its timer indefinitely. Send a local exit
        // only on actual hover: every exit gives the panel another kAfterLeave.
        #[cfg(feature = "e2e-drivers")]
        if now && super::macos::notch_hovered() {
            super::macos::notch_hover(false);
            println!("system: background notch pointer exited");
        }
        if now == was {
            continue;
        }
        was = now;
        println!("system: background notch shown {now}");
        if now && copying {
            // The count with this letter, then 复制 as a click presses it (the clipboard kept).
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let before = super::macos::dock_badge_label();
            super::macos::clipboard_save();
            let clicked = super::macos::notch_click();
            super::macos::clipboard_restore();
            wait_until(cx, 10_000, |_| super::macos::dock_badge_label() != before).await;
            println!("system: background notch copied {clicked}, unread {before} then {}", super::macos::dock_badge_label());
        }
        if !now && !switched {
            switched = true;
            println!("system: background notch switch off {}", save_switch(false, cx).await.is_ok());
        }
    }
}

/// An account on the loopback servers (`system-background`, `system-release-send`).
async fn add_loopback_account(core: &waftmail_core::Core, ports: &[u16]) -> Result<(), String> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: "idle@example.test".into(),
        display_name: Some("idle".into()),
        password: "loopback-app-password".into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: ports[0],
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: ports[1],
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
    })
    .await
    .map(|_| ())
    .map_err(|e| e.message().to_owned())
}

/// Starts the notification log afresh (after the in-front check, whatever it found).
fn log_reset(path: &Option<std::path::PathBuf>) -> std::io::Result<()> {
    match path {
        Some(path) if path.exists() => std::fs::remove_file(path),
        _ => Ok(()),
    }
}

/// A sign-in letter as the notch shows it, in `language`.
/// A left click at `at` in the main window, as the system delivers one: the pointer moves
/// there, the button goes down and comes up.
fn click(cx: &mut App, at: gpui::Point<gpui::Pixels>) {
    use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let Some(main) = super::main_window(cx) else { return };
    let modifiers = Modifiers::default();
    // Through the untyped handle: the typed one would hold WaftApp for the whole dispatch,
    // and the button's listener updates it.
    let window: gpui::AnyWindowHandle = main.handle.into();
    let _ = window.update(cx, |_, window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }),
            cx,
        );
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }), cx);
    });
}

pub fn sample_notch(link: bool, language: &str) -> waftmail_core::system::SignInNotch {
    let (code, url) = if link { (None, Some("https://github.com/login/device/confirm")) } else { (Some("482915"), None) };
    waftmail_core::system::SignInNotch::for_letter("GitHub", code, url, language).expect("a notch for a code or a link")
}

/// The notch measured for a 14" MacBook Pro's screen (1512 x 982 points, a 185 x 32 point
/// housing, a 37 point menu bar) and for this Mac's kind (no housing, a 24 point menu bar).
#[cfg(target_os = "macos")]
fn notch_measures() {
    let layouts = [("notch", (1512., 982.), (185., 32.), 37.), ("no-notch", (1920., 1080.), (0., 0.), 24.)];
    for (layout, screen, notch, menu_bar) in layouts {
        for (kind, link) in [("code", false), ("link", true)] {
            for language in ["zh-CN", "zh-Hant", "en", "ja", "fr", "es"] {
                let n = sample_notch(link, language);
                let g = super::macos::notch_measure(screen, notch, menu_bar, &n);
                println!(
                    "system: notch {layout} {kind} {language} panel {:?} button {:?} shape {:?} words {:?}",
                    g.panel,
                    g.button,
                    g.shape,
                    [&n.caption, &n.action, &n.done]
                );
            }
        }
    }
}

/// Each layout on this screen in turn, for `screencapture -l` (the test script captures the
/// window numbers printed): `system: notch pinned <layout> <kind> <language> <window>`, then
/// waits for `$WAFT_DEMO_STEP` seconds (default 2).
#[cfg(target_os = "macos")]
async fn notch_pins(cx: &mut AsyncApp) {
    let step = std::env::var("WAFT_DEMO_STEP").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(2);
    for (layout, notch) in [("notch", (185., 32.)), ("no-notch", (0., 0.))] {
        for (kind, link) in [("code", false), ("link", true)] {
            for language in ["zh-CN", "en"] {
                let n = sample_notch(link, language);
                let window = cx.update(|_| super::macos::notch_pin(notch, &n));
                println!("system: notch pinned {layout} {kind} {language} {window}");
                wait(cx, step * 1000).await;
            }
        }
    }
    cx.update(|_| super::macos::notch_unpin());
}

/// A body records its first paint while building the scene. GPUI calls next-frame
/// handlers *before* it draws and submits the frame. Cross that boundary before
/// screencapture blocks the UI thread. Each shot stands alone, with no pixel input.
#[cfg(target_os = "macos")]
async fn ready_for_shot(cx: &mut AsyncApp, settle_ms: u64) -> bool {
    use std::cell::Cell;
    use std::rc::Rc;

    let deadline = Instant::now() + Duration::from_millis(15_000 + settle_ms);
    if !wait_until(cx, 15_000, |cx| on_main(cx, |app, _, _| app.first_body_painted()).unwrap_or(false)).await {
        return false;
    }
    let earliest = Instant::now() + Duration::from_millis(settle_ms);
    let mut watched = None;
    let mut crossed_frame = Rc::new(Cell::new(false));
    while Instant::now() < deadline {
        let ready = cx.update(|cx| {
            on_main(cx, |app, window, _| {
                if !window.is_visible() || !window.is_window_active() {
                    watched = None;
                    return false;
                }
                let Some(state) = app.release_shot_state() else {
                    watched = None;
                    return false;
                };
                let current = (window.window_handle().window_id(), state);
                if watched.as_ref() == Some(&current) {
                    return crossed_frame.get();
                }
                watched = Some(current);
                crossed_frame = Rc::new(Cell::new(false));
                let done = crossed_frame.clone();
                // Let the product do its own drawing. Forcing a redraw could hide
                // a missed invalidation during restore.
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |_, _| done.set(true));
                });
                false
            }).unwrap_or(false)
        });
        let now = Instant::now();
        if ready && now >= earliest {
            return now <= deadline;
        }
        wait(cx, 100).await;
    }
    false
}

/// The main window as the window server shows it (`screencapture -l`, as
/// scripts/capture-native.sh takes it), into `WAFT_RELEASE_SHOTS`: its pixels, size and samples
/// per pixel.
#[cfg(target_os = "macos")]
fn window_shot(cx: &mut App, name: &str) -> Option<(Vec<u8>, u32, u32, usize)> {
    // Both waits are bounded. Check that the selected body really painted at capture time.
    let (painted, active, geometry) = on_main(cx, |app, window, _| {
        (app.first_body_painted(), window.is_window_active(), app.release_reader_geometry())
    })?;
    if let Some(values) = geometry {
        println!("system: release geometry {name} {values:?}");
    }
    println!("system: release shot {name} painted {painted} active {active}");
    let dir = std::env::var("WAFT_RELEASE_SHOTS").ok()?;
    let main = super::main_window(cx)?;
    let number = super::macos::window_number(main.view as *mut _);
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    let taken = std::process::Command::new("screencapture").args(["-x", "-o", "-l", &number.to_string()]).arg(&path).status();
    if !taken.is_ok_and(|status| status.success()) {
        return None;
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(std::fs::read(&path).ok()?));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    pixels.truncate(frame.buffer_size());
    Some((pixels, frame.width, frame.height, frame.color_type.samples()))
}

/// The share of pixels that changed between two shots of one size, in percent.
#[cfg(target_os = "macos")]
fn differs(a: &(Vec<u8>, u32, u32, usize), b: &(Vec<u8>, u32, u32, usize)) -> Option<f64> {
    if (a.1, a.2, a.3) != (b.1, b.2, b.3) || a.3 == 0 {
        return None;
    }
    // Keep the full-image comparison. A coarse map locates differences without logging pixels.
    let (width, height) = (a.1 as usize, a.2 as usize);
    let mut bins = [[0usize; 4]; 4];
    for (i, (p, q)) in a.0.chunks(a.3).zip(b.0.chunks(b.3)).enumerate() {
        if p.iter().zip(q).any(|(x, y)| x.abs_diff(*y) > 8) {
            bins[(i / width) * 4 / height][(i % width) * 4 / width] += 1;
        }
    }
    println!("system: release dock {width}x{height} changed pixels in 4x4 grid {bins:?}");
    let changed: usize = bins.iter().flatten().sum();
    Some(changed as f64 * 100.0 / (a.1 as f64 * a.2 as f64))
}

type Letter = gpui::WindowHandle<crate::compose::ComposeWindow>;

/// Whether `check` came true within `limit`.
async fn comes_true(cx: &mut AsyncApp, limit: Duration, mut check: impl FnMut(&mut App) -> bool) -> bool {
    let started = Instant::now();
    while !cx.update(&mut check) {
        if started.elapsed() > limit {
            return false;
        }
        wait(cx, 50).await;
    }
    true
}

/// The one letter open once nothing in it is being read any more: its files, and its messages.
async fn letter_read(cx: &mut AsyncApp) -> Result<(Letter, Vec<String>, Vec<String>), String> {
    let look = |cx: &mut App| {
        let letter = *crate::compose::open_windows(cx).first()?;
        letter
            .read_with(cx, |view, _| {
                let files: Vec<String> = view.attachment_list().iter().map(|a| a.filename.clone()).collect();
                let says = view.toast_list();
                (view.files_being_read() == 0 && !(files.is_empty() && says.is_empty())).then_some((letter, files, says))
            })
            .ok()
            .flatten()
    };
    if !comes_true(cx, Duration::from_secs(60), |cx| look(cx).is_some()).await {
        return Err("no letter with files".into());
    }
    cx.update(|cx| look(cx)).ok_or_else(|| "the letter went".into())
}

async fn close_letter(cx: &mut AsyncApp, letter: Letter) -> Result<(), String> {
    let _ = cx.update(|cx| letter.update(cx, |view, window, cx| view.close(window, cx)));
    if comes_true(cx, Duration::from_secs(20), |cx| crate::compose::open_windows(cx).is_empty()).await {
        Ok(())
    } else {
        Err("the letter did not close".into())
    }
}

async fn letters_with_files(cx: &mut AsyncApp, letters: usize, last_locked: bool) -> Result<(), String> {
    use base64::Engine as _;
    if !comes_true(cx, Duration::from_secs(20), |cx| super::main_window(cx).is_some()).await {
        return Err("no main window".into());
    }
    let core = cx.update(|cx| super::system_mut(cx).and_then(|s| s.core.clone())).ok_or("no database")?;
    let out = std::env::var_os("WAFT_SEND_FILES_OUT").map(std::path::PathBuf::from);
    println!("system: ready");
    for n in 1..=letters {
        #[cfg(feature = "e2e-drivers")]
        if last_locked && n == letters {
            cx.update(|cx| crate::app::lock::pretend_locked(true, cx));
            println!("system: locked");
            let waiting = comes_true(cx, Duration::from_secs(20), |cx| super::system_mut(cx).is_some_and(|s| !s.waiting_files.is_empty())).await;
            wait(cx, 700).await;
            println!("system: waits {waiting} letters {}", cx.update(|cx| crate::compose::open_windows(cx).len()));
            cx.update(|cx| crate::app::lock::pretend_locked(false, cx));
        }
        let (letter, files, says) = letter_read(cx).await?;
        println!("system: letter {n} files {files:?} says {says:?}");
        let id = cx.update(|cx| letter.read_with(cx, |view, _| view.draft_id().to_owned())).map_err(|e| e.to_string())?;
        close_letter(cx, letter).await?;
        let stored = core.draft_request(&id).map_err(|e| e.message().to_owned())?;
        let stored = stored.map(|request| request.attachments).unwrap_or_default();
        println!("system: stored {n} {:?}", stored.iter().map(|a| a.filename.as_str()).collect::<Vec<_>>());
        for file in &stored {
            let bytes = match &file.staged_id {
                Some(staged) => std::fs::read(core.data_dir().join("staged-attachments").join(staged)).map_err(|e| e.to_string())?,
                None => base64::engine::general_purpose::STANDARD.decode(&file.data_base64).map_err(|e| e.to_string())?,
            };
            if let Some(out) = &out {
                std::fs::write(out.join(format!("{n}-{}", file.filename)), bytes).map_err(|e| e.to_string())?;
            }
        }
        if !stored.is_empty() {
            cx.update(|cx| {
                let main = super::main_window(cx)?;
                main.handle.update(cx, |app, window, cx| app.edit_stored_draft(&id, window, cx)).ok()
            });
            let (letter, files, _) = letter_read(cx).await?;
            println!("system: again {n} {files:?}");
            close_letter(cx, letter).await?;
        }
        println!("system: done {n}");
    }
    Ok(())
}
