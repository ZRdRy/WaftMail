//! The main window: sidebar, mail list and reader, laid out and styled as the current
//! interface (Sidebar.tsx, MessageList.tsx, ThreadReader.tsx; docs/native-rewrite/02 §4).

use chrono::TimeZone;
use futures::StreamExt;
use gpui::{
    actions, div, list, prelude::*, px, AnyElement, App, ClipboardItem, Context, FocusHandle,
    FontWeight, ListAlignment, ListState, MouseButton, Rgba, ScrollHandle, SharedString, Window,
};

// The local Agent bridge: its socket at launch and quit, `draft open` (app/agent_bridge.rs).
mod agent_bridge;
mod composing;
mod confirm;
mod custom_snooze;
mod images_e2e;
mod palette;
mod links;
mod link_focus;
mod link_focus_e2e;
mod animated_number;
mod list;
mod list_view;
// Multiple selection and row focus (MessageList.tsx, threadSelection.ts), the batch bar, and
// the narrow layout (App.tsx).
mod selection;
mod multiselect;
mod batch_bar;
mod layout;
mod multiselect_e2e;
pub(crate) mod pointer_motion;
mod detail;
// 逐封处理, the Inbox one conversation at a time (FlowView.tsx).
pub(crate) mod flow;
// The first run: the welcome scene and the guided tour (app/tour.rs, app/intro.rs).
pub(crate) mod intro;
// 应用锁: the password asked for before the window shows mail (app/lock.rs).
pub(crate) mod lock;
pub(crate) mod tour;
mod mark_read_e2e;
// 移到文件夹's IME guard, the row menu's snooze memory and 恢复 against a loopback server.
mod restore_e2e;
/// A text field's menu, opened and chosen in (`--demo text-menu-e2e`, macOS).
#[cfg(target_os = "macos")]
mod text_menu_e2e;
/// Spelling and substitutions in a compose window (`--demo spelling-e2e`, macOS).
#[cfg(target_os = "macos")]
mod spelling_e2e;
/// WebView2's and WebKitGTK's field menus, chosen in (`--demo text-menu-engine-e2e`).
mod text_menu_engine_e2e;
mod list_e2e;
mod list_perf;
// `--demo bench:<scenario>`: the benchmark driver (scripts/bench/PROTOCOL.md).
mod bench;
mod mail;
// Dragging the mailboxes into another order, and 上移 / 下移 (app/mailbox_order.rs).
mod mailbox_order;
mod mailbox_order_e2e;
mod menu;
mod move_picker;
pub(crate) mod reader;
pub(crate) mod reader_window;
pub(crate) mod settings;
mod ai_reply;
pub(crate) mod ai_ui;
pub(crate) mod selectable;
mod sidebar;
// `waftmail.layout.v1`: the list width and the folded sidebar, kept between runs.
mod layout_memory;
// The divider between the list and the reader, the sidebar's spring, the headers' drag
// regions (app/columns.rs).
mod columns;
mod columns_e2e;
// What src/system asks of the main window (notification clicks, the menu bar item).
mod system_hooks;
// What holds the hidden main window, what it shows and how a rebuilt one restores it
// (src/system/release.rs).
mod released;
pub(crate) use mail::probe;
pub(crate) use released::ReleasedView;
mod thread_reader;
// The reader's mail security: SecurityCard, its dialog, the list's risk shield (app/security.rs).
mod security;
// pub(crate): the compose window's toasts share its timing curves.
pub(crate) mod toast;
// The in-app update: the sidebar card, its notes, 检查更新 (app/updater.rs).
mod updater;
// The decision model's filters, badges and tags (app/triage.rs) and 待办事项 (app/todos.rs).
mod triage;
mod todos;
pub(crate) mod title_tip;
// Writes still running waited for at quit (app/saves.rs).
pub(crate) mod saves;

pub use list_perf::{phase as list_perf_phase, started as list_perf_started};
pub use multiselect::bind_keys as multiselect_keys;

use crate::i18n::Lang;
use crate::model::{list_time, Mailbox, Thread, ThreadAction};
use crate::snooze::snooze_choices;
use confirm::ConfirmState;
use menu::{Entry, Hint, Item, MenuState};
use crate::scrollbar::{gutter_px, scrollbar, Source};
use crate::theme::{shadows, Theme, DARK, LIGHT};
use crate::widgets::{tabular_nums, icon, icon_pill, liquid_pill, seg, seg_divider, Hairline};

actions!(
    waft,
    [Copy, NextMail, PreviousMail, ToggleSidebar, Quit, Archive, ToggleRead, ToggleStar, Trash, Snooze, MoveTo, TogglePalette]
);

/// What a menu item or a confirmed dialog does.
#[derive(Clone, Debug)]
pub(crate) enum MenuAction {
    Thread(Vec<String>, ThreadAction),
    /// The action, already confirmed.
    Apply(Vec<String>, ThreadAction),
    /// A toast's 撤销: the reverse action, without a toast of its own (`silent: true`).
    Undo(Vec<String>, ThreadAction),
    /// Spam asks first (`mutateThreads` with action "spam").
    ConfirmSpam(Vec<String>),
    /// Delete in Drafts, confirmed: the drafts of these conversations go, nothing else.
    DiscardThreads(Vec<String>),
    ConfirmPurge(Vec<String>),
    Purge(Vec<waftmail_core::TrashItem>),
    /// 深色模式下调暗邮件, switched and saved.
    ToggleDarken,
    /// 拷贝邮件信息: the subject and sender, put on the clipboard.
    CopyInfo(String),
    /// 在新窗口打开: the conversation in a window of its own (`app/reader_window.rs`).
    OpenInWindow(String),
    /// 自定义提醒时间: the dialog that asks for a date and time (`app/custom_snooze.rs`).
    CustomSnooze(Vec<String>),
    /// 移到 a destination (`moveThreads`, `app/move_picker.rs`).
    Move(Vec<String>, crate::move_targets::Destination),
    /// 移到文件夹… / 查找文件夹…: the folder picker (V).
    OpenMovePicker(Vec<String>),
    /// The 移到 toast's 撤销: each conversation back where it was (`undoMove`).
    UndoMove(Vec<move_picker::Trip>),
    CancelMoves(Vec<String>),
    /// Not built yet in the native client (folder picker, export, AI).
    Pending(&'static str),
    /// New mail, reply, forward, drafts (the compose window, `app/composing.rs`).
    Compose(composing::ComposeAction),
    /// A link in the mail body: check it, then open it or ask first.
    OpenLink(waftmail_mail_html::LinkHit),
    /// A link the user chose to open after the warning.
    OpenUrl(String),
    CopyLink(String),
    /// 在文件夹中显示: a saved file selected in Finder (`revealFiles`).
    RevealFile(std::path::PathBuf),
    /// The account switcher and the labels' dialogs (`app/sidebar.rs`).
    Sidebar(sidebar::SidebarAction),
    /// Sync, sign-in and 撤销发送 (`app/mail.rs`).
    Mail(mail::MailAction),
    /// 上移, or 下移 when true: a mailbox one place up or down its list (`app/mailbox_order.rs`).
    MoveMailbox(mailbox_order::OrderList, String, bool),
    /// The settings dialog at a tab (a translation error's 翻译设置).
    OpenSettings(&'static str),
    /// 全部已读's 撤销 (`app/list_view.rs`).
    List(list_view::ListAction),
    /// 逐封处理: entering and leaving it (`app/flow.rs`).
    Flow(flow::FlowAction),
    /// The guided tour (app/tour.rs): ⌘K 新手引导.
    Tour(tour::TourAction),
    /// The security card's confirmed moves, AI review and 撤销 (`app/security.rs`).
    Security(security::SecurityAction),
    /// The decision model's filters and filing (`app/triage.rs`).
    Triage(triage::TriageAction),
    /// 提取待办 and the to-do settings' 撤销 (`app/todos.rs`).
    Todos(todos::TodoAction),
    /// AI 回复's 撤销: the quick replies and tones before (none: the defaults), and whether it
    /// undoes 恢复默认 (`app/settings/ai_reply_page.rs`).
    AiReplyPrefs(Option<waftmail_core::models::AiReplySettings>, bool),
    /// The reader's export, print and unsubscribe actions and attachments (app/reader/export.rs).
    ReaderFile(reader::export::FileAction),
}

pub const SIDEBAR_WIDTH: f32 = 220.;
/// `ui-monospace` on macOS (SF Mono).
pub const MONO: &str = ".AppleSystemUIFontMonospaced";
/// The folded sidebar (`COLLAPSED_SIDEBAR_WIDTH`): 92px on the Mac, room for the window
/// buttons; 64px elsewhere.
pub const COLLAPSED_SIDEBAR_WIDTH: f32 = if cfg!(target_os = "macos") { 92. } else { 64. };
pub const DEFAULT_LIST_WIDTH: f32 = 368.;
pub const MIN_LIST_WIDTH: f32 = 304.;
/// Where the last snooze choice is kept (`waftmail.snooze.last` in the WebView's localStorage).
const LAST_SNOOZE_KEY: &str = "snooze.last";
pub const MIN_DETAIL_WIDTH: f32 = 440.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl gpui::Global for ThemeChoice {}

impl ThemeChoice {
    pub(crate) fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::System => system_dark,
            Self::Light => false,
            Self::Dark => true,
        }
    }
}

#[derive(Clone)]
enum Row {
    Group(String),
    Thread(usize),
    /// 加载更早的邮件, under the conversations while there are more (app/list.rs).
    More,
}

pub struct Options {
    pub lang: Lang,
    pub theme: ThemeChoice,
    /// Paint the capture backdrop behind the translucent sidebar (comparison screenshots).
    pub backdrop: bool,
    pub select: Option<String>,
    /// Opens a menu or dialog at startup, for screenshots: `menu`, `snooze` or `spam`.
    pub demo: Option<String>,
    /// Start the mail code (sync, sending) with account secrets kept here (`app/mail.rs`);
    /// `None` in sample mode and for the seeded sample mailbox.
    pub mail: Option<waftmail_core::CredentialStore>,
}

pub struct WaftApp {
    mailbox: Mailbox,
    lang: Lang,
    theme_choice: ThemeChoice,
    system_dark: bool,
    backdrop: bool,
    #[cfg(target_os = "macos")]
    sidebar_appearance: Option<ThemeChoice>,
    folder: &'static str,
    /// What the list has read and how it reads more (`app/list.rs`).
    list: list::ListData,
    /// The counts drawn with `AnimatedNumber` (app/animated_number.rs).
    numbers: animated_number::Numbers,
    sidebar_collapsed: bool,
    list_width: f32,
    /// The snooze choice picked last (`lastSnoozeChoice`), highlighted when the popover opens.
    last_snooze: Option<crate::snooze::SnoozeId>,
    /// 深色模式下调暗邮件 (`darkenMessages`, on by default): in dark mode the mail is recoloured
    /// for the dark reader; off, it is shown on a white sheet.
    darken_messages: bool,
    rows: Vec<Row>,
    list_state: ListState,
    reader_scroll: ScrollHandle,
    selected: Option<String>,
    /// A later compose request supersedes an earlier attachment fetch.
    compose_intent: u64,
    wake: futures::channel::mpsc::UnboundedSender<()>,
    pub focus: FocusHandle,
    menu: Option<MenuState>,
    confirm: Option<ConfirmState>,
    custom_snooze: Option<custom_snooze::CustomSnoozeState>,
    /// Waft 设置 and the settings it keeps (`app/settings`).
    settings: settings::SettingsState,
    /// ⌘K: the command palette (`app/palette.rs`).
    palette: Option<palette::PaletteState>,
    /// 移到: the folder picker and the recently used destinations (`app/move_picker.rs`).
    moves: move_picker::Moves,
    me: gpui::WeakEntity<WaftApp>,
    /// The link under the pointer and where it leads.
    link_preview: Option<(String, waftmail_core::LinkPreview)>,
    toaster: toast::Toaster,
    /// The open conversation and its bodies (`app/thread_reader.rs`), the text menu and the
    /// quote toggle (`app/reader.rs`).
    reader: reader::ReaderState,
    /// The mailbox shown, the open label, the label tree and dragging (`app/sidebar.rs`).
    sidebar: sidebar::SidebarState,
    /// The mailboxes as they are put in another order (`app/mailbox_order.rs`).
    order: mailbox_order::MailboxOrder,
    /// Sync statuses, refreshes after the mail code's changes, sends (`app/mail.rs`).
    mail: mail::MailState,
    /// The open conversation's messages, read in the background (`app/detail.rs`).
    detail: detail::DetailState,
    /// 逐封处理: whether it shows, its card and its counts (`app/flow.rs`).
    flow: flow::FlowState,
    /// The first run's welcome and tour (app/tour.rs, app/intro.rs).
    tour: tour::TourState,
    intro: Option<intro::IntroState>,
    /// The security cards drawn, their dialog and the session's sender checks (`app/security.rs`).
    security: security::SecurityState,
    /// The ticked conversations, row focus and the batch bar (`app/multiselect.rs`).
    multi: multiselect::MultiState,
    /// The window's width and the narrow layout's single column (`app/layout.rs`).
    layout: layout::LayoutState,
    /// The decision model: its configuration, the inbox's 待回复 / 分类 filter, the badges and
    /// the reader's tag (`app/triage.rs`).
    triage: triage::TriageState,
    /// 待办事项 (`app/todos.rs`).
    todos: todos::TodosState,
    /// The in-app update: what was found, downloaded, installing (`app/updater.rs`).
    updater: updater::UpdaterState,
    /// 应用锁: the lock screen's field and Settings' dialog (`app/lock.rs`). Whether the
    /// windows are locked is the app's, not this view's.
    lock: lock::LockState,
    /// The view of one conversation in a window of its own (`app/reader_window.rs`): the
    /// reader only, with what belongs to the main window left to it.
    own_window: bool,
}

const SYSTEM_FOLDERS: [(&str, &str, &str); 8] = [
    ("inbox", "收件箱", "inbox"),
    ("starred", "星标邮件", "star"),
    ("snoozed", "稍后处理", "clock"),
    ("sent", "已发送", "send"),
    ("drafts", "草稿箱", "file-text"),
    ("archive", "归档邮件", "archive"),
    ("spam", "垃圾邮件", "shield-alert"),
    ("trash", "废纸篓", "trash2"),
];

impl WaftApp {
    pub fn new(mailbox: Mailbox, options: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(options.theme);
        Self::build(mailbox, options, false, window, cx)
    }

    /// The main window's view, or with `own_window` the view of the conversation in
    /// `options.select` in a window of its own (app/reader_window.rs). That one starts none
    /// of what there is one of for the run: the mail code and its events (`options.mail` is
    /// `None`), the Agent bridge, the decision model, the updater, the saved layout.
    fn build(mailbox: Mailbox, options: Options, own_window: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        list_perf::phase("main window open");
        // The display the first bodies choose their `srcset` pictures for (app/thread_reader.rs).
        waftmail_mail_view::note_display_scale(window.scale_factor());
        // The interface font and line breaking follow the document's `lang`, as in WebKit.
        cx.text_system().set_language(Some(options.lang.tag()));
        // Read before the first body is laid out, so a dark reader never shows the other way first.
        let darken_messages = mailbox.core.as_ref().and_then(|core| core.settings().ok()).map_or(true, |s| s.darken_messages);
        let settings_state = settings::SettingsState::new(mailbox.core.as_ref(), options.lang, options.theme);
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                let alive = this
                    .update(cx, |app, cx| {
                        for body in app.reader_bodies() {
                            body.borrow_mut().doc.poll_resources();
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
        cx.observe_window_appearance(window, |app, window, cx| {
            app.system_dark = matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            );
            app.reload_body();
            cx.notify();
        })
        .detach();
        let system_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        let list = list::ListData::new(&mailbox.threads, mailbox.first_page_more);
        let tour = tour::TourState::new(mailbox.core.as_ref(), options.demo.as_deref(), options.mail.is_none());
        let mut app = Self {
            mailbox,
            lang: options.lang,
            theme_choice: options.theme,
            system_dark,
            backdrop: options.backdrop,
            #[cfg(target_os = "macos")]
            sidebar_appearance: None,
            folder: "inbox",
            list,
            numbers: Default::default(),
            sidebar_collapsed: false,
            list_width: DEFAULT_LIST_WIDTH,
            last_snooze: None,
            darken_messages,
            rows: Vec::new(),
            list_state: ListState::new(0, ListAlignment::Top, px(400.)),
            reader_scroll: ScrollHandle::new(),
            selected: None,
            compose_intent: 0,
            wake: tx,
            focus: cx.focus_handle(),
            menu: None,
            confirm: None,
            custom_snooze: None,
            settings: settings_state,
            palette: None,
            moves: Default::default(),
            me: cx.entity().downgrade(),
            link_preview: None,
            toaster: Default::default(),
            reader: reader::ReaderState::new(cx),
            sidebar: sidebar::SidebarState::new(),
            order: Default::default(),
            mail: mail::MailState::new(cx),
            detail: detail::DetailState::new(cx),
            flow: Default::default(),
            tour,
            intro: None,
            security: Default::default(),
            multi: Default::default(),
            layout: layout::LayoutState::new(f32::from(window.viewport_size().width)),
            triage: Default::default(),
            todos: Default::default(),
            updater: updater::UpdaterState::new(),
            lock: Default::default(),
            own_window,
        };
        app.load_sidebar();
        // The list width and the folded sidebar of the last run (app/layout_memory.rs).
        if !own_window {
            app.load_layout();
        }
        // Reduce Motion read again, and the rows' focus ring shown or hidden, as the window
        // comes to the front or leaves it (app/layout.rs, app/multiselect.rs).
        crate::motion::refresh_reduced_motion();
        cx.observe_window_activation(window, |_, _, cx| {
            crate::motion::refresh_reduced_motion();
            cx.notify();
        })
        .detach();
        // Toasts stop counting down while the window isn't shown (sonner's visibilitychange).
        app.toaster.hidden = !window.is_visible();
        cx.observe_window_visibility(window, |app, visibility, _, cx| app.set_toasts_hidden(!visibility.is_visible(), cx)).detach();
        // What the interface saved in the background (Core::save_ui_value) and is not written
        // yet is written before the app quits.
        if let Some(core) = app.mailbox.core.clone() {
            cx.on_app_quit(move |_, _| {
                if let Err(e) = core.flush_ui_values() {
                    eprintln!("[waftmail-native] could not save interface state: {e}");
                }
                async {}
            })
            .detach();
        }
        app.rebuild_rows();
        // The list's minute clock (app/list.rs).
        app.start_list_clock(cx);
        // `[list-perf] startup: …` with WAFT_LIST_PERF=1 (app/list_perf.rs).
        list_perf::phase("app state built");
        app.start_mail(options.mail.clone(), window, cx);
        list_perf::phase("mail started");
        // Website icons for the mailboxes on their own domain, up front (src/domain_icon.rs).
        app.load_domain_icons(cx);
        list_perf::phase("domain icons asked for");
        // One of each for the run, in the main window.
        if !own_window {
            app.start_agent_bridge(window, cx);
            list_perf::phase("agent bridge started");
            // The decision model's configuration and events (app/triage.rs).
            app.start_triage(window, cx);
            list_perf::phase("triage started");
            // The update checks, where updates are supported (app/updater.rs).
            app.start_updater(options.demo.as_deref(), cx);
            list_perf::phase("updater started");
        }
        if let Some(id) = options.select {
            app.select_thread(&id);
        } else if !crate::system::release::restoring_view(cx) {
            // A cold start opens the first conversation. On rebuild, avoid racing
            // the saved selection with an unrelated detail read and body layout.
            app.open_first_at_start();
        }
        list_perf::phase("first conversation asked for");
        // The folders and counts after the list (app/list.rs), once nothing here reads the
        // database any more: their read holds it for a few hundred ms on a large mailbox.
        if !own_window {
            app.read_folders_at_start(cx);
        }
        // WAFT_PROBE_TEXT="13:500:Lumen Cloud|11:400:18分钟前" prints each text's width as the
        // interface lays it out (size in px, CSS weight), for comparisons with WebKit.
        #[cfg(feature = "e2e-drivers")]
        if let Ok(spec) = std::env::var("WAFT_PROBE_TEXT") {
            cx.defer_in(window, move |_, window, _| {
                for item in spec.split('|') {
                    let mut parts = item.splitn(3, ':');
                    let (Some(size), Some(weight), Some(text)) = (parts.next(), parts.next(), parts.next()) else { continue };
                    let (Ok(size), Ok(weight)) = (size.parse::<f32>(), weight.parse::<f32>()) else { continue };
                    let mut font = gpui::font(".SystemUIFont");
                    font.weight = gpui::FontWeight(weight);
                    let run = gpui::TextRun { letter_spacing: Default::default(), len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
                    let line = window.text_system().shape_line(text.to_string().into(), px(size), &[run], None);
                    eprintln!("probe {size}px {weight} {text:?} width {}", f32::from(line.width));
                }
            });
        }
        // The snooze choice picked last, from an earlier run (`lastSnoozeChoice`).
        if let Some(core) = app.mailbox.core.clone() {
            let read = cx.background_spawn(async move { core.ui_value(LAST_SNOOZE_KEY).ok().flatten() });
            cx.spawn(async move |this, cx| {
                let last = read.await.as_deref().and_then(crate::snooze::SnoozeId::parse);
                let _ = this.update(cx, |app, _| {
                    if app.last_snooze.is_none() {
                        app.last_snooze = last;
                    }
                });
            })
            .detach();
        }
        // The destinations 移到 used last, from an earlier run (`recentMoveTargets`).
        app.load_recent_moves(cx);
        // `--demo …`: the end-to-end, screenshot and benchmark drivers. Not in packaged builds
        // (the `e2e-drivers` feature, Cargo.toml).
        #[cfg(feature = "e2e-drivers")]
        if let Some(demo) = options.demo {
            let ids = app.targets();
            cx.defer_in(window, move |app, window, cx| match demo.as_str() {
                "menu" | "snooze" => {
                    // A right click on the first conversation (at 420, 200, as the reference does).
                    let first = app.rows.iter().find_map(|r| match r {
                        Row::Thread(i) => Some(app.mailbox.threads[*i].id.clone()),
                        _ => None,
                    });
                    let entries = app.thread_menu_entries(first.into_iter().collect());
                    app.open_context_menu(gpui::point(px(420.), px(200.)), entries, window, cx);
                    if demo == "snooze" {
                        if let Some(menu) = app.menu.as_mut() {
                            menu.highlighted = Some(4);
                            menu.sub = Some((4, Some(1)));
                        }
                    } else if let Some(menu) = app.menu.as_mut() {
                        menu.highlighted = Some(1);
                    }
                }
                // L: the snooze choices below the reader's clock button.
                "snooze-popover" => app.open_snooze_menu(window, cx),
                // L, then 自定义提醒时间: the dialog with an hour from now.
                "custom-snooze" => app.open_custom_snooze(ids.clone(), window, cx),
                // Then a click on the field: WebKit's calendar under it (datetime_popover.rs).
                "custom-snooze-calendar" => app.custom_snooze_calendar_demo(ids.clone(), window, cx),
                // The same with the calendar Windows' or Linux's WebView draws (datetime_popover/drawn.rs).
                "custom-snooze-calendar-chromium" | "custom-snooze-calendar-gtk" => {
                    let gtk = matches!(demo.as_str(), "custom-snooze-calendar-gtk");
                    crate::datetime_popover::drawn::force(if gtk { crate::datetime_popover::drawn::Style::Gtk } else { crate::datetime_popover::drawn::Style::Chromium });
                    app.custom_snooze_calendar_demo(ids.clone(), window, cx)
                }
                #[cfg(target_os = "macos")]
                "custom-snooze-calendar-e2e" => app.custom_snooze_calendar_e2e(ids.clone(), window, cx),
                // 设置提醒 with an hour ago: the message under the field.
                "custom-snooze-error" => {
                    app.open_custom_snooze(ids.clone(), window, cx);
                    if let Some(state) = app.custom_snooze.as_mut() {
                        let past = chrono::NaiveDate::from_ymd_opt(2026, 12, 10).and_then(|d| d.and_hms_opt(8, 30, 0)).unwrap_or_default();
                        state.field = crate::datetime_field::DateTimeField::new(state.field.format.clone(), past);
                    }
                    app.submit_custom_snooze(window, cx);
                }
                // Typed into the field, number by number, then 设置提醒: 2027/01/05 08:00.
                "custom-snooze-type" => {
                    app.open_custom_snooze(ids.clone(), window, cx);
                    if let Some(state) = app.custom_snooze.as_mut() {
                        let at = std::time::Instant::now();
                        state.field.focus_first();
                        for d in [2, 0, 2, 7, 0, 1, 0, 5, 0, 8, 0, 0] {
                            state.field.type_digit(d, at);
                        }
                    }
                    app.submit_custom_snooze(window, cx);
                }
                // The 更多操作 menu with its first item highlighted (ArrowDown after the click),
                // or with the 移到 submenu open and its first item highlighted (ArrowRight);
                // "-recent" after a move to 账单.
                demo @ ("reader-menu" | "reader-menu-move" | "reader-menu-move-recent") => {
                    if demo.ends_with("-recent") {
                        app.moves.recent = vec!["acct-personal:账单".into()];
                    }
                    app.open_more_menu(window, cx);
                    let move_sub = demo != "reader-menu";
                    if let Some(menu) = app.menu.as_mut() {
                        let target = if move_sub {
                            menu.entries.iter().position(|e| matches!(e, Entry::Item(Item { submenu: Some(_), .. })))
                        } else {
                            Some(0)
                        };
                        menu.highlighted = target;
                        if move_sub {
                            menu.sub = target.map(|ix| (ix, Some(0)));
                        }
                    }
                }
                "spam" => app.run_menu_action(MenuAction::ConfirmSpam(ids), window, cx),
                // Drafts, its first conversation, then delete (⌫): discards the draft, or asks
                // first with 删除前确认 on.
                "drafts-trash" => {
                    app.select_folder("drafts", None, cx);
                    app.when_list_settled(window, cx, |app, window, cx| {
                        let first = app.visible_ids().into_iter().next();
                        if let Some(id) = first {
                            app.select_thread(&id);
                            app.mutate(vec![id], ThreadAction::Trash, window, cx);
                        }
                        cx.notify();
                    });
                }
                // A link whose text names another site, clicked; and the pointer over a link.
                "link-warning" => app.activate_link(
                    waftmail_mail_html::LinkHit { href: "https://evil.example/login".into(), label: "https://bank.example".into() },
                    window,
                    cx,
                ),
                "link-preview" => {
                    // After the start-up appearance change has reloaded the body.
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                        let _ = this.update_in(cx, |app, window, cx| {
                            app.on_link_event(
                                waftmail_mail_view::LinkEvent::Hover(Some(
                                    "https://www.lumen-cloud.example/billing?ref=mail".into(),
                                )),
                                window,
                                cx,
                            )
                        });
                    })
                    .detach();
                }
                // `toast.loading`, its spinner held 0.3 s in, as ui-reference captures it.
                "toast-loading" => {
                    app.toaster.spinner_at = Some(0.3);
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                        let _ = this.update(cx, |app, cx| {
                            app.toast_keyed("demo-loading", toast::ToastKind::Loading, "正在准备转发的原附件…".into(), None, cx)
                        });
                    })
                    .detach();
                }
                // The archive toast, and with "toasts" two before it, as ui-reference shows them.
                demo @ ("toast" | "toasts") => {
                    let stacked = demo == "toasts";
                    cx.spawn_in(window, async move |this, cx| {
                        let executor = cx.background_executor().clone();
                        let pause = |ms| executor.timer(std::time::Duration::from_millis(ms));
                        pause(1500).await;
                        if stacked {
                            let _ = this.update(cx, |app, cx| app.toast(toast::ToastKind::Normal, "没有未读邮件".into(), None, cx));
                            pause(120).await;
                            let _ = this.update(cx, |app, cx| {
                                app.toast(toast::ToastKind::Error, "操作未完成：网络连接已断开".into(), None, cx)
                            });
                            pause(120).await;
                        }
                        let _ = this.update(cx, |app, cx| {
                            let undo = Some(("撤销".into(), MenuAction::Pending("demo undo")));
                            app.toast(toast::ToastKind::Success, "已归档".into(), undo, cx)
                        });
                    })
                    .detach();
                }
                // forgetAccounts' toast once a real mailbox replaces the samples (app/list.rs
                // `accounts_read`), as ui-reference's "toast-samples-removed" shows it.
                "toast-samples-removed" => {
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                        let _ = this.update(cx, |app, cx| {
                            let title = app.lang.t("示例邮件已移除");
                            app.toast(toast::ToastKind::Success, title, None, cx)
                        });
                    })
                    .detach();
                }
                "link-menu" => app.on_link_event(
                    waftmail_mail_view::LinkEvent::Menu(
                        waftmail_mail_html::LinkHit { href: "https://www.lumen-cloud.example/billing".into(), label: "Billing".into() },
                        gpui::point(px(800.), px(400.)),
                    ),
                    window,
                    cx,
                ),
                // V: the 移到文件夹 picker, and `move-e2e:<search>` (app/move_picker.rs).
                demo if demo.starts_with("move-") => app.move_demo(demo, window, cx),
                demo if demo.starts_with("palette") => app.palette_demo(demo, window, cx),
                demo if demo.starts_with("sidebar") => app.sidebar_demo(demo, window, cx),
                // The benchmark driver (app/bench.rs, scripts/bench/PROTOCOL.md).
                demo if demo.starts_with("bench:") => app.bench_demo(demo, window, cx),
                // Timings on a large mailbox (app/list_perf.rs).
                "list-perf" => app.list_perf_demo(window, cx),
                "list-perf-scroll" => app.list_perf_scroll(window, cx),
                // Paging, scopes, filters, refreshes and stale reads (app/list_e2e.rs).
                "list-e2e" => app.list_demo(window, cx),
                "list-e2e-narrow" => app.list_narrow_demo(window, cx),
                // A plain-text mail translated against loopback servers (app/reader/plain_translation_e2e.rs).
                demo if demo.starts_with("translate-plain-e2e") => app.plain_translation_e2e(demo, window, cx),
                demo if demo.starts_with("reader-ai-e2e") => app.reader_ai_e2e(demo, window, cx),
                // The decision model's filters, badges, tags and settings, and 待办事项 (app/triage/demo.rs,
                // app/todos/demo.rs); `triage-e2e:…` and `todos-e2e:…` against loopback servers.
                demo if demo.starts_with("triage") => app.triage_demo(demo, window, cx),
                demo if demo.starts_with("todo") => app.todos_demo(demo, window, cx),
                // The 更多 menu's export actions and attachments (app/reader/export_demo.rs).
                // The pointer resting at `tip:<x>,<y>` until the tooltip of what is there shows.
                demo if demo.starts_with("tip:") => {
                    let mut at = demo["tip:".len()..].split(',').filter_map(|n| n.parse::<f32>().ok());
                    if let (Some(x), Some(y)) = (at.next(), at.next()) {
                        cx.spawn_in(window, async move |_, cx| {
                            for nudge in [0., 1.] {
                                cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
                                let position = gpui::point(px(x + nudge), px(y));
                                let moved = gpui::MouseMoveEvent { position, pressed_button: None, modifiers: gpui::Modifiers::default() };
                                let _ = cx.update(|window, cx| _ = window.dispatch_event(gpui::PlatformInput::MouseMove(moved), cx));
                            }
                        })
                        .detach();
                    }
                }
                demo if demo.starts_with("reader-export") => app.reader_export_demo(demo, window, cx),
                demo if demo.starts_with("reader-") => app.reader_demo(demo, window, cx),
                // A conversation's cards: `thread-expand:3`, `thread-focus:2`, … (app/thread_reader.rs).
                demo if demo.starts_with("thread-") => app.thread_demo(demo, window, cx),
                demo if demo.starts_with("compose") => app.compose_demo(demo, window, cx),
                // 添加邮箱账号 and the strip under the list (app/mail/add_account.rs).
                demo if demo.starts_with("add-account") || demo.starts_with("strip-") => app.account_demo(demo, window, cx),
                // Sync and send against loopback servers (`mail-e2e:<imap>:<smtp>`, app/mail.rs).
                demo if demo.starts_with("mail-") => app.mail_demo(demo, window, cx),
                // Remote pictures against loopback servers (`images-e2e:<imap>:<smtp>`, app/images_e2e.rs).
                demo if demo.starts_with("images-e2e") => app.images_demo(demo, window, cx),
                // Waft 设置 on a page (`settings-general`, …), and `settings-e2e` (app/settings).
                demo if demo.starts_with("settings") => app.settings_demo(demo, window, cx),
                // The security card's states, its dialog and the list's shields (app/security/demo.rs).
                demo if demo.starts_with("security") => app.security_demo(demo, window, cx),
                demo if demo.starts_with("agent-") => app.agent_demo(demo, window, cx),
                // 列表密度 紧凑单行, as the setting leaves the list.
                "list-compact" => app.change_setting(settings::values::Change::ListDensity("list".into()), cx),
                // 全部已读 against loopback servers (`mark-read-e2e:…`, app/mark_read_e2e.rs).
                demo if demo.starts_with("mark-read-e2e") => app.mark_read_demo(demo, window, cx),
                // 移到文件夹's IME guard, the row menu's 稍后提醒 and 恢复 (`restore-e2e:…`, app/restore_e2e.rs).
                demo if demo.starts_with("restore-e2e") => app.restore_demo(demo, window, cx),
                // The list's loading, empty and error states and its filters (app/list_view.rs).
                demo if demo.starts_with("list-") => app.list_state_demo(demo, window, cx),
                // 逐封处理: its card, the queue part done, finished, and against a data dir (app/flow.rs).
                demo if demo.starts_with("flow") => app.flow_demo(demo, window, cx),
                // The welcome scene and the tour's steps (app/intro.rs, app/tour.rs).
                demo if demo.starts_with("tour") || demo.starts_with("first-run") => app.first_run_demo(demo, window, cx),
                // The error card of a window that failed to draw (startup.rs).
                "render-error" => crate::startup::fail_next_render(cx.entity_id(), crate::startup::RENDER_ERROR_DEMO.into()),
                // The same, then 重新加载 clicked, for tests/startup_e2e.rs.
                "render-error-check" => crate::startup::check_render_error(window, cx),
                // The website icons of mailboxes on their own domain (src/domain_icon.rs), for
                // tests/domain_icon_e2e.rs.
                "domain-icon-e2e" => {
                    let emails = app.mailbox.accounts.iter().filter(|a| a.provider == "customImap").map(|a| a.email.clone()).collect();
                    crate::domain_icon::report_when_resolved(emails, window, cx)
                }
                // A text field's menu (src/text_menu.rs), for tests/text_menu_e2e.rs.
                #[cfg(target_os = "macos")]
                "text-menu-e2e" => app.text_menu_demo(window, cx),
                // Spelling and substitutions (src/spelling.rs), for tests/spelling_e2e.rs.
                #[cfg(target_os = "macos")]
                "spelling-e2e" => app.spelling_demo(window, cx),
                // WebView2's and WebKitGTK's field menus, for tests/text_menu_engine_e2e.rs.
                "text-menu-engine-e2e" => app.text_menu_engine_demo(window, cx),
                // The field's and the body's menu left open, for the Windows and Linux CI
                // screenshots.
                "text-menu-show" => app.text_menu_show_demo(false, window, cx),
                "text-menu-show-rich" => app.text_menu_show_demo(true, window, cx),
                // Ticking, the batch bar, row focus and the window's widths (app/multiselect_e2e.rs).
                "multiselect-e2e" => app.multiselect_demo(window, cx),
                // The divider, the sidebar's fold, its pill, footer and popover keys, the drag
                // regions, and what the next run opens on (app/columns_e2e.rs).
                demo if demo.starts_with("layout-e2e") => app.layout_demo(demo, window, cx),
                // A mailbox dragged into another place, and `mailbox-order-e2e` (app/mailbox_order_e2e.rs).
                demo if demo.starts_with("mailbox-order") => app.mailbox_order_demo(demo, window, cx),
                demo @ ("multiselect" | "multiselect-all" | "multiselect-trash" | "row-focus" | "resized") => app.multiselect_shot_demo(demo, cx),
                "motion-list" => app.list_motion_demo(window, cx),
                demo @ ("motion-settings-nav" | "motion-search-pill") => app.pointer_motion_demo(demo, window, cx),
                // The update card, its notes and 检查更新; `update-e2e` (app/updater/demo.rs).
                demo if demo.starts_with("update-") => app.update_demo(demo, window, cx),
                _ => {}
            });
        }
        app
    }

    /// `loadDomainIcon` for each mailbox on its own domain, as the sidebar does whenever the
    /// mailboxes change, so the account menu opens with their icons in place.
    fn load_domain_icons(&self, cx: &mut Context<Self>) {
        let accounts = self.mailbox.accounts.iter().map(|a| (a.provider.as_str(), a.email.as_str()));
        crate::domain_icon::load_for_accounts(accounts, self.mailbox.core.as_ref(), cx);
    }

    /// `rememberSnoozeChoice`: highlighted first the next time the snooze choices open, in
    /// this run and the next ones (saved in the background).
    pub(crate) fn remember_snooze(&mut self, id: crate::snooze::SnoozeId, cx: &mut Context<Self>) {
        self.last_snooze = Some(id);
        if let Some(core) = &self.mailbox.core {
            core.save_ui_value(LAST_SNOOZE_KEY, id.as_str());
        }
    }

    fn theme(&self) -> &'static Theme {
        if self.theme_choice.is_dark(self.system_dark) { &DARK } else { &LIGHT }
    }

    /// The conversations the list shows: what it has read of its scope (app/list.rs).
    fn visible_threads(&self) -> Vec<usize> {
        (0..self.mailbox.threads.len()).collect()
    }

    fn select_thread(&mut self, id: &str) {
        // `perfMark("waft:thread-open")` (crates/mail-html/src/perf.rs, off unless WAFT_PERF).
        waftmail_mail_html::perf::mark("waft:thread-open");
        self.selected = Some(id.to_owned());
        self.note_selected(id);
        // Opening a conversation marks it read (settings.markReadOnOpen, on by default) once
        // it has been read for the reader, in the database too, without a toast
        // (app/detail.rs `mark_opened`).
        self.detail.mark_on_open = self.settings.values.mark_read_on_open.then(|| id.to_owned());
        self.load_thread();
        // MessageList follows the selection into view.
        self.reveal_selected();
    }

    fn selected_thread(&self) -> Option<&Thread> {
        self.selected.as_ref().and_then(|id| self.mailbox.thread(id))
    }

    /// J / K: the next or previous conversation (`threads[cur ± 1]`). Near the end of what
    /// is loaded, the next page is read, as the list scrolling there does.
    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.mailbox.threads.len();
        if n == 0 {
            return;
        }
        let current = self.selected.as_ref().and_then(|id| self.mailbox.threads.iter().position(|t| &t.id == id));
        let next = match current {
            Some(p) => (p as isize + delta).clamp(0, n as isize - 1) as usize,
            None => 0,
        };
        let id = self.mailbox.threads[next].id.clone();
        // Scrolled into view as every selection is (`reveal_selected`).
        self.select_thread(&id);
        if next + 6 >= n && self.list.has_more {
            self.load_more(cx);
        }
        cx.notify();
    }

    /// `mutateThreads`: applies an action to conversations and, when the open one leaves the
    /// list, opens the one that takes its place (or the last one).
    fn mutate(&mut self, ids: Vec<String>, action: ThreadAction, window: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        // In 逐封处理, archiving or snoozing its card is `stepFlow` (app/flow.rs).
        if self.flow_step(&ids, action, cx) {
            return;
        }
        if action == ThreadAction::Spam {
            return self.run_menu_action(MenuAction::ConfirmSpam(ids), window, cx);
        }
        if action == ThreadAction::Trash {
            // In Drafts, deleting removes the drafts and leaves the mail they answer where it
            // is; anything else goes to the Trash. Either asks first with 删除前确认 on.
            let discarding = self.discards_drafts(&ids);
            if self.confirm_before_trash() {
                let lang = self.lang;
                let rows = vec![(lang.t("会话"), ids.len().to_string())];
                let state = if discarding {
                    ConfirmState {
                        title: lang.t("舍弃草稿？"),
                        reason: lang.t("只删除草稿，会话里的其他邮件不受影响。"),
                        rows,
                        cancel: lang.t("取消"),
                        accept: lang.t("舍弃草稿"),
                        on_accept: MenuAction::DiscardThreads(ids),
                        focused: 0,
                        keyboard: false,
                        focus: cx.focus_handle(),
                    }
                } else {
                    ConfirmState {
                        title: lang.t("移至废纸篓？"),
                        reason: lang.t("所选会话可在废纸篓中找回。"),
                        rows,
                        cancel: lang.t("取消"),
                        accept: lang.t("移至废纸篓"),
                        on_accept: MenuAction::Apply(ids, ThreadAction::Trash),
                        focused: 0,
                        keyboard: false,
                        focus: cx.focus_handle(),
                    }
                };
                return self.ask(state, window, cx);
            }
            if discarding {
                return self.discard_threads(ids, cx);
            }
        }
        self.apply(ids, action, cx);
    }

    /// `discardsDrafts`: in Drafts, when every one of these conversations holds a draft.
    /// Mail without one that is open there (from a search, say) is deleted as usual.
    pub(super) fn discards_drafts(&self, ids: &[String]) -> bool {
        let holds: Vec<bool> =
            ids.iter().map(|id| self.mailbox.thread(id).is_some_and(|t| t.is_draft)).collect();
        crate::model::discards_drafts(self.folder, &holds)
    }

    /// 删除前确认 (`confirmBeforeTrash`), as stored when the window opened or as changed in
    /// Settings since. Off (the app's default) without the mail database.
    fn confirm_before_trash(&self) -> bool {
        self.settings.values.confirm_before_trash
    }

    /// After `ids` left the list that read `before`: if the open conversation was one of
    /// them, the one that takes its place opens (or the last one, or none). As in
    /// `mutateThreads` it only shows it: being opened this way doesn't mark it read.
    pub(super) fn reselect_after_removal(&mut self, before: &[String], current: Option<String>, ids: &[String]) {
        let Some(cur) = current.filter(|c| ids.contains(c)) else {
            return;
        };
        let idx = before.iter().position(|id| *id == cur).unwrap_or(0);
        let remaining: Vec<&String> = before.iter().filter(|id| !ids.contains(id)).collect();
        match remaining.get(idx.min(remaining.len().saturating_sub(1))) {
            Some(id) => {
                self.selected = Some((*id).clone());
                self.load_thread();
                self.reveal_selected();
            }
            None => {
                self.selected = None;
                self.reader.thread = None;
            }
        }
    }

    /// The ids of the conversations the list shows, in order.
    pub(super) fn visible_ids(&self) -> Vec<String> {
        self.visible_threads().iter().map(|&i| self.mailbox.threads[i].id.clone()).collect()
    }

    /// The action, then the toast that says what happened, with 撤销 where it can be undone.
    fn apply(&mut self, ids: Vec<String>, action: ThreadAction, cx: &mut Context<Self>) {
        use waftmail_core::ThreadChange;
        let queued = match action {
            ThreadAction::Trash => Some(ThreadChange::Trash),
            ThreadAction::Archive => Some(ThreadChange::Archive),
            ThreadAction::Spam => Some(ThreadChange::Spam),
            _ => None,
        };
        let mut report = waftmail_core::RestoreReport::default();
        let undo = if let Some(change) = queued.filter(|_| self.can_queue_move()) {
            let Some(token) = self.queue_move(&ids, change, self.removes_from_list(action), cx) else { return };
            (action != ThreadAction::Spam).then_some(MenuAction::CancelMoves(vec![token]))
        } else {
            let Some(result) = self.apply_reporting(ids.clone(), action, cx) else { return };
            report = result;
            action.undo().map(|undo| MenuAction::Undo(ids, undo))
        };
        let lang = self.lang;
        let title = match action {
            ThreadAction::Snooze(until) => {
                let when = chrono::Local.timestamp_millis_opt(until).single().map(|d| crate::snooze::medium_datetime(d, lang));
                match when {
                    Some(when) => lang.tf("将于 {0} 回到收件箱", &[&when]),
                    None => lang.t("已设稍后提醒"),
                }
            }
            _ => self.restore_title(&report).unwrap_or_else(|| lang.t(action.toast_label())),
        };
        let undo = undo.map(|action| (lang.t("撤销"), action));
        self.toast(toast::ToastKind::Success, title, undo, cx);
    }

    fn restore_title(&self, report: &waftmail_core::RestoreReport) -> Option<String> {
        let mut lines = Vec::new();
        for (keys, text) in [
            (&report.restored, "已恢复原位置「{0}」"),
            (&report.fallback, "无法确定邮件原位置，已移至「{0}」"),
        ] {
            let mut names: Vec<_> = keys.iter().map(|key| {
                if let Some((_, label, _)) = SYSTEM_FOLDERS.iter().find(|(role, ..)| *role == key) {
                    return self.lang.t(label);
                }
                self.mailbox.folders.iter().find(|f| f.id == *key).map(|f| {
                    let gmail = self.mailbox.account(&f.account_id).is_some_and(|a| a.gmail_labels);
                    crate::move_targets::folder_segments(f, gmail).join(" › ")
                }).unwrap_or_else(|| self.lang.t("文件夹"))
            }).collect();
            if !names.is_empty() {
                names.sort();
                names.dedup();
                let separator = if self.lang.is_cjk() { "、" } else { ", " };
                lines.push(self.lang.tf(text, &[&names.join(separator)]));
            }
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// The action without a toast of its own; false (with an error toast) when it failed.
    fn apply_quietly(&mut self, ids: Vec<String>, action: ThreadAction, cx: &mut Context<Self>) -> bool {
        self.apply_reporting(ids, action, cx).is_some()
    }

    fn apply_reporting(&mut self, ids: Vec<String>, action: ThreadAction, cx: &mut Context<Self>) -> Option<waftmail_core::RestoreReport> {
        // `mutateThreads` clears the ticked conversations as it applies (`resetRange`).
        self.clear_selection();
        let before = self.visible_ids();
        let current = self.selected.clone();
        let removing = self.removes_from_list(action);
        let result = self.mailbox.apply_with_report(&ids, action, self.folder);
        let report = result.map_err(|e| {
            let title = self.lang.tf("操作未完成：{0}", &[&e]);
            self.toast(toast::ToastKind::Error, title, None, cx);
        }).ok()?;
        self.list_changed(&ids, removing, &before, current, cx);
        cx.notify();
        Some(report)
    }

    /// The conversations an action from the keyboard or toolbar applies to (`targetIds`): the
    /// ticked ones, else the open one (app/multiselect.rs).
    fn targets(&self) -> Vec<String> {
        self.selection_or_open()
    }

    fn archive_action(&self, ids: &[String]) -> ThreadAction {
        let archived = !ids.is_empty() && ids.iter().all(|id| self.mailbox.thread(id).is_some_and(|t| t.archived));
        ThreadAction::archive_for(self.folder, archived)
    }

    fn archive_targets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.targets();
        let action = self.archive_action(&ids);
        self.mutate(ids, action, window, cx);
    }

    fn all_in_trash(&self, ids: &[String]) -> bool {
        !ids.is_empty() && ids.iter().all(|id| self.mailbox.thread(id).is_some_and(|thread| thread.folder == "trash"))
    }

    fn purge_entry(&self, ids: Vec<String>) -> Entry {
        Entry::Item(Item {
            icon: Some(("trash2", self.theme().red)),
            label: self.lang.t("彻底舍弃"),
            hint: None,
            danger: true,
            action: MenuAction::ConfirmPurge(ids),
            submenu: None,
        })
    }

    fn confirm_purge(&mut self, ids: &[String], message: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.mailbox.core else { return };
        let lang = self.lang;
        let items = match core.trash_items(ids, message) {
            Ok(items) => items,
            Err(e) => return self.toast(toast::ToastKind::Error, lang.diagnostic(e.message()), None, cx),
        };
        let state = ConfirmState {
            title: lang.t("彻底舍弃？"),
            reason: lang.t(if items.iter().all(waftmail_core::TrashItem::is_local) {
                "所选邮件将从本机永久删除。此操作无法撤销。"
            } else {
                "所选邮件将被永久删除，服务器上的邮件也会一并删除。此操作无法撤销。"
            }),
            rows: vec![(lang.t("邮件"), items.len().to_string())],
            cancel: lang.t("取消"),
            accept: lang.t("彻底舍弃"),
            on_accept: MenuAction::Purge(items),
            focused: 0,
            keyboard: false,
            focus: cx.focus_handle(),
        };
        self.ask(state, window, cx);
    }

    fn purge_confirmed(&mut self, items: Vec<waftmail_core::TrashItem>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = &self.mailbox.core else { return };
        let task = core.purge_trash(items);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.own_window && result.is_ok() {
                    window.remove_window();
                    return;
                }
                app.refresh_all(None, cx);
                match result {
                    Ok(()) => app.toast(toast::ToastKind::Success, app.lang.t("已彻底舍弃"), None, cx),
                    Err(e) => app.toast(toast::ToastKind::Error, app.lang.diagnostic(e.message()), None, cx),
                }
            });
        }).detach();
    }

    fn toggle_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.targets();
        let unread = ids.first().and_then(|id| self.mailbox.thread(id)).is_some_and(|t| t.unread);
        self.mutate(ids, if unread { ThreadAction::Read } else { ThreadAction::Unread }, window, cx);
    }

    fn toggle_star(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.targets();
        let starred = ids.first().and_then(|id| self.mailbox.thread(id)).is_some_and(|t| t.starred);
        self.mutate(ids, if starred { ThreadAction::Unstar } else { ThreadAction::Star }, window, cx);
    }

    fn snooze_entries(&self, ids: &[String]) -> Vec<Entry> {
        let lang = self.lang;
        let t = self.theme();
        let mut entries: Vec<Entry> = snooze_choices(self.now_ms(), lang)
            .into_iter()
            .map(|c| {
                Entry::item(c.id.icon(), t.amber, c.label, Some(Hint::Detail(c.hint)), MenuAction::Thread(ids.to_vec(), ThreadAction::Snooze(c.until_ms)))
            })
            .collect();
        entries.push(Entry::item("clock", t.amber, lang.t("自定义提醒时间"), None, MenuAction::CustomSnooze(ids.to_vec())));
        entries
    }

    /// The row menu (`ThreadMenuItems`).
    fn thread_menu_entries(&self, ids: Vec<String>) -> Vec<Entry> {
        let lang = self.lang;
        let t = self.theme();
        let members: Vec<&Thread> = ids.iter().filter_map(|id| self.mailbox.thread(id)).collect();
        let any_unread = members.iter().any(|x| x.unread);
        let all_starred = !members.is_empty() && members.iter().all(|x| x.starred);
        let all_trash = self.all_in_trash(&ids);
        let mut entries = Vec::new();
        if ids.len() > 1 {
            entries.push(Entry::Label(lang.tf("已选 {0} 个会话", &[&ids.len().to_string()])));
        } else {
            entries.push(Entry::item("reply", t.ink_2, lang.t("回复邮件"), None, composing::ComposeAction::reply(&ids)));
            // The same as a double click on the row (app/reader_window.rs).
            if let Some(id) = ids.first().filter(|_| !self.own_window) {
                entries.push(Entry::item("external-link", t.ink_2, lang.t("在新窗口打开"), None, MenuAction::OpenInWindow(id.clone())));
            }
        }
        let archive = self.archive_action(&ids);
        entries.push(Entry::item("archive", t.ink_2, lang.t(archive.archive_label()), Some(Hint::Key("E".into())), MenuAction::Thread(ids.clone(), archive)));
        entries.push(Entry::item(
            "mail-open",
            t.ink_2,
            lang.t(if any_unread { "标为已读" } else { "标为未读" }),
            Some(Hint::Key("U".into())),
            MenuAction::Thread(ids.clone(), if any_unread { ThreadAction::Read } else { ThreadAction::Unread }),
        ));
        entries.push(Entry::item(
            "star",
            t.amber,
            lang.t(if all_starred { "取消星标" } else { "添加星标" }),
            Some(Hint::Key("S".into())),
            MenuAction::Thread(ids.clone(), if all_starred { ThreadAction::Unstar } else { ThreadAction::Star }),
        ));
        entries.push(Entry::Item(Item {
            icon: Some(("clock", t.amber)),
            label: lang.t("稍后提醒"),
            hint: Some(Hint::Key("L".into())),
            danger: false,
            action: MenuAction::Pending("snooze"),
            submenu: Some(self.snooze_entries(&ids)),
        }));
        // 分类: 待回复 and the categories, while the inbox offers them (app/triage.rs).
        entries.extend(self.triage_submenu(&ids));
        entries.push(Entry::item("folder-input", t.ink_2, lang.t("移到文件夹…"), Some(Hint::Key("V".into())), MenuAction::OpenMovePicker(ids.clone())));
        entries.push(Entry::Separator);
        entries.push(if self.folder == "spam" {
            Entry::item("ban", t.ink_2, lang.t("不是垃圾邮件"), None, MenuAction::Thread(ids.clone(), ThreadAction::NotSpam))
        } else {
            Entry::item("alert-octagon", t.amber, lang.t("移入垃圾邮件"), None, MenuAction::ConfirmSpam(ids.clone()))
        });
        if all_trash {
            entries.push(Entry::item("rotate-ccw", t.ink_2, lang.t("恢复"), None, MenuAction::Thread(ids.clone(), ThreadAction::Restore)));
            entries.push(self.purge_entry(ids));
        } else {
            // `deleteEntry`: in Drafts it discards the drafts only, and says so.
            let label = if self.discards_drafts(&ids) { "舍弃草稿" } else { "移至废纸篓" };
            entries.push(Entry::Item(Item {
                icon: Some(("trash2", t.red)),
                label: lang.t(label),
                hint: Some(Hint::Key(batch_bar::DELETE_KEY.into())),
                danger: true,
                action: MenuAction::Thread(ids, ThreadAction::Trash),
                submenu: None,
            }));
        }
        entries
    }

    fn run_menu_action(&mut self, action: MenuAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            MenuAction::OpenLink(hit) => self.activate_link(hit, window, cx),
            MenuAction::OpenUrl(url) => reader::export::open_url(&url, cx),
            MenuAction::CopyLink(href) => self.copy_link(href, cx),
            MenuAction::RevealFile(path) => cx.reveal_path(&path),
            MenuAction::Thread(ids, a) => self.mutate(ids, a, window, cx),
            MenuAction::CustomSnooze(ids) => self.open_custom_snooze(ids, window, cx),
            MenuAction::Move(ids, destination) => {
                self.move_threads(ids, destination, cx);
            }
            MenuAction::OpenMovePicker(ids) => self.open_move_picker(ids, window, cx),
            MenuAction::UndoMove(trips) => self.undo_move(trips, cx),
            MenuAction::CancelMoves(tokens) => self.cancel_moves(tokens, cx),
            MenuAction::Apply(ids, a) => self.apply(ids, a, cx),
            MenuAction::Undo(ids, a) => {
                self.apply_quietly(ids, a, cx);
            }
            MenuAction::ConfirmSpam(ids) => {
                let lang = self.lang;
                let count: u32 = ids.iter().filter_map(|id| self.mailbox.thread(id)).map(|t| t.message_count).sum();
                let state = ConfirmState {
                    title: lang.t("将选中的会话移入垃圾邮件？"),
                    reason: lang.t("此操作会移动选中会话中的邮件。"),
                    rows: vec![(lang.t("会话"), ids.len().to_string()), (lang.t("邮件"), count.to_string())],
                    cancel: lang.t("返回邮件"),
                    accept: lang.t("移动会话"),
                    on_accept: MenuAction::Apply(ids, ThreadAction::Spam),
                    focused: 0,
                    keyboard: false,
                    focus: cx.focus_handle(),
                };
                self.ask(state, window, cx);
            }
            MenuAction::ConfirmPurge(ids) => self.confirm_purge(&ids, None, window, cx),
            MenuAction::Purge(items) => self.purge_confirmed(items, window, cx),
            MenuAction::DiscardThreads(ids) => self.discard_threads(ids, cx),
            MenuAction::Compose(action) => self.run_compose_action(action, window, cx),
            MenuAction::OpenInWindow(id) => self.open_in_window(&id, window, cx),
            MenuAction::Pending(what) => {
                // A test build says so rather than doing nothing.
                eprintln!("[waftmail-native] not available yet: {what}");
                let text = match self.lang {
                    crate::i18n::Lang::ZhCn => "原生版暂未接入这项功能".to_owned(),
                    _ => "Not available in the native client yet".to_owned(),
                };
                self.toast(toast::ToastKind::Info, text, None, cx);
            }
            MenuAction::ToggleDarken => self.toggle_darken(cx),
            MenuAction::Sidebar(action) => self.run_sidebar_action(action, window, cx),
            MenuAction::Mail(action) => self.run_mail_action(action, window, cx),
            MenuAction::MoveMailbox(list, id, down) => self.step_mailbox(list, &id, down, cx),
            MenuAction::OpenSettings(tab) => self.open_settings(Some(tab), window, cx),
            MenuAction::List(action) => self.run_list_action(action, cx),
            MenuAction::Security(action) => self.run_security_action(action, window, cx),
            MenuAction::Flow(action) => self.run_flow_action(action, window, cx),
            MenuAction::Tour(action) => self.run_tour_action(action, window, cx),
            MenuAction::Triage(action) => self.run_triage_action(action, cx),
            MenuAction::Todos(action) => self.run_todo_action(action, window, cx),
            MenuAction::AiReplyPrefs(before, restored) => self.undo_ai_reply_prefs(before, restored, cx),
            MenuAction::ReaderFile(action) => self.run_file_action(action, window, cx),
            MenuAction::CopyInfo(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let done = self.lang.t("已复制邮件主题与发件人信息");
                self.toast(toast::ToastKind::Success, done, None, cx);
            }
        }
    }

    /// The reader's 更多操作 menu below its ⋯ button: the button's bottom right corner is 16px
    /// in from the reader's right edge, 41.5px down (the 32px pill centred in the 51px bar).
    fn open_more_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_thread().is_none() {
            return;
        }
        let right = f32::from(window.viewport_size().width) - 16.;
        let entries = self.reader_menu_entries();
        self.open_reader_menu(gpui::point(px(right), px(41.5)), entries, window, cx);
    }

    /// ThreadReader.tsx's DropdownMenu, item for item, for the open conversation.
    fn reader_menu_entries(&self) -> Vec<Entry> {
        let Some(th) = self.selected_thread() else { return Vec::new() };
        let t = self.theme();
        let lang = self.lang;
        let id = th.id.clone();
        let ids = vec![id.clone()];
        let spam = th.folder == "spam";
        let trash = th.folder == "trash";
        let item = |icon: &'static str, label: &str, hint: Option<Hint>, action: MenuAction| {
            Entry::Item(Item { icon: Some((icon, t.ink)), label: lang.t(label), hint, danger: false, action, submenu: None })
        };
        let mut entries = vec![
            item("reply-all", "全部回复", None, MenuAction::Compose(composing::ComposeAction::Reply(id.clone(), crate::compose::ReplyMode::ReplyAll))),
            item("forward", "转发", Some(Hint::Key("F".into())), MenuAction::Compose(composing::ComposeAction::Reply(id.clone(), crate::compose::ReplyMode::Forward))),
        ];
        // `todoMessage`: offered outside Junk and Trash for a message from someone else (with AI
        // off it opens the AI settings, app/todos.rs).
        if let Some((account_id, message_id)) = self.todo_message() {
            entries.push(item("list-todo", "提取待办", None, MenuAction::Todos(todos::TodoAction::Extract { account_id, message_id })));
        }
        entries.push(Entry::Separator);
        // `moveOptions`, the recently used first, then the folder search (app/move_picker.rs).
        let moves = self.reader_move_entries(&id);
        entries.push(Entry::Item(Item {
            icon: Some(("folder-input", t.ink)),
            label: lang.t("移到"),
            hint: None,
            danger: false,
            action: MenuAction::OpenMovePicker(ids.clone()),
            submenu: Some(moves),
        }));
        entries.push(if th.unread {
            item("mail-open", "标为已读", Some(Hint::Key("U".into())), MenuAction::Thread(ids.clone(), ThreadAction::Read))
        } else {
            item("mail", "标为未读", Some(Hint::Key("U".into())), MenuAction::Thread(ids.clone(), ThreadAction::Unread))
        });
        entries.push(if spam {
            item("ban", "不是垃圾邮件", None, MenuAction::Thread(ids.clone(), ThreadAction::NotSpam))
        } else {
            item("ban", "移入垃圾邮件", None, MenuAction::Thread(ids.clone(), ThreadAction::Spam))
        });
        // `deleteEntry`: 恢复 in the Trash, 舍弃草稿 in Drafts, else 移至废纸篓 (in red).
        if trash {
            entries.push(item("rotate-ccw", "恢复", None, MenuAction::Thread(ids.clone(), ThreadAction::Restore)));
            entries.push(self.purge_entry(ids.clone()));
        } else {
            let label = if self.discards_drafts(&ids) { "舍弃草稿" } else { "移至废纸篓" };
            entries.push(Entry::Item(Item {
                icon: Some(("trash2", t.red)),
                label: lang.t(label),
                hint: None,
                danger: true,
                action: MenuAction::Thread(ids.clone(), ThreadAction::Trash),
                submenu: None,
            }));
        }
        entries.push(Entry::Separator);
        // app/reader/export.rs, on the newest message (`lastMessage`).
        use reader::export::FileAction;
        entries.push(item("file-down", "下载邮件正文 (.eml)", None, MenuAction::ReaderFile(FileAction::DownloadEml)));
        entries.push(item("file-code2", "查看导出正文", None, MenuAction::ReaderFile(FileAction::ViewSource)));
        entries.push(item("printer", "导出为 PDF / 打印", None, MenuAction::ReaderFile(FileAction::Print)));
        // `lastMessage.from`: the newest message's sender (the conversation's, in sample mode).
        // From the conversation the reader shows (or its copy in memory), not read again here.
        let newest = self
            .reader
            .thread
            .as_ref()
            .filter(|v| v.thread_id == id)
            .and_then(|v| v.cards.last().map(|c| &c.msg))
            .or_else(|| self.detail.cache.get(&id, spam).and_then(|d| d.messages.last()))
            .filter(|_| self.mailbox.core.is_some())
            .map(|m| (m.from.name.clone(), m.from.email.clone()));
        let (name, email) = newest.unwrap_or_else(|| (th.sender_name.clone(), th.sender_email.clone()));
        let sender = if name.is_empty() { email } else { format!("{name} <{email}>") };
        let info = lang.tf("{0}\n发件人: {1}", &[&th.subject, &sender]);
        entries.push(item("copy", "拷贝邮件信息", None, MenuAction::CopyInfo(info)));
        entries.push(Entry::Separator);
        entries.push(item(
            "sun-moon",
            "深色模式下调暗邮件",
            self.darken_messages.then_some(Hint::Check),
            MenuAction::ToggleDarken,
        ));
        // 退订 and 打开退订页面, when a message offers them (app/reader/export.rs).
        entries.extend(self.unsubscribe_menu_entries());
        entries
    }

    /// 深色模式下调暗邮件: switched, saved with the app's settings, and the open mail redrawn.
    fn toggle_darken(&mut self, cx: &mut Context<Self>) {
        // As the switch in Settings (`updateSettings`): saved onto what is stored, then applied.
        self.change_setting(settings::values::Change::DarkenMessages(!self.darken_messages), cx);
    }

    /// L: the snooze choices below the reader's snooze button (`SnoozePopover`).
    fn open_snooze_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // In 逐封处理, above its 稍后 button (app/flow.rs).
        if self.flow_snooze_menu(window, cx) {
            return;
        }
        // With conversations ticked, below the batch bar's clock (`scope: "selection"`).
        if !self.multi.selection.is_empty() {
            return self.open_batch_snooze(window, cx);
        }
        let ids = self.targets();
        if ids.is_empty() {
            return;
        }
        // The clock button's bottom right corner: after the 16px toolbar padding, the 32px
        // compose pill and the 8px gap, the triage pill's 0.5px edge and 2px padding, the 34px
        // archive segment and its 0.5px divider, then the 46.5px clock segment (9px padding,
        // 14.5px clock, 2px gap, 12px chevron), whose 31px are centred in the 51px above the
        // toolbar's 1px bottom border: from 10 to 41px.
        let right = self.reader_left() + 16. + 32. + 8. + 2.5 + 34. + 0.5 + 46.5;
        self.open_snooze_popover(gpui::point(px(right), px(41.)), &ids, window, cx);
    }

    /// Where the reader column starts.
    fn reader_left(&self) -> f32 {
        // Narrow, the reader is the only column (app/layout.rs).
        if self.narrow() { self.sidebar_width() } else { self.sidebar_width() + self.list_pane_width() }
    }

    fn now_ms(&self) -> i64 {
        self.mailbox.now_ms
    }

    fn copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        // Text selected in the window itself (a panel's answer) when that has focus.
        if let Some(text) = self.selected_window_text(window, cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return;
        }
        // The subject, or a name or address in the recipient details (reader/header_text.rs).
        if let Some(text) = self.reader.header.selected(window) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return;
        }
        if let Some(text) = self.selected_body_text(window) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    // ---------------------------------------------------------------- sidebar: app/sidebar.rs

    // ---------------------------------------------------------------- list

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.perf_list_frame();
        let t = self.theme();
        let lang = self.lang;
        let folder_label = self.list_heading();
        let count = self.mailbox.threads.len();
        // `items-baseline`, which gpui's layout can't do for text (app/list_view.rs).
        let count_drop = self.list.count_drop.get();
        let pad_x = layout::list_header_padding(self.list_pane_width());

        let header = div()
            .h(px(52.))
            .flex_none()
            .px(px(pad_x))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            // The header moves the window; its buttons keep their presses (app/columns.rs).
            .on_mouse_down(MouseButton::Left, columns::drag_window)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(22.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .letter_spacing(px(-0.02 * 15.))
                            .text_color(t.ink)
                            .truncate()
                            .child(folder_label),
                    )
                    .child(self.numbers.draw("list", count, |d| {
                        d.mt(px(count_drop)).text_size(px(11.)).line_height(px(16.5)).font_features(tabular_nums()).text_color(t.ink_3)
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(112.))
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    // 逐封处理 is a way of reading the Inbox: only there (not in a label).
                    .when(self.folder == "inbox" && self.open_label().is_none(), |d| {
                        d.child(
                            liquid_pill(t, t.list_bg)
                                .id("focus-mode")
                                // Its words from a 216px tool area, else a 32px circle (app/layout.rs).
                                .map(|d| if self.flow_button_text() { d.px(px(12.)).gap(px(6.)) } else { d.w(px(32.)).justify_center() })
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(t.ink_2)
                                .hover(|s| s.text_color(t.ink))
                                .child(icon("list-todo", 14., t.ink_2))
                                .when(self.flow_button_text(), |d| d.child(lang.t("逐封处理")))
                                // Where the tour's 逐封处理 step points (app/tour.rs).
                                .child(tour::anchor(&self.tour.anchors, "flow"))
                                // `tooltip={uiText("逐封处理")}`, with or without its words.
                                .tooltip(crate::compose::tooltip::tip(lang.t("逐封处理"), t, t.dark))
                                .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|app, _, _, cx| app.enter_flow(true, cx))),
                        )
                    })
                    .child(
                        liquid_pill(t, t.list_bg)
                            .px(px(2.))
                            // Its buttons keep their presses from the drag region.
                            .child(self.sync_button(cx).on_mouse_down(MouseButton::Left, columns::keep_press).children(mail::probe::probe("list-sync")))
                            .child(seg_divider(t))
                            .child({
                                // 切换紧凑列表 / 切换卡片视图: flips the stored `listDensity`.
                                let compact = self.settings.values.list_density == "list";
                                seg(t, "density", icon(if compact { "rows3" } else { "layout-list" }, 14., t.ink_2))
                                    .w(px(32.))
                                    .px(px(0.))
                                    .tooltip(crate::compose::tooltip::tip(lang.t(if compact { "切换卡片视图" } else { "切换紧凑列表" }), t, t.dark))
                                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                    .on_mouse_down(MouseButton::Left, columns::keep_press)
                                    .children(mail::probe::probe("list-density"))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        let next = if compact { "card" } else { "list" };
                                        app.change_setting(settings::values::Change::ListDensity(next.into()), cx)
                                    }))
                            }),
                    ),
            );

        // 全部 clears the filters; 未读 and 有附件 each turn on and off (`toggleFilterUnread`,
        // `toggleFilterAttachment`), in the accent colours while on.
        let (unread, attachment) = (self.list.only_unread, self.list.has_attachment);
        let chip = |id: &'static str, label: String, active: bool, accent: bool, next: (bool, bool), cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .min_h(px(24.))
                .px(px(10.))
                .rounded(px(9999.))
                .text_size(px(11.))
                .line_height(px(16.5))
                .font_weight(FontWeight::MEDIUM)
                .when(active && accent, |d| d.bg(t.accent_soft).text_color(t.accent_text))
                .when(active && !accent, |d| d.bg(t.wash_strong).text_color(t.ink))
                .when(!active, |d| d.text_color(t.ink_3).hover(|s| s.bg(t.wash).text_color(t.ink_2)))
                .child(label)
                // 全部 is `clearFilters`, which lifts a decision-model filter too (app/triage.rs).
                .on_click(cx.listener(move |app, _, _, cx| if id == "chip-all" { app.clear_filters(cx) } else { app.set_filters(next.0, next.1, cx) }))
        };
        let filters = div()
            .flex_none()
            .px(px(12.))
            .pb(px(8.))
            .border_b_w(1.)
            .border_color(t.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(chip("chip-all", lang.t("全部"), !self.filters_active(), false, (false, false), cx))
                    .child(chip("chip-unread", lang.t("未读"), unread, true, (!unread, attachment), cx))
                    .child(chip("chip-attachments", lang.t("有附件"), attachment, true, (unread, !attachment), cx))
                    // 待回复 and 分类▾ (TriageChips, app/triage.rs).
                    .children(self.triage_chips(cx))
                    // 全部已读 (app/list_view.rs).
                    .children(self.mark_all_read_button(cx)),
            )
            // 已选 N and its actions (app/batch_bar.rs).
            .children(self.batch_bar(cx));

        let entity = cx.entity().downgrade();
        let rows = list(self.list_state.clone(), move |ix, _window, cx| {
            entity
                .upgrade()
                .map(|app| app.update(cx, |app, cx| app.render_row(ix, cx)))
                .unwrap_or_else(|| div().into_any_element())
        })
        .size_full()
        .pl(px(8.))
        .pr(px(8.) + gutter_px(&Source::List(&self.list_state)))
        .py(px(6.));
        let list_pane = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows)
            .children(scrollbar(t, Source::List(&self.list_state), 0.));

        div()
            // The strip under an empty list lies over its foot (`absolute inset-x-0 bottom-0`).
            .relative()
            .w(px(self.list_pane_width()))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_w(1.)
            .border_color(t.border)
            .bg(t.list_bg)
            .child(header)
            .child(filters)
            .children(self.list_otp(cx))
            .children(self.list_area(list_pane, cx))
            .children(self.sync_strip(cx))
    }

    fn render_row(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let Some(row) = self.rows.get(ix).cloned() else { return div().into_any_element() };
        // The end of the list in view reads the next page (app/list.rs).
        self.row_drawn(ix, cx);
        match row {
            Row::More => self.render_more_row(cx),
            Row::Group(label) => div()
                .h(px(26.))
                .flex()
                .items_center()
                .px(px(12.))
                .text_size(px(10.5))
                .line_height(px(15.75))
                .font_weight(FontWeight::SEMIBOLD)
                // `tracking-wide`: 0.025em.
                .letter_spacing(px(0.025 * 10.5))
                .text_color(t.ink_3)
                .child(label)
                .into_any_element(),
            Row::Thread(i) => {
                let Some(th) = self.mailbox.threads.get(i) else { return div().into_any_element() };
                let compact = self.settings.values.list_density == "list";
                let selected = self.selected.as_deref() == Some(th.id.as_str());
                let next_selected = match self.rows.get(ix + 1) {
                    Some(Row::Thread(j)) => self.mailbox.threads.get(*j).is_some_and(|n| self.selected.as_deref() == Some(n.id.as_str())),
                    _ => false,
                };
                let next_is_thread = matches!(self.rows.get(ix + 1), Some(Row::Thread(_)));
                let divider = !selected && !next_selected && next_is_thread;
                let id = th.id.clone();
                // 待回复 while the inbox offers it, springing in and out as it changes (app/triage.rs).
                let mut reply_badge = self.reply_badge(&format!("row:{}", th.id), self.reply_badges() && th.needs_reply, cx);
                let sender_color = if th.unread { t.ink } else { Theme::alpha(t.ink, 0.85) };
                // The pointer over the row, eased (app/list/row_hover.rs): star, clip and time fade
                // out as the action pill fades in (group-hover:opacity-0).
                let hover = self.row_hover(&th.id, std::time::Instant::now());
                let mut right = div().flex().items_center().gap(px(4.)).flex_none().opacity(1. - hover.meta);
                if th.starred {
                    right = right.child(icon("star-fill", 12., t.amber));
                }
                if th.attachments {
                    right = right.child(icon("paperclip", 12., t.ink_3));
                }
                right = right.child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(t.ink_3)
                        .font_features(tabular_nums())
                        .child(list_time(th.date_ms, self.mailbox.now_ms, lang)),
                );
                let in_trash = th.folder == "trash";
                let unread = th.unread;
                let pill_button = |name: &'static str, icon_name: &'static str, color: Rgba, hover: Rgba, action: ThreadAction, id: String| {
                    div()
                        .id(name)
                        .p(px(4.))
                        .rounded(px(4.))
                        .hover(move |s| s.bg(hover))
                        .child(icon(icon_name, 14., color))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |app, _, window, cx| {
                            cx.stop_propagation();
                            app.mutate(vec![id.clone()], action, window, cx);
                        }))
                };
                // The row's quick actions (MessageList L423-463): archive, read/unread, delete
                // (or restore in the Trash), shown while the pointer is over the row.
                let pill = div()
                    .absolute()
                    .right(px(4. + 4. * hover.pill))
                    .top(px(6.))
                    .opacity(hover.pill)
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .px(px(4.))
                    .py(px(2.))
                    .shadow(shadows(&t.shadow_sm))
                    .child(pill_button("pill-archive", "archive", t.ink_2, t.wash, ThreadAction::archive_for(self.folder, th.archived), th.id.clone()))
                    .child(pill_button(
                        "pill-read",
                        "mail-open",
                        t.ink_2,
                        t.wash,
                        if unread { ThreadAction::Read } else { ThreadAction::Unread },
                        th.id.clone(),
                    ))
                    .child(if in_trash {
                        pill_button("pill-restore", "rotate-ccw", t.ink_2, t.wash, ThreadAction::Restore, th.id.clone())
                    } else {
                        pill_button("pill-trash", "trash2", t.red, gpui::rgba(0xe5484d1f).into(), ThreadAction::Trash, th.id.clone())
                    });
                let menu_id = th.id.clone();
                let ctrl_menu_id = th.id.clone();
                let press_id = th.id.clone();
                let hover_id = th.id.clone();
                let now = std::time::Instant::now();
                let card = div()
                    .id(SharedString::from(format!("row-{}", th.id)))
                    .group("row")
                    // The pointer alone, as CSS `:hover`; unlike gpui's own hover, a key press does
                    // not end it (app/list/row_hover.rs).
                    .on_hover(cx.listener(move |app, hovered: &bool, _, cx| app.note_row_hover(&hover_id, *hovered, cx)))
                    .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
                    .relative()
                    .h_full()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .rounded(px(10.))
                    .pl(px(6.))
                    .pr(px(10.))
                    .py(px(8.))
                    // Open, ticked or hovered, and the focus ring (app/multiselect.rs).
                    .map(|d| self.row_surface(d, th, selected, now))
                    .child(
                        div()
                            .w(px(10.))
                            .flex_none()
                            .flex()
                            .justify_center()
                            .pt(px(9.))
                            .when(th.unread, |d| d.child(div().size(px(6.)).rounded(px(9999.)).bg(t.accent))),
                    )
                    // The avatar ticks the row (app/multiselect.rs).
                    .child(self.row_avatar(th, now, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(13.))
                                                    .line_height(px(19.5))
                                                    .font_weight(if th.unread { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                                    .text_color(sender_color)
                                                    .child(th.sender_name.clone()),
                                            )
                                            // The conversation holds a message to verify or a dangerous one (app/security.rs).
                                            .children(security::view::row_shield(t, th.security_risk.as_deref()))
                                            // 已回复 (`isAnswered`): lucide Reply, `size-3.5` in ink-3.
                                            .when(th.answered, |d| d.child(self.answered_mark()))
                                            .when(th.message_count > 1, |d| {
                                                d.child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .line_height(px(15.75))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(t.ink_3)
                                                        .font_features(tabular_nums())
                                                        .child(th.message_count.to_string()),
                                                )
                                            }),
                                    )
                                    .child(right),
                            )
                            // 列表密度 紧凑单行 (`listDensity: "list"`): subject — snippet on one line,
                            // after the 待回复 badge (`mr-1.5`) when there is one (app/triage.rs).
                            .when(compact, |d| match reply_badge.take() {
                                None => d.child(settings::compact_row_line(t, &th.subject, &th.snippet)),
                                Some(badge) => d.child(
                                    div()
                                        .flex()
                                        .min_w_0()
                                        .items_center()
                                        .child(div().flex_none().mt(px(2.)).mr(px(6.)).child(badge))
                                        .child(div().flex_1().min_w_0().child(settings::compact_row_line(t, &th.subject, &th.snippet))),
                                ),
                            })
                            .when(!compact, |d| {
                                d.child(
                                    // `mt-0.5 flex min-w-0 items-center gap-1.5`: the badge, then the subject.
                                    div().mt(px(2.)).flex().min_w_0().items_center().gap(px(6.)).children(reply_badge.take()).child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.5))
                                            .line_height(px(18.75))
                                            .font_weight(if th.unread { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                            .text_color(if th.unread { t.ink } else { t.ink_2 })
                                            .child(if th.subject.is_empty() { lang.t("(无主题)") } else { th.subject.clone() }),
                                    ),
                                )
                                .child(
                                    div()
                                        .mt(px(2.))
                                        .truncate()
                                        .text_size(px(11.5))
                                        .line_height(px(15.8125))
                                        .text_color(t.ink_3)
                                        .child(th.snippet.clone()),
                                )
                            }),
                    )
                    .when(divider, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(48.))
                                .right(px(12.))
                                .h(px(0.5))
                                .bg(t.border_subtle)
                                .opacity(1. - hover.divider),
                        )
                    })
                    .child(pill)
                    .on_mouse_down(MouseButton::Right, cx.listener(move |app, e: &gpui::MouseDownEvent, window, cx| {
                        // The whole selection when the row is ticked.
                        let entries = app.thread_menu_entries(app.row_targets(&menu_id));
                        app.open_context_menu(e.position, entries, window, cx);
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |app, e: &gpui::MouseDownEvent, window, cx| {
                        // Control-click is a right click on the Mac (elsewhere Ctrl-click ticks).
                        if e.modifiers.control && cfg!(target_os = "macos") {
                            cx.stop_propagation();
                            let entries = app.thread_menu_entries(app.row_targets(&ctrl_menu_id));
                            app.open_context_menu(e.position, entries, window, cx);
                        } else {
                            // The row takes the keyboard focus (app/multiselect.rs).
                            app.press_row(&press_id, window, cx);
                            // It may become a drag onto the sidebar (app/sidebar.rs).
                            app.press_thread(&press_id, e, cx);
                        }
                    }))
                    .on_click(cx.listener(move |app, e: &gpui::ClickEvent, window, cx| {
                        if (e.modifiers().control && cfg!(target_os = "macos")) || app.drag_just_ended() {
                            return;
                        }
                        // A double click opens the conversation in a window of its own, as it
                        // does in Outlook (app/reader_window.rs). Its first click opened it here.
                        if reader_window::opens_own_window(e.click_count(), e.modifiers()) {
                            return app.open_in_window(&id, window, cx);
                        }
                        // Shift picks a range, ⌘ (Ctrl) ticks, else it opens (app/multiselect.rs).
                        app.click_row(&id, e.modifiers(), cx);
                    }));
                // `py-[1.5px] overflow-hidden`: the focus ring shows above and below the card only.
                div().h(px(if compact { 54. } else { 84. })).py(px(1.5)).overflow_hidden().child(card).into_any_element()
            }
        }
    }

    // ---------------------------------------------------------------- reader

    fn render_reader(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let lang = self.lang;
        // The toolbar sits in the window's drag region: its buttons keep the press to themselves.
        let press = |_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App| cx.stop_propagation();
        let starred = self.selected_thread().is_some_and(|t| t.starred);
        let translated = self.translation_target().is_some();
        let targets = self.targets();
        let in_trash = self.all_in_trash(&targets);
        let remove_label = if in_trash { "恢复" } else if self.discards_drafts(&targets) { "舍弃草稿" } else { "移至废纸篓" };
        let remove_key = (!in_trash).then_some(batch_bar::DELETE_KEY);
        // `waftmail-glass border-b` once the reader has scrolled more than 16px.
        let scrolled = self.selected.is_some() && f32::from(self.reader_scroll.offset().y) < -16.;
        let toolbar = div()
            .h(px(52.))
            .flex_none()
            .px(px(16.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .border_b_w(1.)
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count >= 2 { window.titlebar_double_click() } else { window.start_window_move() }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    // 返回列表 in the narrow layout (app/layout.rs).
                    .children(self.back_button(t, _cx))
                    .child(
                        icon_pill(t, t.paper, "compose", "square-pen")
                            .tooltip(batch_bar::key_tip(lang.t("写邮件"), Some("C"), t))
                            .tooltip_show_delay(crate::compose::tooltip::DELAY)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(_cx.listener(|app, _, window, cx| app.run_compose_action(composing::ComposeAction::New, window, cx))),
                    )
                    .child(
                        liquid_pill(t, t.paper)
                            .px(px(2.))
                            .child(
                                seg(t, "archive", icon("archive", 15., t.ink_2))
                                    .tooltip(batch_bar::key_tip(lang.t(self.archive_action(&targets).archive_label()), Some("E"), t))
                                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                    .on_mouse_down(MouseButton::Left, press)
                                    .on_click(_cx.listener(|app, _, window, cx| app.archive_targets(window, cx))),
                            )
                            .child(seg_divider(t))
                            .child(
                                seg(t, "snooze", div().flex().items_center().gap(px(2.)).child(icon("clock", 14.5, t.ink_2)).child(icon("chevron-down", 12., Theme::alpha(t.ink_2, 0.6))))
                                    .tooltip(batch_bar::key_tip(lang.t("稍后处理"), Some("L"), t))
                                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                    .on_mouse_down(MouseButton::Left, press)
                                    .on_click(_cx.listener(|app, _, window, cx| app.open_snooze_menu(window, cx))),
                            )
                            .child(seg_divider(t))
                            // In Trash the button restores (`deleteEntry`), as ⌫ does there.
                            .child(
                                seg(t, "trash", icon(if in_trash { "rotate-ccw" } else { "trash2" }, 15., t.ink_2))
                                    .tooltip(batch_bar::key_tip(lang.t(remove_label), remove_key, t))
                                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                    .on_mouse_down(MouseButton::Left, press)
                                    .on_click(_cx.listener(move |app, _, window, cx| {
                                        let action = if in_trash { ThreadAction::Restore } else { ThreadAction::Trash };
                                        app.mutate(app.targets(), action, window, cx)
                                    })),
                            )
                            .when(in_trash, |d| {
                                d.child(seg_divider(t)).child(
                                    seg(t, "purge", icon("trash2", 15., t.red))
                                        .tooltip(batch_bar::key_tip(lang.t("彻底舍弃"), None, t))
                                        .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                        .on_mouse_down(MouseButton::Left, press)
                                        .on_click(_cx.listener(|app, _, window, cx| app.confirm_purge(&app.targets(), None, window, cx))),
                                )
                            }),
                    )
                    // 搜索 and ⌘K as the reader's width allows (app/layout.rs).
                    .child(self.search_pill(t, _cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_none()
                    .child(
                        liquid_pill(t, t.paper)
                            .px(px(4.))
                            .gap(px(2.))
                            .child(
                                seg(t, "reply", icon("reply", 15., t.ink_2))
                                    .w(px(34.))
                                    .px(px(0.))
                                    .tooltip(batch_bar::key_tip(lang.t("回复"), Some("R"), t))
                                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                    .on_click(_cx.listener(|app, _, window, cx| app.reply_to_selected(crate::compose::ReplyMode::Reply, window, cx))),
                            )
                            .child(
                                seg(t, "star", if starred { icon("star-fill", 15., t.amber) } else { icon("star", 15., t.ink_2) })
                                    .w(px(34.))
                                    .px(px(0.))
                                    .tooltip(batch_bar::key_tip(lang.t(if starred { "取消星标" } else { "星标" }), Some("S"), t))
                                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                    .on_mouse_down(MouseButton::Left, press)
                                    .on_click(_cx.listener(|app, _, window, cx| app.toggle_star(window, cx))),
                            )
                            .child(self.ai_reply_button(t, _cx))
                            .child(
                                seg(t, "translate", self.translate_toggle_icon(t))
                                    .w(px(34.))
                                    .px(px(0.))
                                    .tooltip(batch_bar::key_tip(lang.t(if translated { "显示原文" } else { "翻译邮件" }), Some("T"), t))
                                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                                    .on_mouse_down(MouseButton::Left, press)
                                    .on_click(_cx.listener(|app, _, window, cx| app.toggle_translate(window, cx))),
                            ),
                    )
                    .child(
                        icon_pill(t, t.paper, "more", "more-horizontal")
                            .tooltip(crate::compose::tooltip::tip(lang.t("更多操作"), t, t.dark))
                            .tooltip_show_delay(crate::compose::tooltip::DELAY)
                            .on_mouse_down(MouseButton::Left, press)
                            .on_click(_cx.listener(|app, _, window, cx| app.open_more_menu(window, cx))),
                    ),
            );

        // Nothing to show yet: the toolbar without a detail, and the skeleton (app/detail.rs).
        let waits = self.reader_waits();
        let toolbar = if self.own_window {
            // 回复, 全部回复 and 转发 only (app/reader_window.rs).
            self.own_window_toolbar(_cx)
        } else if waits || self.selected_thread().is_none() {
            self.bare_reader_toolbar(_cx)
        } else {
            toolbar
        };
        if !waits {
            self.reader_shown();
        }
        let content = match self.selected_thread() {
            _ if waits => self.reader_skeleton(),
            // The mail icon, 选择一封邮件开始阅读 and the keys (app/detail.rs).
            None => self.reader_empty_state(),
            Some(th) => self.render_thread(th, _cx),
        };

        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(t.paper)
            .overflow_hidden()
            // Paper, or glass once scrolled, fading between them (app/reader.rs).
            .child(self.toolbar_glass(toolbar, scrolled))
            .child(content)
            .when(self.selected.is_some(), |d| d.children(scrollbar(t, Source::Div(&self.reader_scroll), 52.)))
            // The find bar over the reader's top right (app/reader/find.rs).
            .children(self.find_bar_view(_cx))
    }
}

impl Render for WaftApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A window that fails to draw shows the app's error card instead (startup.rs,
        // `AppErrorBoundary`).
        let (lang, t) = (self.lang, self.theme());
        // The material belongs to this window, including a new one restored from the Dock.
        // System appearance follows AppKit automatically. A missing view uses the same
        // opaque base as --backdrop, so the sidebar never sits on bare transparency.
        #[cfg(target_os = "macos")]
        if !self.own_window && !self.backdrop && self.sidebar_appearance != Some(self.theme_choice) {
            self.backdrop = !crate::system::macos::sidebar_material(window, self.theme_choice);
            self.sidebar_appearance = Some(self.theme_choice);
        }
        // The title bar and frame in the theme's colours on Windows.
        crate::system::windows_appearance::apply(window, t.dark);
        crate::startup::guard_render(self, lang, t, window, cx, |app, window, cx| {
            // Locked, the window is the lock screen and nothing else: the mailbox is not
            // drawn, so no key, pointer or capture reaches it (app/lock.rs).
            if app.sync_lock(window, cx) {
                return app.render_lock_screen(window, cx);
            }
            // One conversation in a window of its own (app/reader_window.rs).
            if app.own_window {
                return app.render_own_window(window, cx);
            }
            app.render_window(window, cx).into_any_element()
        })
    }
}

impl WaftApp {
    fn render_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.detail.painted = true;
        // 更多操作 opened before the conversation's messages had come: 提取待办 joins it (app/todos.rs).
        self.offer_todo_in_open_menu();
        // 逐封处理's card is the reader's conversation while it shows (app/flow.rs).
        self.sync_flow(window, cx);
        // The welcome scene, then the mailbox asked for, then the tour (app/intro.rs, app/tour.rs).
        self.sync_first_run(window, cx);
        // The window's width (`setViewportWidth`) and the rows' focus ring (app/layout.rs,
        // app/multiselect.rs).
        self.note_viewport(window);
        self.note_row_focus(window);
        // Whether the subject's or a recipient's selection is the active one (reader/header_text.rs).
        self.reader.header.note(window);
        self.resume_automatic_paging();
        // The link Tab is on in a body, and its ring (app/link_focus.rs).
        self.note_link_focus(window);
        // Whether 全部已读 has room for its words, and where the title's count sits (app/list_view.rs).
        self.note_filter_widths(window);
        self.note_title_baseline(window);
        let now = std::time::Instant::now();
        self.prepare_list_otp(now, window);
        if self.multi.moving(now) || self.list.row_hover.moving(now) {
            window.request_animation_frame();
        }
        self.prepare_reader(cx);
        self.prepare_security(cx);
        // 待办事项's fields and list as the view comes and goes (app/todos.rs).
        self.prepare_todos(window, cx);
        // The mailboxes making room for the one dragged (app/mailbox_order.rs).
        self.follow_mailbox_drag(window);
        let t = self.theme();
        let menu = self.render_menu(window, cx);
        let text_menu = self.render_text_menu(window, cx);
        let ai_reply = self.render_ai_reply(window, cx);
        let confirm = self.render_confirm(window, cx);
        let custom_snooze = self.render_custom_snooze(window, cx);
        let settings = self.render_settings(window, cx);
        let add_account = self.render_add_account(window, cx);
        let palette = self.render_palette(window, cx);
        let move_picker = self.render_move_picker(window, cx);
        let sidebar_layers = self.render_sidebar_layers(window, cx);
        let first_run = self.render_first_run(window, cx);
        let update_notes = self.render_update_notes(window, cx);
        let security_modal = self.render_security_modal(window, cx);
        let reader_files = self.render_reader_files(window, cx);
        // A menu, dialog or layer over the window holds it when hidden (app/released.rs).
        released::note_layers(
            menu.is_some() || text_menu.is_some() || ai_reply.is_some() || confirm.is_some() || custom_snooze.is_some()
                || settings.is_some() || add_account.is_some() || palette.is_some() || move_picker.is_some()
                || !sidebar_layers.is_empty() || first_run.is_some() || update_notes.is_some() || security_modal.is_some()
                || !reader_files.is_empty(),
        );
        div()
            .relative()
            .size_full()
            .flex()
            .font_family(".SystemUIFont")
            .text_color(t.ink)
            .when(self.backdrop, |d| d.bg(t.backdrop))
            // None of the window's keys while an update installs (app/updater.rs).
            // Nor while the welcome scene or the tour covers it (app/tour.rs).
            .key_context(self.updater.key_context().or(self.first_run_key_context()).unwrap_or(self.mail_key_context()))
            .track_focus(&self.focus)
            // Escape ends a drag before anything else sees it.
            .capture_key_down(cx.listener(|app, e: &gpui::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && (app.cancel_drag(cx) || app.cancel_mailbox_drag(cx)) {
                    cx.stop_propagation();
                }
            }))
            // The welcome scene's and the tour's keys, before the mailbox sees them.
            .capture_key_down(cx.listener(|app, e: &gpui::KeyDownEvent, window, cx| {
                if app.first_run_key(e, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(|app, _: &reader::ToggleTranslate, window, cx| app.toggle_translate(window, cx)))
            // Find in the open mail (app/reader/find.rs).
            .on_action(cx.listener(|app, _: &reader::find::FindInMail, window, cx| app.open_find(window, cx)))
            .on_action(cx.listener(|app, _: &reader::find::FindNext, window, cx| app.find_step(true, window, cx)))
            .on_action(cx.listener(|app, _: &reader::find::FindPrevious, window, cx| app.find_step(false, window, cx)))
            .on_action(cx.listener(|app, _: &NextMail, _, cx| app.step(1, cx)))
            .on_action(cx.listener(|app, _: &PreviousMail, _, cx| app.step(-1, cx)))
            .on_action(cx.listener(|app, _: &ToggleSidebar, _, cx| app.toggle_sidebar(cx)))
            .on_action(cx.listener(|app, _: &Archive, window, cx| app.archive_targets(window, cx)))
            .on_action(cx.listener(|app, _: &Trash, window, cx| {
                // In the Trash it restores; with conversations ticked, when all are there.
                let ids = app.targets();
                let restore = app.all_in_trash(&ids);
                app.mutate(ids, if restore { ThreadAction::Restore } else { ThreadAction::Trash }, window, cx)
            }))
            .on_action(cx.listener(|app, _: &ToggleRead, window, cx| app.toggle_read(window, cx)))
            .on_action(cx.listener(|app, _: &ToggleStar, window, cx| app.toggle_star(window, cx)))
            .on_action(cx.listener(|app, _: &Snooze, window, cx| app.open_snooze_menu(window, cx)))
            .on_action(cx.listener(|app, _: &TogglePalette, window, cx| app.toggle_palette(window, cx)))
            .on_action(cx.listener(|app, _: &MoveTo, window, cx| app.open_move_picker(app.targets(), window, cx)))
            .map(|d| Self::with_compose_actions(d, cx))
            .map(|d| Self::with_ai_reply_actions(d, cx))
            .map(|d| Self::with_settings_actions(d, cx))
            .map(|d| Self::with_flow_actions(d, cx))
            .map(|d| Self::with_multiselect_actions(d, cx))
            .child(self.render_sidebar(window, cx))
            // The list and the reader, or 逐封处理 in their place (app/flow.rs).
            .child(self.render_panes(window, cx))
            // After the panes, which draw the security cards it belongs to (app/security.rs).
            .children(security_modal)
            // 查看导出正文 and the attachment preview, under the toasts (app/reader/export.rs).
            .children(reader_files)
            .children(self.render_link_preview(window))
            .children(self.render_toasts(window, cx))
            .children(menu)
            .children(text_menu)
            .children(ai_reply)
            .children(confirm)
            .children(custom_snooze)
            .children(settings)
            .children(add_account)
            .children(palette)
            .children(move_picker)
            .children(sidebar_layers)
            .children(first_run)
            .children(update_notes)
            .children(self.render_install_shield())
            // 应用锁's dialog over Settings, and the pointer counted as use (app/lock.rs).
            .children(self.render_lock_dialog(window, cx))
            .child(lock::activity_probe())
            // Last: the `title`s drawn this frame to the system's tool tips (app/title_tip.rs).
            .child(title_tip::apply())
    }
}
