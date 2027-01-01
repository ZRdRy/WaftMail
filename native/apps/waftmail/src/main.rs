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
//!                        [--data-dir DIR [--seed | --seed-large N] [--keychain native-dev]
//!                         [--web-storage DIR]]
//!
//! `--web-storage DIR` brings the desktop app's WebView localStorage in DIR into the data
//! directory, once (src/web_storage.rs).
//!
//! `--seed-large N` fills an empty data directory with the sample mailbox and N more made-up
//! conversations over three mailboxes (`waftmail_core::sample::seed_large_mailbox`), for trying
//! the list on a large mailbox.
//!
//! `waftmail-native --data-dir DIR agent …` is the desktop's `Waft agent …` command line for the
//! client running on DIR (its Agent 访问 page shows the exact command): it asks that window's
//! local socket and exits, without opening a window (waftmail_core::run_agent_cli_if_requested).
//!
//! The end-to-end, screenshot and benchmark drivers (`--demo …`, the `*_e2e` and `demo`
//! modules, `WAFT_E2E_ACK_DIR`, `WAFT_WEBDAV_E2E_*`, `WAFT_UPDATE_E2E_DAV_*`, `WAFT_PROBE_*`)
//! are the default feature `e2e-drivers`, and so is everything that reads the source tree's
//! fixtures: `--seed`, `--seed-large` and the sample mailbox of a run with no data directory.
//! Packaged builds leave it off (`--no-default-features`, scripts/package/package.sh), so they
//! never read the build machine's files; the code only those drivers reach is then dead, never
//! linked, and allowed as such here.
#![cfg_attr(not(feature = "e2e-drivers"), allow(dead_code, unused_imports, unused_variables))]
// A Windows GUI app, as the desktop's src-tauri/src/main.rs is: without this, Windows gives each
// launch a console window that ends the app when closed (issue #110). Output a test or script
// redirects still arrives; scripts/ci/check-release-binary.sh checks the subsystem.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod body_cache;
mod compose;
mod datetime_field;
// The date field's calendar (macOS: AppKit's NSDatePicker, as WebKit shows it).
mod datetime_popover;
// The desktop app's WebView localStorage, brought into the database once.
mod web_storage;
// Waiting until a deadline has really passed (timers can go off early on Windows).
mod deadline;
// WAFT_PERF_TRACE: the timing spans written out (off unless set).
mod perf_trace;
// The website icons of mailboxes on their own domain (src/lib/domainIcon.ts).
mod domain_icon;
mod file_icon;
mod i18n;
// Which Waft this build is, and where it keeps its mail with no `--data-dir` (production identity).
mod identity;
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
mod text_history;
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
use system::send_files::SendFiles;
use system::single_instance::{self, Claim, Instance, Wish};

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

struct OpenedMailbox {
    mailbox: model::Mailbox,
    // Only the in-memory sample has no lock. The main thread owns it even when
    // the optional listener cannot be published or its worker cannot start.
    lock: Option<std::fs::File>,
    instance: Option<Instance>,
}

/// Opens the database in `dir` (created if missing), seeding an empty one with the sample
/// mailbox when `seed` is set. The installed app keeps its data in a directory named after its
/// identifier (`app.waftmail.desktop`); any path through such a directory is refused, so a
/// test run can't touch real mail.
fn open_data_dir(
    dir: &std::path::Path,
    seed: bool,
    seed_large: Option<usize>,
    web_storage: Option<&std::path::Path>,
    own: bool,
    wish: &Wish,
) -> anyhow::Result<Option<OpenedMailbox>> {
    // `own`: this build's own location with no `--data-dir` (identity.rs), which for the
    // production identity is the desktop's data directory on purpose.
    let refuse = |dir: &std::path::Path| -> anyhow::Result<()> {
        if !own && dir.components().any(|c| c.as_os_str().to_string_lossy().starts_with("app.waftmail")) {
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
    // The core recovers the outbox on open. A second process must not recover
    // deliveries that are still in progress in the first process.
    let (lock, instance) = match single_instance::claim(&dir, wish).map_err(startup::locate_failure)? {
        Claim::First { lock, instance } => (lock, instance),
        Claim::Handed => return Ok(None),
        Claim::Busy => anyhow::bail!("another Waft process still owns the data directory and did not acknowledge the launch"),
    };
    app::list_perf_phase("arguments read, single instance claimed");
    let core = waftmail_core::Core::open_at_startup(&dir)?;
    app::list_perf_phase("database open");
    // Seeding reads the source tree's fixtures: only builds with the test drivers can.
    #[cfg(feature = "e2e-drivers")]
    if !own && (seed || seed_large.is_some()) && core.list_accounts().map_err(|e| anyhow::anyhow!(e.message().to_owned()))?.is_empty() {
        let (fixture, mail) = waftmail_core::sample::fixture_paths(&source_root());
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
    // What the desktop app kept in its WebView's localStorage, brought over once before the
    // window reads it (src/web_storage.rs). `--web-storage DIR` names the WebView's directory;
    // the installed app's own (web_storage::default_root) belongs with the installed app's data
    // directory, which is refused above.
    if let Some(web) = web_storage {
        // Never the installed app's WebView data from a development build: a test names its
        // own. The production identity reads the desktop's (identity.rs).
        refuse(web)?;
        let (reader, web) = (core.clone(), web.to_path_buf());
        match std::thread::spawn(move || web_storage::import_once(&reader, &web)).join() {
            Ok(Ok(Some(done))) => eprintln!(
                "[web-storage] found {}, brought over {:?}, kept {:?}",
                done.found, done.written, done.kept
            ),
            Ok(Ok(None)) => {}
            Ok(Err(e)) => eprintln!("[web-storage] not brought over: {e:#}"),
            Err(_) => eprintln!("[web-storage] not brought over: the reader stopped"),
        }
    }
    Ok(Some(OpenedMailbox { mailbox: model::Mailbox::open(core)?, lock: Some(lock), instance }))
}

/// Whether every account in the database is one of the seeded sample mailbox's (`--seed`):
/// made-up addresses whose servers don't exist, so the mail code isn't started for them.
// (The sample accounts are known to the code, not read from the fixture file: a packaged app
// never reads the build machine's source tree.)
fn sample_accounts_only(mailbox: &model::Mailbox) -> bool {
    !mailbox.accounts.is_empty()
        && mailbox.accounts.iter().all(|a| waftmail_core::sample::is_sample_account(&a.id, &a.email))
}

/// The `native/` directory of the source tree this was built from, where the sample mailbox's
/// fixtures are: for `--seed`, `--seed-large` and the sample mailbox of a run with no data
/// directory. Only the builds with the test drivers have it; a packaged build (no
/// `e2e-drivers`) never reads the build machine's files.
#[cfg(feature = "e2e-drivers")]
fn source_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A run with no data directory (and no installed location, identity.rs): the sample mailbox
/// from the source tree's fixtures, in a build with the test drivers. A packaged build has no
/// sample mailbox and needs a data directory.
#[cfg(feature = "e2e-drivers")]
fn sample_mailbox() -> anyhow::Result<model::Mailbox> {
    model::Mailbox::sample(&source_root())
}
#[cfg(not(feature = "e2e-drivers"))]
fn sample_mailbox() -> anyhow::Result<model::Mailbox> {
    anyhow::bail!("no data directory: start the installed app, or pass --data-dir DIR")
}

/// Where single-key shortcuts apply.
// Not while the mail body has the focus: in the app the frame keeps the keys. Nor while the
// 移到文件夹 picker, the ⌘K palette, settings or the 自定义提醒时间 dialog is open: what is
// typed there is a search or a value. Nor in the update's notes (`data-ignore-keyboard`).
const LIST: &str = "MailWindow && !Menu && !Confirm && !MailBody && !MovePicker && !Palette && !Settings && !CustomSnooze && !AddAccount && !PasswordForm && !ComposeInput && !SettingsField && !UpdateNotes";

fn main() {
    identity::keep_mark();
    // `Waft agent …` before anything else starts, as the desktop's `run()` does.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // The reader's AVIF preview decodes in a child: this executable, serving one picture.
    if args.len() == 1 && args[0] == waftmail_avif::CHILD_ARG {
        std::process::exit(waftmail_avif::serve());
    }
    if let Some(code) = waftmail_core::run_agent_cli_if_requested(&args) {
        std::process::exit(code);
    }
    app::list_perf_started();
    perf_trace::install();
    let mut lang = i18n::Lang::ZhCn;
    let mut theme = ThemeChoice::System;
    let mut window_size = (1280.0f32, 820.0f32);
    let mut select: Option<String> = None;
    // `--backdrop`: an opaque window with its own colour painted behind the translucent sidebar.
    // On Windows and Linux the desktop app's window is always opaque (lib.rs sets
    // `transparent = false` there), so that is how this window is drawn there too.
    let mut backdrop = !cfg!(target_os = "macos");
    // `--demo …` only with the test drivers (the `e2e-drivers` feature; packaged builds have none).
    #[cfg_attr(not(feature = "e2e-drivers"), allow(unused_mut))]
    let mut demo: Option<String> = None;
    let mut data_dir: Option<PathBuf> = None;
    // `--seed`, `--seed-large`: only with the test drivers (they read the source tree).
    #[cfg_attr(not(feature = "e2e-drivers"), allow(unused_mut))]
    let mut seed = false;
    #[cfg_attr(not(feature = "e2e-drivers"), allow(unused_mut))]
    let mut seed_large: Option<usize> = None;
    let mut web_storage: Option<PathBuf> = None;
    let mut keychain = false;
    // `--minimized` / `--hidden`: start in the background (the desktop's flags).
    let mut minimized = false;
    let mut sized = false;
    #[cfg(feature = "ui-snapshot")]
    let (mut snapshot, mut scale): (Option<PathBuf>, f32) = (None, 1.0);
    // 用 Waft 发送: the files on the command line, or those Explorer hands to this start.
    let mut args = args;
    #[cfg(target_os = "windows")]
    let from_explorer = system::explorer_menu::take_selection(&mut args);
    #[cfg(not(target_os = "windows"))]
    let from_explorer: Option<Option<SendFiles>> = None;
    let files = match from_explorer {
        Some(Some(files)) => Some(files),
        // Started for Explorer, which then asked nothing of it.
        Some(None) => return,
        None => SendFiles::split_off(&mut args).unwrap_or_else(|message| {
            eprintln!("{message}");
            std::process::exit(2);
        }),
    };
    let mut args = args.into_iter().map(|a| a.to_string_lossy().into_owned());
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
            #[cfg(feature = "e2e-drivers")]
            "--demo" => demo = args.next(),
            "--data-dir" => data_dir = args.next().map(PathBuf::from),
            #[cfg(feature = "e2e-drivers")]
            "--seed" => seed = true,
            #[cfg(feature = "e2e-drivers")]
            "--seed-large" => seed_large = args.next().and_then(|n| n.parse().ok()),
            // The desktop app's WebView data directory, to bring its localStorage over from.
            "--web-storage" => web_storage = args.next().map(PathBuf::from),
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
    // No `--data-dir`: the desktop's data directory for the production identity, an installed
    // test copy's own, or (a run where cargo built it) the sample mailbox (identity.rs).
    let location = if data_dir.is_none() { identity::default_location() } else { None };
    if let Some(location) = &location {
        if keychain && location.credentials != waftmail_core::CredentialStore::native_dev_keychain() {
            eprintln!("--keychain native-dev: this build keeps account secrets with the desktop app's ({:?})", location.credentials);
            std::process::exit(2);
        }
        data_dir = Some(location.data_dir.clone());
        if web_storage.is_none() {
            web_storage = location.web_storage.clone();
        }
        let identifier = if identity::production() { identity::DESKTOP_IDENTIFIER } else { identity::IDENTIFIER };
        eprintln!("[identity] {identifier}: {}", location.data_dir.display());
    }
    // `--demo startup-failure` / `startup-locate`: the startup card with the reference page's
    // failure (native/ui-reference/startup-setup.ts), for screenshots.
    #[cfg(feature = "e2e-drivers")]
    if let Some(issue) = demo.as_deref().and_then(startup::demo_issue) {
        startup::run_failure(issue, lang, theme, window_size, false);
        return;
    }
    let wish = match &files {
        Some(files) => Wish::Send(files.clone()),
        None if minimized => Wish::Background,
        None => Wish::Show,
    };
    let loaded = match &data_dir {
        None => {
            app::list_perf_phase("arguments read, single instance claimed");
            sample_mailbox().map(|mailbox| Some(OpenedMailbox { mailbox, lock: None, instance: None }))
        }
        Some(dir) => open_data_dir(dir, seed, seed_large, web_storage.as_deref(), location.is_some(), &wish),
    };
    // Keep the lock on this stack across application.run, outside its startup closure.
    let OpenedMailbox { mailbox, lock: _instance_lock, instance } = match loaded {
        Ok(Some(opened)) => opened,
        Ok(None) => {
            eprintln!("Waft is already running on this data directory; it was asked to come forward");
            return;
        }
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
    app::list_perf_phase("mailbox read");
    // A first run saves the language it opens in (app/settings, `adoptSettings`), before the
    // tray and the window read it.
    app::settings::adopt_first_run_language(mailbox.core.as_ref(), lang);
    // The mail code runs for a real data directory, not for the seeded sample mailbox.
    let mail = match &mailbox.core {
        None => None,
        Some(_) if sample_accounts_only(&mailbox) => {
            eprintln!("sample mailbox: mail sync and sending are off");
            None
        }
        Some(_) if location.is_some() => {
            let store = location.as_ref().map(|l| l.credentials.clone()).unwrap_or(waftmail_core::CredentialStore::Memory);
            eprintln!("account secrets: {store:?}");
            Some(store)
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
        app::list_perf_phase("application running");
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
            KeyBinding::new("k", PreviousMail, Some(LIST)),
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
            // A conversation in a window of its own (app/reader_window.rs).
            KeyBinding::new("r", compose::ReplyMail, Some(app::reader_window::KEYS)),
            KeyBinding::new("shift-r", compose::ReplyAllMail, Some(app::reader_window::KEYS)),
            KeyBinding::new("f", compose::ForwardMail, Some(app::reader_window::KEYS)),
            KeyBinding::new("shift-f", compose::ForwardMail, Some(app::reader_window::KEYS)),
        ]);
        // The keys of the chosen 快捷键方案: ↑ ↓ in Waft 现代, A and ⇧I in Gmail 经典.
        app::settings::bind_scheme_keys(cx, LIST);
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
        // 应用锁: with a password set, the first window opens locked (app/lock.rs).
        app::lock::start(core.as_ref(), cx);
        if let Some(instance) = instance {
            instance.listen();
        }
        // In the background from the start, as asked on the command line or in Settings (a
        // demo run only follows the command line).
        let hidden = if demo.is_some() { minimized } else { system::starts_hidden(minimized, core.as_ref()) };
        // How the main window is built: now, and again when it was let go in the background
        // and is asked for (src/system/release.rs). Out of sight unless `show`; at `at`, or
        // where it was last time unless --size asks for a size.
        let open_main: Rc<dyn Fn(model::Mailbox, Options, Option<system::window::Placement>, bool, &mut App) -> Task<anyhow::Result<WindowHandle<WaftApp>>>> =
            Rc::new(move |mailbox: model::Mailbox, opts: Options, at: Option<system::window::Placement>, show: bool, cx: &mut App| {
                let mut bounds = Bounds::centered(None, size(px(window_size.0), px(window_size.1)), cx);
                // At a whole point, as tao centres the desktop window: from a half point AppKit
                // widens the window by a pixel on a 1x screen (--size 963x820 came out 964 wide,
                // past the one-column breakpoint).
                bounds.origin = point(bounds.origin.x.round(), bounds.origin.y.round());
                let restored = at.or_else(|| if sized { None } else { system::window::restored_bounds(mailbox.core.as_ref(), cx) });
                let asked = restored.map_or(WindowBounds::Windowed(bounds), |at| at.bounds);
                let options = WindowOptions {
                    window_bounds: Some(asked),
                    // The screen the place is on (the main screen when none is known).
                    display_id: restored.and_then(|at| at.display),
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
                    // AppKit supplies the Sidebar material below the GPUI surface. GPUI's
                    // Blurred mode removes the material tint, exposing bright windows behind us.
                    window_background: if backdrop { WindowBackgroundAppearance::Opaque } else { WindowBackgroundAppearance::Transparent },
                    window_min_size: Some(size(px(740.), px(560.))),
                    app_id: Some(crate::identity::IDENTIFIER.into()),
                    ..Default::default()
                };
                // GPUI's X11 window shows even when asked not to (src/system/window.rs).
                system::window::opening(show);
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
        app::list_perf_phase("main window asked for");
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
        // The letter opens over the main window, once that is there.
        if let Some(files) = files {
            system::send(system::SystemEvent::SendFiles(files));
        }
        #[cfg(feature = "e2e-drivers")]
        if let Some(demo) = demo.as_deref() {
            system::demo::run(demo, cx);
        }
    });
}
