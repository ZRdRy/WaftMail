//! WaftMail native desktop client (GPUI). No WebView, browser engine or JavaScript runtime.
//!
//! Without `--data-dir` it shows the synthetic sample mailbox (`fixtures/ui/main-window.json`).
//! With `--data-dir DIR` it opens the WaftMail database in DIR through the shared mail core,
//! and `--seed` first fills an empty one with that sample mailbox. It refuses the installed
//! app's own data directory.
//!
//! With a data directory (other than the seeded sample mailbox, whose made-up accounts have
//! no server) the desktop app's mail code runs: background sync, IDLE, sending. Account
//! passwords and sign-in tokens are kept in memory for this run only, or with
//! `--keychain native-dev` in the system keychain under `app.waftmail.native-dev`. The
//! desktop app's own keychain entries (`app.waftmail.desktop`) are never used.
//!
//! Usage: waftmail-native [--lang zh-CN|en|ja|zh-Hant|fr|es] [--theme light|dark|system]
//!                        [--size WxH] [--select THREAD_ID] [--backdrop]
//!                        [--data-dir DIR [--seed | --seed-large N] [--keychain native-dev]]
//!
//! `--seed-large N` fills an empty data directory with the sample mailbox and N more made-up
//! conversations over three mailboxes (`waftmail_core::sample::seed_large_mailbox`), for trying
//! the list on a large mailbox.
//!
//! `waftmail-native --data-dir DIR agent …` is the desktop's `Waft agent …` command line for the
//! client running on DIR (its Agent 访问 page shows the exact command): it asks that window's
//! local socket and exits, without opening a window (waftmail_core::run_agent_cli_if_requested).

mod app;
mod compose;
mod datetime_field;
// The date field's calendar (macOS: AppKit's NSDatePicker, as WebKit shows it).
mod datetime_popover;
// The website icons of mailboxes on their own domain (src/lib/domainIcon.ts).
mod domain_icon;
mod i18n;
#[rustfmt::skip]
mod icons_gen;
mod model;
mod motion;
mod move_targets;
mod scrollbar;
mod snooze;
/// Spelling and substitutions in the text fields, as WebKit does them.
mod spelling;
// The startup card for mail data that can't be opened, and the card for a window that failed
// to draw (src/main.tsx's StartupGate and AppErrorBoundary).
mod startup;
// The menus, notifications, menu bar and tray, closing to the background, one instance per
// data directory, the sign-in notch and launching at login (src/system).
mod system;
/// The menu a secondary click opens on a text field (WebKit's editing menu).
mod text_menu;
mod theme;
// `--snapshot OUT.png --scale S`: the window drawn off screen at any scale (ui_snapshot.rs).
#[cfg(feature = "ui-snapshot")]
mod ui_snapshot;
mod widgets;

use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    point, px, size, App, AppContext, AssetSource, Bounds, KeyBinding, SharedString, Task, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowOptions,
};
use gpui_platform::application;

use app::{Archive, Copy, MoveTo, NextMail, Options, PreviousMail, Quit, Snooze, ThemeChoice, ToggleRead, ToggleSidebar, ToggleStar, Trash, WaftApp};

struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(icons_gen::ICONS.iter().find(|(p, _)| *p == path).map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(icons_gen::ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// Opens the database in `dir` (created if missing), seeding an empty one with the sample
/// mailbox when `seed` is set. The installed app keeps its data in a directory named after its
/// identifier (`app.waftmail.desktop`); any path through such a directory is refused, so a
/// test run can't touch real mail.
fn open_data_dir(dir: &std::path::Path, seed: bool, seed_large: Option<usize>, root: &std::path::Path) -> anyhow::Result<model::Mailbox> {
    let refuse = |dir: &std::path::Path| -> anyhow::Result<()> {
        if dir.components().any(|c| c.as_os_str().to_string_lossy().starts_with("app.waftmail")) {
            anyhow::bail!("{} belongs to the installed WaftMail; use a separate directory", dir.display());
        }
        Ok(())
    };
    // Checked before anything is created there, and again once links are resolved.
    refuse(dir)?;
    // What can't be opened shows on the startup card (startup.rs), with the stage that failed.
    std::fs::create_dir_all(dir).map_err(startup::locate_failure)?;
    let dir = dir.canonicalize().map_err(startup::locate_failure)?;
    refuse(&dir)?;
    let core = waftmail_core::Core::open_at_startup(&dir)?;
    if (seed || seed_large.is_some()) && core.list_accounts().map_err(|e| anyhow::anyhow!(e.message().to_owned()))?.is_empty() {
        let (fixture, mail) = waftmail_core::sample::fixture_paths(root);
        if let Some(count) = seed_large {
            let started = std::time::Instant::now();
            let seeded = waftmail_core::sample::seed_large_mailbox(&core, &fixture, &mail, count)
                .map_err(|e| anyhow::anyhow!(e.message().to_owned()))?;
            eprintln!(
                "seeded {} with the sample mailbox and {} more conversations ({} messages) in {:.1}s",
                dir.display(),
                seeded.conversations,
                seeded.messages,
                started.elapsed().as_secs_f64()
            );
        } else {
            let seeded = waftmail_core::sample::seed_ui_fixture(&core, &fixture, &mail)
                .map_err(|e| anyhow::anyhow!(e.message().to_owned()))?;
            eprintln!("seeded {} with {} sample conversations", dir.display(), seeded.threads.len());
        }
    }
    model::Mailbox::open(core)
}

/// Whether every account in the database is one of the seeded sample mailbox's (`--seed`):
/// made-up addresses whose servers don't exist, so the mail code isn't started for them.
fn sample_accounts_only(mailbox: &model::Mailbox, root: &std::path::Path) -> bool {
    let (fixture, _) = waftmail_core::sample::fixture_paths(root);
    let mut sample: Vec<(String, String)> = std::fs::read_to_string(fixture)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|json| json.get("accounts").and_then(|a| a.as_array()).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|a| Some((a.get("id")?.as_str()?.to_owned(), a.get("email")?.as_str()?.to_owned())))
        .collect();
    // The made-up mailbox `--seed-large` adds.
    let (id, email) = waftmail_core::sample::LARGE_EXTRA_ACCOUNT;
    sample.push((id.to_owned(), email.to_owned()));
    !mailbox.accounts.is_empty()
        && mailbox.accounts.iter().all(|a| sample.iter().any(|(id, email)| *id == a.id && *email == a.email))
}

/// Where single-key shortcuts apply.
// Not while the mail body has the focus: in the app the frame keeps the keys. Nor while the
// 移到文件夹 picker, the ⌘K palette, settings or the 自定义提醒时间 dialog is open: what is
// typed there is a search or a value. Nor in the update's notes (`data-ignore-keyboard`).
const LIST: &str = "MailWindow && !Menu && !Confirm && !MailBody && !MovePicker && !Palette && !Settings && !CustomSnooze && !AddAccount && !PasswordForm && !ComposeInput && !UpdateNotes";

fn main() {
    // `Waft agent …` before anything else starts, as the desktop's `run()` does.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = waftmail_core::run_agent_cli_if_requested(&args) {
        std::process::exit(code);
    }
    app::list_perf_started();
    let mut lang = i18n::Lang::ZhCn;
    let mut theme = ThemeChoice::System;
    let mut window_size = (1280.0f32, 820.0f32);
    let mut select: Option<String> = None;
    // `--backdrop`: an opaque window with its own colour painted behind the translucent sidebar.
    // On Windows and Linux the desktop app's window is always opaque (lib.rs sets
    // `transparent = false` there), so that is how this window is drawn there too.
    let mut backdrop = !cfg!(target_os = "macos");
    let mut demo: Option<String> = None;
    let mut data_dir: Option<PathBuf> = None;
    let mut seed = false;
    let mut seed_large: Option<usize> = None;
    let mut keychain = false;
    // `--minimized` / `--hidden`: start in the background (the desktop's flags).
    let mut minimized = false;
    let mut sized = false;
    #[cfg(feature = "ui-snapshot")]
    let (mut snapshot, mut scale): (Option<PathBuf>, f32) = (None, 1.0);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--lang" => lang = i18n::Lang::parse(&args.next().unwrap_or_default()),
            "--theme" => {
                theme = match args.next().as_deref() {
                    Some("light") => ThemeChoice::Light,
                    Some("dark") => ThemeChoice::Dark,
                    _ => ThemeChoice::System,
                }
            }
            "--minimized" | "--hidden" => minimized = true,
            "--size" => {
                sized = true;
                if let Some((w, h)) = args.next().as_deref().and_then(|s| s.split_once('x')) {
                    window_size = (w.parse().unwrap_or(1280.0), h.parse().unwrap_or(820.0));
                }
            }
            "--select" => select = args.next(),
            "--backdrop" => backdrop = true,
            "--demo" => demo = args.next(),
            "--data-dir" => data_dir = args.next().map(PathBuf::from),
            "--seed" => seed = true,
            "--seed-large" => seed_large = args.next().and_then(|n| n.parse().ok()),
            // Account secrets in the system keychain, apart from the desktop app's entries.
            "--keychain" => match args.next().as_deref() {
                Some("native-dev") => keychain = true,
                other => {
                    eprintln!("--keychain takes native-dev (got {other:?}); the desktop app's keychain entries are never used");
                    std::process::exit(2);
                }
            },
            #[cfg(feature = "ui-snapshot")]
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            #[cfg(feature = "ui-snapshot")]
            "--scale" => scale = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0),
            other => eprintln!("ignoring argument {other}"),
        }
    }
    // One Waft per data directory: a later launch hands over to the first and exits, before
    // it opens the database (src/system/single_instance.rs).
    let instance = match system::single_instance::claim(data_dir.as_deref(), minimized) {
        system::single_instance::Claim::Handed => {
            eprintln!("Waft is already running on this data directory; it was asked to come forward");
            return;
        }
        system::single_instance::Claim::First(instance) => Some(instance),
        system::single_instance::Claim::Alone => None,
    };
    // The sample data lives next to the crate in the source tree.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    // `--demo startup-failure` / `startup-locate`: the startup card with the reference page's
    // failure (native/ui-reference/startup-setup.ts), for screenshots.
    if let Some(issue) = demo.as_deref().and_then(startup::demo_issue) {
        startup::run_failure(issue, lang, theme, window_size, false);
        return;
    }
    let loaded = match &data_dir {
        None => model::Mailbox::sample(&root),
        Some(dir) => open_data_dir(dir, seed, seed_large, &root),
    };
    let mailbox = match loaded {
        Ok(m) => m,
        Err(e) => {
            // The mail data could not be opened: the startup card says why, as the app does.
            // (`--demo startup-check`: print the card once drawn and quit, for tests/startup_e2e.rs.)
            if let Some(issue) = e.downcast_ref::<waftmail_core::StartupIssue>() {
                startup::run_failure(issue.clone(), lang, theme, window_size, demo.as_deref() == Some("startup-check"));
                return;
            }
            eprintln!("could not load the mailbox: {e:#}");
            std::process::exit(1);
        }
    };
    // The mail code runs for a real data directory, not for the seeded sample mailbox.
    let mail = match &mailbox.core {
        None => None,
        Some(_) if sample_accounts_only(&mailbox, &root) => {
            eprintln!("sample mailbox: mail sync and sending are off");
            None
        }
        Some(_) if keychain => {
            eprintln!("account secrets: system keychain, service {}", waftmail_core::NATIVE_DEV_SERVICE);
            Some(waftmail_core::CredentialStore::native_dev_keychain())
        }
        Some(_) => {
            eprintln!("account secrets: kept in memory for this run (--keychain native-dev keeps them)");
            Some(waftmail_core::CredentialStore::Memory)
        }
    };

    // The interface stylesheet sets `text-autospace: normal` (index.css L146-162).
    gpui::set_text_autospace(true);
    // Text boxes as WebKit lays them out: exact line heights and baselines.
    gpui::set_css_text_boxes(true);
    // `-webkit-font-smoothing: antialiased` on the interface (index.css): no stroke thickening,
    // which shows most on light text in dark mode. Mail bodies are drawn with smoothing, as the
    // reader's frame sets `auto` (see widgets::Smoothed).
    gpui::set_font_smoothing(false);
    // `font-feature-settings: "cv02", "cv03", "cv04", "cv11"` on the interface (index.css);
    // mail is drawn without them (widgets::Smoothed).
    gpui::set_default_font_features(widgets::interface_font_features());
    #[cfg(feature = "ui-snapshot")]
    if let Some(out) = snapshot {
        let (lang, theme) = app::settings::startup_look(mailbox.core.as_ref(), lang, theme);
        let opts = Options { lang, theme, backdrop, select, demo, mail };
        if let Err(e) = ui_snapshot::run(&out, scale, window_size, mailbox, opts) {
            // scripts/ci/check-release-binary.sh recognizes this feature by this message.
            eprintln!("could not draw the window: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    let application = application().with_assets(Assets);
    // The Dock icon clicked with no window on screen brings the main window back.
    application.on_reopen(system::show_main);
    application.run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("ctrl-c", Copy, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-\\", ToggleSidebar, None),
            // ⌘K opens the command palette and closes it again (useHotkeys.ts).
            KeyBinding::new("cmd-k", app::TogglePalette, Some("MailWindow && !Confirm")),
            KeyBinding::new("ctrl-k", app::TogglePalette, Some("MailWindow && !Confirm")),
            // Single-key mail shortcuts (useHotkeys.ts), not while a menu or dialog is open.
            KeyBinding::new("j", NextMail, Some(LIST)),
            KeyBinding::new("down", NextMail, Some(LIST)),
            KeyBinding::new("k", PreviousMail, Some(LIST)),
            KeyBinding::new("up", PreviousMail, Some(LIST)),
            KeyBinding::new("e", Archive, Some(LIST)),
            KeyBinding::new("u", ToggleRead, Some(LIST)),
            KeyBinding::new("s", ToggleStar, Some(LIST)),
            KeyBinding::new("backspace", Trash, Some(LIST)),
            KeyBinding::new("delete", Trash, Some(LIST)),
            KeyBinding::new("l", Snooze, Some(LIST)),
            KeyBinding::new("b", Snooze, Some(LIST)),
            KeyBinding::new("v", MoveTo, Some(LIST)),
            // The compose window (useHotkeys.ts): ⌘N and C write, R / ⇧R / F answer the open mail.
            KeyBinding::new("cmd-n", compose::NewMail, Some("MailWindow && !Confirm")),
            KeyBinding::new("ctrl-n", compose::NewMail, Some("MailWindow && !Confirm")),
            KeyBinding::new("c", compose::NewMail, Some(LIST)),
            KeyBinding::new("shift-c", compose::NewMail, Some(LIST)),
            KeyBinding::new("r", compose::ReplyMail, Some(LIST)),
            KeyBinding::new("shift-r", compose::ReplyAllMail, Some(LIST)),
            KeyBinding::new("f", compose::ForwardMail, Some(LIST)),
            KeyBinding::new("shift-f", compose::ForwardMail, Some(LIST)),
        ]);
        app::reader::bind_keys(cx, LIST);
        // Escape, ⌘A, Shift+↑/↓, X, and Tab / Enter / Space among the rows (app/multiselect.rs).
        app::multiselect_keys(cx, LIST);
        // 逐封处理's own key (I, its AI reply), app/flow.rs.
        app::flow::bind_keys(cx, LIST);
        // ⌘, (Waft 设置) and ⌘+ ⌘- ⌘0 (text size), app/settings.
        app::settings::bind_keys(cx);
        // Quitting saves the open compose windows' drafts first (src/system/mod.rs).
        cx.on_action(|_: &Quit, cx| system::quit(cx));
        let core = mailbox.core.clone();
        system::start(cx, core.clone());
        if let Some(instance) = instance {
            instance.listen();
        }
        // In the background from the start, as asked on the command line or in Settings (a
        // demo run only follows the command line).
        let hidden = if demo.is_some() { minimized } else { system::starts_hidden(minimized, core.as_ref()) };
        // How the main window is built: now, and again when it was let go in the background
        // and is asked for (src/system/release.rs). Out of sight unless `show`; at `at`, or
        // where it was last time unless --size asks for a size.
        let open_main: Rc<dyn Fn(model::Mailbox, Options, Option<WindowBounds>, bool, &mut App) -> Task<anyhow::Result<WindowHandle<WaftApp>>>> =
            Rc::new(move |mailbox: model::Mailbox, opts: Options, at: Option<WindowBounds>, show: bool, cx: &mut App| {
                let mut bounds = Bounds::centered(None, size(px(window_size.0), px(window_size.1)), cx);
                // At a whole point, as tao centres the desktop window: from a half point AppKit
                // widens the window by a pixel on a 1x screen (--size 963x820 came out 964 wide,
                // past the one-column breakpoint).
                bounds.origin = point(bounds.origin.x.round(), bounds.origin.y.round());
                let restored = at.or_else(|| if sized { None } else { system::window::restored_bounds(mailbox.core.as_ref(), cx) });
                let asked = restored.unwrap_or(WindowBounds::Windowed(bounds));
                let options = WindowOptions {
                    window_bounds: Some(asked),
                    show,
                    focus: show,
                    // On macOS the content runs under a transparent title bar, the window buttons over
                    // the sidebar. Windows and Linux keep the system's own title bar above it, as the
                    // desktop app does there ("The other desktops have a separate title bar", index.css).
                    titlebar: Some(TitlebarOptions {
                        title: Some("Waft".into()),
                        appears_transparent: cfg!(target_os = "macos"),
                        traffic_light_position: Some(point(px(16.), px(19.))),
                    }),
                    window_background: if backdrop { WindowBackgroundAppearance::Opaque } else { WindowBackgroundAppearance::Blurred },
                    window_min_size: Some(size(px(740.), px(560.))),
                    app_id: Some("app.waft.native".into()),
                    ..Default::default()
                };
                cx.open_window(options, move |window, cx| {
                    let view = cx.new(|cx| WaftApp::new(mailbox, opts, window, cx));
                    window.focus(&view.read(cx).focus.clone(), cx);
                    system::attach_main_window(window, &view, cx);
                    system::window::keep_asked_size(window, &asked);
                    view
                })
            });
        // The language and theme saved in Settings, unless --lang / --theme say otherwise.
        let (cli_lang, cli_theme) = (lang, theme);
        let (lang, theme) = app::settings::startup_look(mailbox.core.as_ref(), lang, theme);
        let opts = Options { lang, theme, backdrop, select: select.clone(), demo: demo.clone(), mail: mail.clone() };
        open_main(mailbox, opts, None, !hidden, cx).detach();
        system::release::set_builder(
            system::release::Builder { open: open_main, lang: cli_lang, theme: cli_theme, backdrop, mail: mail.clone() },
            cx,
        );
        if hidden {
            system::shell::window_hidden(cx);
            // Let go after the wait, as a window hidden later is (src/system/release.rs).
            system::release::hidden(cx);
        } else {
            cx.activate(true);
        }
        if let Some(demo) = demo.as_deref() {
            system::demo::run(demo, cx);
        }
    });
}
