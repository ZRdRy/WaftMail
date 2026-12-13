//! `--demo system-…`: this module's pieces run in the real app, for tests/system_e2e.rs and
//! for screenshots. Each prints what it saw (`system: …` lines) and quits.
//!
//! - `system-menu`: the main menu as AppKit holds it.
//! - `system-notch-preview`: the sign-in notch drawn for a screen without and with a camera
//!   housing, a code and a link, into `$WAFT_DEMO_OUT`, with the pieces' measurements.
//! - `system-notch`: the real panel on this screen, timed until it folds away.
//! - `system-menu-bar`: 轻量模式 for this run (not saved): the item, its count, the
//!   first-time bubble, the Dock icon leaving when the window is closed and coming back.
//! - `system-close`: the window's close button with 关闭窗口后继续在后台收信, then the window
//!   brought back as the Dock does.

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
                cx.update(|cx| {
                    notch_preview();
                    cx.quit();
                });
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
        _ => return false,
    }
    true
}

/// A sign-in letter as the notch shows it, in `language`.
pub fn sample_notch(link: bool, language: &str) -> waftmail_core::system::SignInNotch {
    let (code, url) = if link { (None, Some("https://github.com/login/device/confirm")) } else { (Some("482915"), None) };
    waftmail_core::system::SignInNotch::for_letter("GitHub", code, url, language).expect("a notch for a code or a link")
}

#[cfg(target_os = "macos")]
fn notch_preview() {
    let out = std::env::var_os("WAFT_DEMO_OUT").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&out);
    // A 14" MacBook Pro's screen (1512 x 982 points, a 185 x 32 point housing, a 37 point menu
    // bar) and this Mac's kind (no housing, a 24 point menu bar).
    let layouts = [("notch", (1512., 982.), (185., 32.), 37.), ("no-notch", (1920., 1080.), (0., 0.), 24.)];
    for (layout, screen, notch, menu_bar) in layouts {
        for (kind, link) in [("code", false), ("link", true)] {
            for language in ["zh-CN", "en"] {
                let n = sample_notch(link, language);
                let path = out.join(format!("notch-{layout}-{kind}-{language}.png"));
                match super::macos::notch_render(&path, screen, notch, menu_bar, 2., &n) {
                    Some(g) => println!(
                        "system: notch {layout} {kind} {language} panel {:?} button {:?} shape {:?} file {}",
                        g.panel,
                        g.button,
                        g.shape,
                        path.display()
                    ),
                    None => println!("system: notch {layout} {kind} {language} failed"),
                }
            }
        }
    }
}
