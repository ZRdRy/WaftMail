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
//! - `system-notify`: new mail with the window in front (nothing shown), then hidden (a
//!   notification, through `WAFT_NOTIFY_LOG`), then a click on it.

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
                });
                wait(cx, 2500).await;
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |_, w, cx| window::should_close_main(w, cx));
                    }
                });
                wait(cx, 2500).await;
                cx.update(|cx| println!("system: after close dock hidden {}", super::shell::dock_hidden(cx)));
                send(SystemEvent::Show);
                wait(cx, 800).await;
                cx.update(|cx| {
                    let shown = super::main_window(cx).is_some_and(|m| window::on_screen(&m));
                    println!("system: after show dock hidden {} window shown {shown}", super::shell::dock_hidden(cx));
                    cx.quit();
                });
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
                        if let Some(frame) = window::current_frame(w) {
                            println!("system: frame {}", frame.encode());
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
                let news = || waftmail_core::NewMail { count: 2, text: "你有新邮件。".into() };
                wait(cx, 1000).await;
                // The window is in front: nothing is shown. (macOS may keep another app in
                // front of a program started from a terminal; then this says so.)
                let started = Instant::now();
                cx.update(|cx| {
                    cx.activate(true);
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |_, w, _| w.activate_window());
                    }
                });
                while !cx.update(|cx| cx.active_window().is_some()) && started.elapsed() < Duration::from_secs(5) {
                    wait(cx, 100).await;
                }
                let active = cx.update(|cx| cx.active_window().is_some());
                send(SystemEvent::NewMail(news()));
                wait(cx, 800).await;
                println!("system: notify in front {} active {active}", lines().lines().count());
                let _ = log_reset(&log_path);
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
                send(SystemEvent::OpenConversation(thread));
                wait(cx, 2500).await;
                cx.update(|cx| {
                    let Some(main) = super::main_window(cx) else { return };
                    let selected = main.handle.read_with(cx, |app, _| app.selected_conversation()).ok().flatten();
                    println!("system: notify opened {selected:?} shown {}", window::on_screen(&main));
                    cx.quit();
                });
            })
            .detach();
        }
        // 通用 with NotificationPermissionRow in a given state (`notDetermined`, `denied`, …).
        name if name.starts_with("system-settings-notify-") => {
            let Some(state) = super::notify::Permission::parse(&name["system-settings-notify-".len()..]) else { return false };
            if let Some(system) = super::system_mut(cx) {
                system.permission = Some(state);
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
                use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
                let added = core
                    .add_password_account(AddPasswordAccountRequest {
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
                            smtp_host: "127.0.0.1".into(),
                            smtp_port: ports[1],
                            smtp_tls: "tls".into(),
                            needs_imap_id: false,
                            oauth_client_id: None,
                        },
                    })
                    .await;
                if let Err(e) = added {
                    println!("system: background failed: {}", e.message());
                    return cx.update(|cx| cx.quit());
                }
                // The Inbox synced once, with the window in front.
                let started = Instant::now();
                let inbox = waftmail_core::ThreadQuery::role("inbox");
                while core.list_threads(&inbox).map(|t| t.is_empty()).unwrap_or(true) && started.elapsed() < Duration::from_secs(30) {
                    wait(cx, 200).await;
                }
                println!("system: background synced {}", core.list_threads(&inbox).map(|t| t.len()).unwrap_or(0));
                // Closed to the background; the test watches the process from here.
                cx.update(|cx| {
                    if let Some(main) = super::main_window(cx) {
                        let _ = main.handle.update(cx, |_, w, cx| window::should_close_main(w, cx));
                    }
                });
                wait(cx, 300).await;
                let shown = cx.update(|cx| super::main_window(cx).is_some_and(|m| window::on_screen(&m)));
                println!("system: background hidden {}", !shown);
            })
            .detach();
        }
        _ => return false,
    }
    true
}

/// Starts the notification log afresh (after the in-front check, whatever it found).
fn log_reset(path: &Option<std::path::PathBuf>) -> std::io::Result<()> {
    match path {
        Some(path) if path.exists() => std::fs::remove_file(path),
        _ => Ok(()),
    }
}

/// A sign-in letter as the notch shows it, in `language`.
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
