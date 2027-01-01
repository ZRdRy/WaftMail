//! ⌘K: the command palette (CommandPalette.tsx). One search box for commands and for mail:
//! what is typed filters the commands (`filterCommands`, best match first) and, 120ms after the
//! last key, searches all mail with SQLite FTS5 (`searchMessages`, 20 results). Enter runs the
//! highlighted row; Enter before the first results arrive opens the first result when they do.
//! 移动到… turns the palette into a folder list (`buildMoveTargets`).
//!
//! The panel: 580px wide, `14vh` from the top over a 30% black backdrop, a 48px search row, a
//! list at most 400px tall and a 32px footer. The backdrop blurs what is behind it by 4px
//! (`backdrop-blur-xs`) and the glass panel by 22px with 165% saturation (`.waftmail-glass`).
//! It comes and goes as `AnimatePresence` plays it: the backdrop fades over `TRANSITION_FAST`,
//! the panel springs (`SPRING_GENTLE`) in from 8px up and 0.97 of its size, and out to 6px up
//! and 0.97 as it fades (`presence`).

mod e2e;

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, Context, Entity, Focusable, FontWeight, MouseButton, Rgba, ScrollHandle, SharedString, Subscription,
    Task, Window,
};
use regex::Regex;
use waftmail_core::models::{SearchRequest, SearchResultItem};

use super::{toast, MenuAction, WaftApp, MONO};
use crate::compose::exact::exact_box;
use crate::compose::input::{InputEvent, InputStyle, TextInput};
use crate::model::{Account, Folder, Thread, ThreadAction};
use crate::motion::{Spring, Transition, SPRING_GENTLE, TRANSITION_FAST};
use crate::scrollbar::{scrollbar, Source, GUTTER};
use crate::theme::{parse_hex, shadows, Theme};
use crate::widgets::icon;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Group {
    Actions,
    Goto,
    Accounts,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tint {
    Ink2,
    Accent,
    Amber,
}

/// What choosing a command does.
#[derive(Clone, Debug)]
pub(crate) enum Run {
    /// Close the palette, then run this.
    Menu(MenuAction),
    /// Close, then show a folder (`selectFolder`).
    Folder(&'static str),
    /// Close, then the snooze choices, as pressing L (`requestSnoozeChoices`).
    Snooze,
    /// 移动到…: the folder list in the palette.
    MovePage,
    /// Close, then move to this folder (`mutateThreads(ids, "move", { targetFolderId })`).
    MoveToFolder(Vec<String>, String),
    /// Close, then the settings dialog (`setSettingsOpen(true, tab)`): on this page, or on the
    /// page shown last.
    Settings(Option<&'static str>),
}

#[derive(Clone, Debug)]
pub(crate) struct Command {
    pub id: String,
    pub group: Group,
    pub label: String,
    /// Other words people type for it: the Chinese wording, English names, pinyin initials.
    pub terms: Vec<String>,
    pub icon: Option<&'static str>,
    pub tint: Tint,
    /// An account colour, shown in place of an icon.
    pub dot: Option<String>,
    pub hint: Option<String>,
    pub shortcut: Option<String>,
    pub run: Run,
}

impl Command {
    fn new(id: impl Into<String>, group: Group, label: String, terms: &[&str], icon: &'static str, run: Run) -> Command {
        Command {
            id: id.into(),
            group,
            label,
            terms: terms.iter().map(|t| (*t).to_owned()).collect(),
            icon: Some(icon),
            tint: Tint::Ink2,
            dot: None,
            hint: None,
            shortcut: None,
            run,
        }
    }

    fn tint(mut self, tint: Tint) -> Command {
        self.tint = tint;
        self
    }

    fn shortcut(mut self, key: &str) -> Command {
        self.shortcut = Some(key.to_owned());
        self
    }
}

/// `/[\s\p{P}\p{S}]+/gu`, with JavaScript's `\s`.
fn separators() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[\t\n\x0B\x0C\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}\p{P}\p{S}]+")
            .expect("separator pattern")
    })
}

/// Lower-cases and drops spaces and punctuation, so "设置：快捷键" and "设置 快捷" line up.
pub(crate) fn normalize(text: &str) -> String {
    separators().replace_all(&text.to_lowercase(), "").into_owned()
}

/// 4 for the whole text, 3 for its start, 2 for the start of one of its words, 1 for any part
/// of it once the query is three characters or not plain ASCII.
pub(crate) fn match_score(query: &str, texts: &[&str]) -> u8 {
    let mut best = 0;
    for text in texts {
        let whole = normalize(text);
        if whole.is_empty() {
            continue;
        }
        if whole == query {
            return 4;
        }
        if whole.starts_with(query) {
            best = best.max(3);
        } else if separators().split(&text.to_lowercase()).any(|word| !word.is_empty() && word.starts_with(query)) {
            best = best.max(2);
        } else if (query.encode_utf16().count() >= 3 || !query.is_ascii()) && whole.contains(query) {
            best = best.max(1);
        }
    }
    best
}

/// The commands that match what was typed, best match first; ties keep their usual order.
pub(crate) fn filter_commands(commands: &[Command], typed: &str) -> Vec<usize> {
    if typed.trim().is_empty() {
        return (0..commands.len()).collect();
    }
    let query = normalize(typed);
    if query.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, u8)> = commands
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut texts: Vec<&str> = vec![&c.label];
            texts.extend(c.terms.iter().map(String::as_str));
            (i, match_score(&query, &texts))
        })
        .filter(|(_, score)| *score > 0)
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(i, _)| i).collect()
}

/// The settings pages, each with the words that find it (`pages`).
const SETTINGS_PAGES: [(&str, &str, &str, &[&str]); 8] = [
    ("general", "通用", "sliders", &["通用", "外观", "主题", "语言", "general", "appearance", "theme", "language", "ty"]),
    ("accounts", "账号", "user", &["账号", "邮箱账号", "accounts", "webdav", "icloud", "备份", "恢复邮箱", "邮箱排序", "邮箱顺序", "backup", "restore", "reorder", "sort", "zh"]),
    ("reading", "阅读", "eye", &["阅读", "隐私", "远程图片", "追踪", "reading", "privacy", "images", "trackers", "yd"]),
    ("compose", "撰写与签名", "pen-line", &["撰写与签名", "签名", "撤销发送", "compose", "signature", "qm", "zxyqm"]),
    ("ai", "AI 与安全", "sparkles", &["AI 与安全", "模型", "安全", "钓鱼", "ai", "model", "security", "phishing", "mx", "aiyaq"]),
    ("translation", "翻译", "languages", &["翻译", "translation", "translate", "免费翻译", "免密钥", "google translate", "free translation", "fy"]),
    ("shortcuts", "快捷键", "keyboard", &["快捷键", "键盘", "shortcuts", "keyboard", "hotkeys", "kjj"]),
    ("about", "关于", "info", &["关于", "版本", "更新", "about", "version", "update", "gy"]),
];

/// A settings page's words, then "设置快捷键", "快捷键设置", "settings shortcuts" and the pinyin
/// initials such as "szkjj".
fn settings_terms(terms: &[&str]) -> Vec<String> {
    let mut all: Vec<String> = terms.iter().map(|t| (*t).to_owned()).collect();
    all.push(format!("设置{}", terms[0]));
    all.push(format!("{}设置", terms[0]));
    all.extend(
        terms
            .iter()
            .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_lowercase() || c == ' '))
            .map(|t| format!("settings {t}")),
    );
    all.push(format!("sz{}", terms[terms.len() - 1]));
    all
}

/// What the palette is showing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Root,
    Move,
}

/// The account searched (`null` for all), the query and the retry count (`searchKey`).
type SearchKey = (Option<String>, String, u32);

pub struct PaletteState {
    input: Entity<TextInput>,
    page: Page,
    /// Widened by 在全部账号中搜索 and kept until the palette closes.
    all_accounts: bool,
    attempt: u32,
    /// The latest answer, `None` results when the search failed.
    response: Option<(SearchKey, Option<Vec<SearchResultItem>>)>,
    /// Enter pressed before any result was there: open the first one when it arrives.
    pending_enter: Option<SearchKey>,
    /// The highlighted row (`cmdk`'s value).
    active: Option<String>,
    scroll: ScrollHandle,
    /// The debounced search; dropping it cancels it.
    search: Option<Task<()>>,
    /// The conversations the thread commands apply to, read when the palette opened.
    targets: Vec<String>,
    /// When it opened, and when it was closed: it stays on screen until its exit has played.
    opened: Instant,
    closed: Option<Instant>,
    _events: Subscription,
}

/// What `presence` gives for a moment of the palette's entrance or exit.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Presence {
    /// The backdrop's opacity (its contents' too).
    backdrop: f32,
    /// The panel's own opacity, its offset from where it rests and its scale (drawn with
    /// `gpui::scaled` about the panel's centre).
    opacity: f32,
    offset: f32,
    scale: f32,
    moving: bool,
}

/// `AnimatePresence` over the palette: the backdrop's opacity (`TRANSITION_FAST` both ways),
/// the panel's opacity, offset and scale (`SPRING_GENTLE`: -8px and 0.97 → 0 and 1 coming in,
/// → -6px and 0.97 going out, an exit taking over from wherever the entrance got to), and
/// whether anything still moves. With Reduce Motion the offset and scale jump and the
/// opacities still move (`reducedMotion="user"`). At rest the scale is exactly 1, which
/// draws the panel as without the transform.
fn presence(opened: Instant, closed: Option<Instant>, now: Instant) -> Presence {
    let mut fade = Transition::at_rest(TRANSITION_FAST, 0.);
    fade.animate(1., opened);
    let mut opacity = Spring::at_rest(SPRING_GENTLE, 0.).fading();
    opacity.retarget(1., opened);
    let mut offset = Spring::at_rest(SPRING_GENTLE, -8.);
    offset.retarget(0., opened);
    let mut scale = Spring::at_rest(SPRING_GENTLE, 0.97);
    scale.retarget(1., opened);
    if let Some(closed) = closed {
        fade.animate(0., closed);
        opacity.retarget(0., closed);
        offset.retarget(-6., closed);
        scale.retarget(0.97, closed);
    }
    let (backdrop, faded) = fade.sample(now);
    let (o, _, o_done) = opacity.sample(now);
    let (y, _, y_done) = offset.sample(now);
    let (s, _, s_done) = scale.sample(now);
    Presence { backdrop, opacity: o.clamp(0., 1.), offset: y, scale: s, moving: !(faded && o_done && y_done && s_done) }
}

/// The backdrop fades the entire layer, including its panel. GPUI still hit-tests
/// an occluding div at zero opacity. Don't leave it above the next dialog while
/// the invisible panel's springs settle, even for a frame before cleanup runs.
fn palette_frame(opened: Instant, closed: Option<Instant>, now: Instant) -> Option<Presence> {
    let frame = presence(opened, closed, now);
    (closed.is_none() || frame.backdrop > 0.).then_some(frame)
}

/// A row that can be highlighted and chosen.
#[derive(Clone)]
enum Choice {
    Command(Command),
    Mail(SearchResultItem),
    AllAccounts,
}

impl Choice {
    fn key(&self) -> String {
        match self {
            Choice::Command(c) => format!("cmd:{}", c.id),
            Choice::Mail(m) => format!("mail:{}", m.message_id),
            Choice::AllAccounts => "search-all-accounts".into(),
        }
    }
}

/// A move of the highlight (cmdk's keys).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Nav {
    /// ↓ / ↑, ⌃J ⌃N / ⌃P ⌃K: the next or previous row, not wrapping round (`loop` is off).
    Step(i8),
    /// Home, ⌘↑: the first row.
    First,
    /// End, ⌘↓: the last row.
    Last,
    /// ⌥↓ / ⌥↑: the first row of the next or previous group, else one row.
    Group(i8),
}

/// What a key does to the highlight in cmdk's `onKeyDown` (`vimBindings` on), if anything.
/// ⌃N and ⌃K are bound to 写邮件 and ⌘K before they get here, as the app's global keys take
/// them too (useHotkeys.ts).
pub(crate) fn nav_for(key: &str, m: gpui::Modifiers) -> Option<Nav> {
    let vim = m.control && !m.platform && !m.alt && !m.shift;
    let arrow = |dir: i8| {
        if m.platform {
            if dir > 0 { Nav::Last } else { Nav::First }
        } else if m.alt {
            Nav::Group(dir)
        } else {
            Nav::Step(dir)
        }
    };
    match key {
        "n" | "j" if vim => Some(Nav::Step(1)),
        "p" | "k" if vim => Some(Nav::Step(-1)),
        "down" => Some(arrow(1)),
        "up" => Some(arrow(-1)),
        "home" => Some(Nav::First),
        "end" => Some(Nav::Last),
        _ => None,
    }
}

/// The row `nav` highlights among `rows` (each row's group, `None` outside any), from
/// `current`: cmdk's `updateSelectedByItem`, `updateSelectedToIndex` and
/// `updateSelectedByGroup`.
pub(crate) fn nav_target(rows: &[Option<usize>], current: Option<usize>, nav: Nav) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    let step = |dir: i8| match (current, dir > 0) {
        // Nothing highlighted: ↓ goes to the first row, ↑ nowhere.
        (None, true) => Some(0),
        (None, false) => None,
        (Some(i), true) => (i + 1 < rows.len()).then_some(i + 1),
        (Some(i), false) => i.checked_sub(1),
    };
    match nav {
        Nav::Step(dir) => step(dir),
        Nav::First => Some(0),
        Nav::Last => Some(rows.len() - 1),
        Nav::Group(dir) => {
            // The groups are in order; the first row of the nearest one in that direction.
            let group = current.and_then(|i| rows[i]);
            let next = group.and_then(|g| {
                let mut groups: Vec<usize> = rows.iter().flatten().copied().filter(|&h| if dir > 0 { h > g } else { h < g }).collect();
                groups.dedup();
                if dir > 0 { groups.first().copied() } else { groups.last().copied() }
            });
            match next {
                Some(h) => rows.iter().position(|r| *r == Some(h)),
                None => step(dir),
            }
        }
    }
}

/// What the list shows, top to bottom.
enum Line {
    Heading(String),
    Row(Choice),
    /// 未找到匹配 “…” 的邮件, with its vertical padding.
    NoMail(String, f32),
    NoFolder,
}

impl Line {
    /// Its height in the list: a 24px heading, 35.5px command rows, 55.5px mail rows.
    fn height(&self) -> f32 {
        match self {
            Line::Heading(_) => 24.,
            Line::Row(Choice::Mail(_)) => 55.5,
            Line::Row(_) => 35.5,
            Line::NoMail(_, pad) => 19.5 + 2. * pad,
            Line::NoFolder => 19.5 + 64.,
        }
    }
}

const PANEL_W: f32 = 580.;
const LIST_MAX_H: f32 = 400.;
const SEARCH_LIMIT: i64 = 20;
const DEBOUNCE_MS: u64 = 120;

fn marked_parts(snippet: &str) -> Vec<(String, bool)> {
    // `split(/(\u0001[^\u0002]*\u0002)/g)`: the marked runs, and the text between them.
    let mut parts = Vec::new();
    // The result row measures each highlighted run as a single line.
    let line = snippet.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
    let mut rest = line.as_str();
    while let Some(start) = rest.find('\u{1}') {
        let Some(len) = rest[start..].find('\u{2}') else { break };
        if start > 0 {
            parts.push((rest[..start].to_owned(), false));
        }
        parts.push((rest[start + 1..start + len].to_owned(), true));
        rest = &rest[start + len + 1..];
    }
    if !rest.is_empty() {
        parts.push((rest.to_owned(), false));
    }
    parts
}

/// The sample mailbox's search (no database): subject and snippet, the first hit in the
/// snippet marked as FTS5 marks it. The reference fixture answers `search_messages` the same.
fn sample_search(threads: &[Thread], accounts: &[Account], req: &SearchRequest) -> Vec<SearchResultItem> {
    let query = req.query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    threads
        .iter()
        .filter(|t| req.account_id.as_ref().is_none_or(|a| &t.account_id == a))
        .filter(|t| format!("{}\n{}", t.subject, t.snippet).to_lowercase().contains(&query))
        .take(req.limit.unwrap_or(SEARCH_LIMIT) as usize)
        .map(|t| {
            let lower = t.snippet.to_lowercase();
            // Lower-casing can change lengths; mark only when the offsets line up.
            let snippet = match lower.find(&query) {
                Some(at) if lower.len() == t.snippet.len() && t.snippet.is_char_boundary(at + query.len()) => format!(
                    "{}\u{1}{}\u{2}{}",
                    &t.snippet[..at],
                    &t.snippet[at..at + query.len()],
                    &t.snippet[at + query.len()..]
                ),
                _ => t.snippet.clone(),
            };
            SearchResultItem {
                thread_id: t.id.clone(),
                message_id: format!("{}-m1", t.id),
                account_id: t.account_id.clone(),
                account_color: accounts.iter().find(|a| a.id == t.account_id).map(|a| a.color.clone()).unwrap_or_default(),
                subject: t.subject.clone(),
                from_name: t.sender_name.clone(),
                from_email: t.sender_email.clone(),
                highlighted_snippet: snippet,
                is_spam: t.folder == "spam",
                date: t.date_ms,
                is_unread: t.unread,
                has_attachments: t.attachments,
            }
        })
        .collect()
}

/// `folderPath`.
fn folder_path(folder: &Folder) -> String {
    match &folder.path_segments {
        Some(segments) => segments.join(" › "),
        None => folder.imap_path.clone().unwrap_or_else(|| folder.name.clone()),
    }
}

impl WaftApp {
    /// ⌘K and the reader's 搜索 pill: opens the palette, or closes it when open.
    pub(super) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_open() {
            self.close_palette(window, cx);
        } else {
            self.open_palette(window, cx);
        }
    }

    /// Open, and not on its way out (`commandOpen`).
    pub(crate) fn palette_open(&self) -> bool {
        self.palette.as_ref().is_some_and(|p| p.closed.is_none())
    }

    /// Opens the palette afresh: empty, on the root page (one still leaving is replaced).
    pub(super) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette_open() {
            return;
        }
        let t = self.theme();
        let (selection, selection_inactive) = if t.dark {
            (gpui::rgb(0x3f638b).into(), gpui::rgb(0x464646).into())
        } else {
            (gpui::rgb(0xb3d7ff).into(), gpui::rgb(0xdcdcdc).into())
        };
        // `text-[14px] placeholder:text-ink-3`, in a 21px line.
        let style = InputStyle {
            size: 14.,
            line_height: 21.,
            weight: FontWeight::NORMAL,
            color: t.ink,
            placeholder: t.ink_3,
            selection,
            selection_inactive,
        };
        let placeholder = self.lang.t("搜索邮件全文（支持中/英文）或执行快捷命令…");
        // cmdk's `Command.Input` turns spellcheck off.
        let input = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, style, window, cx);
            input.spellcheck = false;
            input
        });
        let events = cx.subscribe_in(&input, window, |app, _, event: &InputEvent, window, cx| app.palette_event(event, window, cx));
        window.focus(&input.read(cx).focus_handle(cx), cx);
        self.palette = Some(PaletteState {
            input,
            page: Page::Root,
            all_accounts: false,
            attempt: 0,
            response: None,
            pending_enter: None,
            active: None,
            scroll: ScrollHandle::new(),
            search: None,
            targets: self.targets(),
            opened: Instant::now(),
            closed: None,
            _events: events,
        });
        self.palette_settle(cx);
        cx.notify();
    }

    /// Closes the palette; the focus goes back to the window. What it showed stays on screen,
    /// inert, while its exit plays, then goes. A search under way and a waiting Enter are
    /// dropped (`pendingEnter.current = null`).
    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_mut().filter(|p| p.closed.is_none()) else { return };
        let (opened, closed) = (p.opened, Instant::now());
        p.closed = Some(closed);
        p.search = None;
        p.pending_enter = None;
        window.focus(&self.focus, cx);
        cx.spawn(async move |this, cx| {
            while palette_frame(opened, Some(closed), Instant::now()).is_some() {
                cx.background_executor().timer(Duration::from_millis(16)).await;
            }
            let _ = this.update(cx, |app, cx| {
                if app.palette.as_ref().is_some_and(|p| p.closed == Some(closed)) {
                    app.palette = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn palette_query(&self, cx: &gpui::App) -> String {
        self.palette.as_ref().map(|p| p.input.read(cx).text().to_owned()).unwrap_or_default()
    }

    /// `searchKey` for what is typed now (an empty query on the move page).
    fn palette_search_key(&self, cx: &gpui::App) -> Option<SearchKey> {
        let p = self.palette.as_ref()?;
        let query = if p.page == Page::Root { self.palette_query(cx).trim().to_owned() } else { String::new() };
        let account = if p.all_accounts { None } else { self.active_account() };
        Some((account, query, p.attempt))
    }

    /// The mailbox the window is scoped to (`activeAccountId`), chosen in the sidebar.
    fn active_account(&self) -> Option<String> {
        self.sidebar.active_account.clone()
    }

    /// The answer for what is typed now, if it has arrived.
    fn palette_current(&self, cx: &gpui::App) -> Option<&Option<Vec<SearchResultItem>>> {
        let key = self.palette_search_key(cx)?;
        self.palette.as_ref()?.response.as_ref().filter(|(k, _)| *k == key).map(|(_, r)| r)
    }

    /// The thread commands' conversations, in the list's order.
    fn palette_target_threads(&self, ids: &[String]) -> Vec<&Thread> {
        ids.iter().filter_map(|id| self.mailbox.thread(id)).collect()
    }

    /// `buildCommands`.
    pub(crate) fn palette_commands(&self, targets: &[String]) -> Vec<Command> {
        let lang = self.lang;
        let mut list = vec![Command::new(
            "compose",
            Group::Actions,
            lang.t("撰写新邮件"),
            &["撰写新邮件", "写信", "写新邮件", "compose", "new mail", "new message", "write", "zxxyj", "xxyj"],
            "square-pen",
            Run::Menu(MenuAction::Compose(super::composing::ComposeAction::New)),
        )
        .tint(Tint::Accent)
        .shortcut("C")];
        if !targets.is_empty() {
            let starred = self.palette_target_threads(targets).first().is_some_and(|t| t.starred);
            let ids = targets.to_vec();
            list.push(
                Command::new(
                    "archive",
                    Group::Actions,
                    lang.t(if self.archive_action(targets) == ThreadAction::Unarchive { "取消归档" } else { "归档当前会话" }),
                    &["归档当前会话", "归档", "完成", "archive", "done", "gd", "gddqhh"],
                    "archive",
                    Run::Menu(MenuAction::Thread(ids.clone(), self.archive_action(targets))),
                )
                .shortcut("E"),
            );
            list.push(
                Command::new(
                    "star",
                    Group::Actions,
                    lang.t(if starred { "取消星标" } else { "星标当前会话" }),
                    &["星标当前会话", "取消星标", "星标", "star", "unstar", "flag", "xb", "qxxb"],
                    "star",
                    Run::Menu(MenuAction::Thread(ids, if starred { ThreadAction::Unstar } else { ThreadAction::Star })),
                )
                .tint(Tint::Amber)
                .shortcut("S"),
            );
            list.push(Command::new(
                "move",
                Group::Actions,
                lang.t("移动到…"),
                &["移动到", "移到", "移动", "文件夹", "标签", "move", "move to", "folder", "label", "ydd", "yd"],
                "folder-input",
                Run::MovePage,
            ));
            list.push(
                Command::new(
                    "snooze",
                    Group::Actions,
                    lang.t("稍后处理…"),
                    &["稍后处理", "稍后提醒", "稍后", "推迟", "snooze", "remind me", "later", "shcl", "shtx"],
                    "clock",
                    Run::Snooze,
                )
                .tint(Tint::Amber)
                .shortcut("L"),
            );
        }
        list.push(
            Command::new(
                "flow",
                Group::Actions,
                lang.t("进入逐封处理"),
                &["进入逐封处理", "逐封处理", "zfcl", "待处理", "flow", "focus", "triage", "dcl", "jrdclst"],
                "list-todo",
                // `setViewMode("flow")` (app/flow.rs).
                Run::Menu(MenuAction::Flow(super::flow::FlowAction::Enter)),
            )
            .tint(Tint::Accent),
        );
        list.push(Command::new(
            "sync",
            Group::Actions,
            lang.t("立即同步邮箱"),
            &["立即同步邮箱", "同步", "刷新", "收信", "sync", "refresh", "fetch", "check mail", "tb", "ljtbyx", "sx"],
            "refresh-cw",
            // `syncNow(activeAccountId)` (app/mail.rs).
            Run::Menu(MenuAction::Mail(super::mail::MailAction::SyncNow(self.active_account()))),
        ));
        list.push(Command::new("go-inbox", Group::Goto, lang.t("收件箱"), &["收件箱", "inbox", "sjx"], "inbox", Run::Folder("inbox")));
        list.push(Command::new("go-snoozed", Group::Goto, lang.t("稍后处理"), &["稍后处理", "snoozed", "shcl"], "clock", Run::Folder("snoozed")));
        list.push(Command::new("go-sent", Group::Goto, lang.t("已发送"), &["已发送", "sent", "yfs"], "send", Run::Folder("sent")));
        list.push(Command::new(
            "tour",
            Group::Goto,
            lang.t("新手引导"),
            &["新手引导", "引导", "教程", "帮助", "tour", "guide", "onboarding", "getting started", "help", "tutorial", "xsyd"],
            "compass",
            Run::Menu(super::tour::replay_action()),
        ));
        let active = self.active_account();
        if active.is_some() {
            list.push(
                Command::new(
                    "account-all",
                    Group::Accounts,
                    lang.tf("切换到 {0}", &[&lang.t("全部邮箱")]),
                    &["全部邮箱", "统一视图", "切换账号", "all accounts", "all inboxes", "unified", "switch account", "qbyx", "qhzh"],
                    "layers",
                    Run::Menu(MenuAction::Sidebar(super::sidebar::SidebarAction::SelectAccount(None))),
                )
                .tint(Tint::Accent),
            );
        }
        for account in &self.mailbox.accounts {
            if Some(&account.id) == active.as_ref() {
                continue;
            }
            let name = self.mail.visible_name(&account.id, &account.email, &account.display_name);
            let address = self.mail.visible_address(&account.id, &account.email);
            let mut command = Command::new(
                format!("account-{}", account.id),
                Group::Accounts,
                lang.tf("切换到 {0}", &[name]),
                &[name, address, &account.email, "切换账号", "switch account", "account", "qhzh"],
                "layers",
                Run::Menu(MenuAction::Sidebar(super::sidebar::SidebarAction::SelectAccount(Some(account.id.clone())))),
            );
            command.icon = None;
            command.dot = Some(account.color.clone());
            command.hint = (name != address).then(|| address.to_owned());
            list.push(command);
        }
        list.push(
            Command::new(
                "account-add",
                Group::Accounts,
                lang.t("添加新邮箱账号"),
                &["添加新邮箱账号", "添加邮箱", "添加账号", "登录邮箱", "add account", "sign in", "new account", "tjzh", "tjyx", "tjxyxzh"],
                "plus",
                Run::Menu(MenuAction::Mail(super::mail::MailAction::OpenAddAccount)),
            )
            .tint(Tint::Accent),
        );
        list.push(
            Command::new(
                "settings",
                Group::Settings,
                lang.t("打开 waftmail 设置"),
                &["设置", "偏好设置", "settings", "preferences", "options", "sz", "pz"],
                "settings",
                Run::Settings(None),
            )
            .shortcut(if cfg!(target_os = "macos") { "⌘," } else { "Ctrl+," }),
        );
        for (tab, name, icon_name, terms) in SETTINGS_PAGES {
            let mut command = Command::new(
                format!("settings-{tab}"),
                Group::Settings,
                lang.tf("设置：{0}", &[&lang.t(name)]),
                &[],
                icon_name,
                Run::Settings(Some(tab)),
            );
            command.terms = settings_terms(terms);
            list.push(command);
        }
        list
    }

    /// `buildMoveTargets`: the Inbox, the archive and the account's folders, leaving out
    /// where the conversations already are.
    fn palette_move_targets(&self, targets: &[String]) -> Vec<Command> {
        let lang = self.lang;
        let threads = self.palette_target_threads(targets);
        let known = !threads.is_empty() && threads.len() == targets.len();
        let mut list = Vec::new();
        if !(known && threads.iter().all(|t| crate::move_targets::Target::from(*t).in_inbox)) {
            list.push(Command::new(
                "move-inbox",
                Group::Actions,
                lang.t("收件箱"),
                &["收件箱", "inbox", "sjx"],
                "inbox",
                Run::Menu(MenuAction::Thread(targets.to_vec(), ThreadAction::MoveToInbox)),
            ));
        }
        if !(known && threads.iter().all(|t| t.archived)) {
            list.push(Command::new(
                "move-archive",
                Group::Actions,
                lang.t("归档邮件"),
                &["归档", "archive", "gd"],
                "archive",
                Run::Menu(MenuAction::Thread(targets.to_vec(), ThreadAction::Archive)),
            ));
        }
        let mut accounts: Vec<&str> = threads.iter().map(|t| t.account_id.as_str()).collect();
        accounts.dedup();
        if known && accounts.len() == 1 {
            for folder in self.mailbox.folders.iter().filter(|f| f.account_id == accounts[0] && f.role == "label") {
                if threads.iter().all(|t| t.folder_id == folder.id) {
                    continue;
                }
                let name = folder.imap_path.clone().unwrap_or_else(|| folder.name.clone());
                list.push(Command::new(
                    format!("move-{}", folder.id),
                    Group::Actions,
                    folder_path(folder),
                    &[&name],
                    "folder-input",
                    Run::MoveToFolder(targets.to_vec(), folder.id.clone()),
                ));
            }
        }
        list
    }

    /// The list as the palette shows it now, and the rows that can be chosen in order.
    fn palette_lines(&self, cx: &gpui::App) -> Vec<Line> {
        let Some(p) = self.palette.as_ref() else { return Vec::new() };
        let lang = self.lang;
        let query = self.palette_query(cx);
        let trimmed = query.trim();
        let mut lines = Vec::new();
        if p.page == Page::Move {
            let targets = self.palette_move_targets(&p.targets);
            let shown = filter_commands(&targets, trimmed);
            if shown.is_empty() {
                lines.push(Line::NoFolder);
            }
            lines.extend(shown.into_iter().map(|i| Line::Row(Choice::Command(targets[i].clone()))));
            return lines;
        }
        let commands = self.palette_commands(&p.targets);
        if trimmed.is_empty() {
            for (group, heading) in [
                (Group::Actions, "快捷动作"),
                (Group::Goto, "前往"),
                (Group::Accounts, "账号"),
                (Group::Settings, "设置"),
            ] {
                let items: Vec<&Command> = commands.iter().filter(|c| c.group == group).collect();
                if items.is_empty() {
                    continue;
                }
                lines.push(Line::Heading(lang.t(heading)));
                lines.extend(items.into_iter().map(|c| Line::Row(Choice::Command(c.clone()))));
            }
            return lines;
        }
        // Commands that match come first, so Enter runs the best one.
        let matched = filter_commands(&commands, trimmed);
        if !matched.is_empty() {
            lines.push(Line::Heading(lang.t("命令")));
            lines.extend(matched.iter().map(|&i| Line::Row(Choice::Command(commands[i].clone()))));
        }
        let current = self.palette_current(cx);
        let results: &[SearchResultItem] = current.and_then(|r| r.as_deref()).unwrap_or(&[]);
        if !results.is_empty() {
            let n = results.len().to_string();
            let heading = if p.all_accounts { lang.tf("全部账号中的邮件 ({0})", &[&n]) } else { lang.tf("邮件全文检索 ({0})", &[&n]) };
            lines.push(Line::Heading(heading));
            lines.extend(results.iter().map(|r| Line::Row(Choice::Mail(r.clone()))));
        }
        let none_found = current.is_some_and(|r| r.as_ref().is_some_and(|r| r.is_empty()));
        let offer_all = none_found && self.active_account().is_some() && !p.all_accounts;
        if none_found {
            let pad = if !matched.is_empty() || offer_all { 8. } else { 32. };
            lines.push(Line::NoMail(lang.tf("未找到匹配 “{0}” 的邮件", &[&query]), pad));
        }
        if offer_all {
            lines.push(Line::Row(Choice::AllAccounts));
        }
        lines
    }

    /// The rows that can be chosen with the group each is in (`Command.Group`): a heading
    /// starts one; 在全部账号中搜索 is in none.
    fn palette_row_groups(&self, cx: &gpui::App) -> Vec<(String, Option<usize>)> {
        let mut group = 0;
        let mut rows = Vec::new();
        for line in self.palette_lines(cx) {
            match line {
                Line::Heading(_) => group += 1,
                Line::Row(Choice::AllAccounts) => rows.push((Choice::AllAccounts.key(), None)),
                Line::Row(choice) => rows.push((choice.key(), Some(group))),
                Line::NoMail(..) | Line::NoFolder => {}
            }
        }
        rows
    }

    /// Moves the highlight, the row scrolled into view (`scrollIntoView({ block: "nearest" })`).
    pub(crate) fn palette_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_ref().filter(|p| p.closed.is_none()) else { return };
        let rows = self.palette_row_groups(cx);
        let current = p.active.as_ref().and_then(|a| rows.iter().position(|(k, _)| k == a));
        let groups: Vec<Option<usize>> = rows.iter().map(|(_, g)| *g).collect();
        let Some(next) = nav_target(&groups, current, nav) else { return };
        let key = rows[next].0.clone();
        self.palette_scroll_to(&key, cx);
        if let Some(p) = self.palette.as_mut() {
            p.active = Some(key);
        }
        cx.notify();
    }

    /// cmdk's keys, ahead of the field's own (which would move its caret on ↑, Home and End),
    /// unless an input method is composing.
    fn palette_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_ref().filter(|p| p.closed.is_none()) else { return };
        if p.input.read(cx).composing() {
            return;
        }
        let Some(nav) = nav_for(&event.keystroke.key, event.keystroke.modifiers) else { return };
        cx.stop_propagation();
        window.prevent_default();
        self.palette_nav(nav, cx);
    }

    fn palette_choices(&self, cx: &gpui::App) -> Vec<Choice> {
        self.palette_lines(cx)
            .into_iter()
            .filter_map(|line| match line {
                Line::Row(choice) => Some(choice),
                _ => None,
            })
            .collect()
    }

    /// The highlighted row (`cmd:<id>` for a command), for the end-to-end runs.
    pub(crate) fn palette_active(&self) -> Option<&str> {
        self.palette.as_ref()?.active.as_deref()
    }

    /// Keeps a highlighted row that is still there; otherwise the first (`selectFirstItem`).
    fn palette_settle(&mut self, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.palette_choices(cx).iter().map(Choice::key).collect();
        if let Some(p) = self.palette.as_mut() {
            if !p.active.as_ref().is_some_and(|a| keys.contains(a)) {
                p.active = keys.first().cloned();
                p.scroll.set_offset(gpui::point(px(0.), px(0.)));
            }
        }
    }

    fn palette_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_ref() else { return };
        match event {
            InputEvent::Changed => self.palette_changed(window, cx),
            // ↑ and ↓ are taken before the field sees them (`palette_key`); these are the
            // same, for the demos.
            InputEvent::Up => self.palette_nav(Nav::Step(-1), cx),
            InputEvent::Down => self.palette_nav(Nav::Step(1), cx),
            InputEvent::Enter => {
                let choices = self.palette_choices(cx);
                let key = self.palette_search_key(cx);
                let searching = key.as_ref().is_some_and(|k| !k.1.is_empty()) && self.palette_current(cx).is_none();
                let matched = choices.iter().any(|c| matches!(c, Choice::Command(_)));
                if searching && !matched {
                    if let Some(p) = self.palette.as_mut() {
                        p.pending_enter = key;
                    }
                    return;
                }
                let active = p.active.clone();
                if let Some(choice) = choices.into_iter().find(|c| Some(c.key()) == active) {
                    self.palette_choose(choice, window, cx);
                }
            }
            InputEvent::Escape => self.close_palette(window, cx),
            InputEvent::BackspaceEmpty if p.page == Page::Move => self.palette_switch_page(Page::Root, window, cx),
            _ => {}
        }
    }

    /// What is typed changed: the first row is highlighted again, and the search starts over
    /// 120ms after the last key.
    fn palette_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.palette_search_key(cx);
        if let Some(p) = self.palette.as_mut() {
            p.active = None;
            // `if (value.trim() !== trimmed) setResponse(undefined)`: going back to an earlier
            // query searches it again rather than showing its old answer.
            if p.response.as_ref().is_some_and(|(k, _)| Some(k) != key.as_ref()) {
                p.response = None;
            }
        }
        self.palette_settle(cx);
        self.palette_schedule_search(window, cx);
        cx.notify();
    }

    /// `scrollIntoView({ block: "nearest" })` for a row.
    fn palette_scroll_to(&self, key: &str, cx: &gpui::App) {
        let Some(p) = self.palette.as_ref() else { return };
        // The list's children are its lines, in order.
        if let Some(child) = self.palette_lines(cx).iter().position(|l| matches!(l, Line::Row(c) if c.key() == key)) {
            p.scroll.scroll_to_item(child);
        }
    }

    fn palette_switch_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let had_query = !self.palette_query(cx).is_empty();
        let Some(p) = self.palette.as_mut().filter(|p| p.closed.is_none()) else { return };
        p.page = page;
        p.active = None;
        let placeholder = if page == Page::Move { "移动到哪个文件夹？" } else { "搜索邮件全文（支持中/英文）或执行快捷命令…" };
        let placeholder = self.lang.t(placeholder);
        let input = p.input.clone();
        input.update(cx, |input, cx| {
            input.set_placeholder(placeholder);
            input.set_text("", cx);
        });
        window.focus(&input.read(cx).focus_handle(cx), cx);
        // cmdk highlights the first row again only when the search text changes: after 移动到…
        // was typed, not after it was clicked with nothing typed.
        if had_query {
            self.palette_settle(cx);
        }
        cx.notify();
    }

    /// Searches 120ms after the last change, unless the query is empty or already answered.
    fn palette_schedule_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.palette_search_key(cx) else { return };
        let answered = self.palette_current(cx).is_some();
        let Some(p) = self.palette.as_mut() else { return };
        p.search = None;
        if key.1.is_empty() || answered {
            return;
        }
        let req = SearchRequest {
            query: key.1.clone(),
            account_id: key.0.clone(),
            only_unread: false,
            has_attachment: false,
            limit: Some(SEARCH_LIMIT),
        };
        let core = self.mailbox.core.clone();
        let sample = core.is_none().then(|| sample_search(&self.mailbox.sample, &self.mailbox.accounts, &req));
        // Start the debounce at the edit. Neither the timer nor the database read
        // should need a turn on the window queue while a view is animating.
        let input = p.input.entity_id();
        let delay = cx.background_executor().timer(Duration::from_millis(DEBOUNCE_MS));
        let lookup = cx.background_spawn(async move {
            delay.await;
            match (core, sample) {
                (Some(core), _) => core.search_messages(&req).map_err(|e| e.to_string()),
                (None, sample) => Ok(sample.unwrap_or_default()),
            }
        });
        p.search = Some(cx.spawn_in(window, async move |this, cx| {
            let results = lookup.await;
            // Deliver to the original input without looking up its current
            // window. Only a pending Enter needs the window.
            let _ = this.update(cx, |app, cx| {
                if app.palette.as_ref().is_some_and(|p| p.input.entity_id() == input && p.closed.is_none()) {
                    app.palette_answered(key, results, cx);
                }
            });
        }));
    }

    /// A search came back: kept if it still answers what is typed; a pending Enter opens the
    /// first result.
    fn palette_answered(
        &mut self,
        key: SearchKey,
        results: Result<Vec<SearchResultItem>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.palette_search_key(cx).as_ref() != Some(&key) {
            return;
        }
        if let Err(e) = &results {
            eprintln!("[waftmail-native] mail search failed: {e}");
        }
        let results = results.ok();
        let first = results.as_ref().and_then(|r| r.first().cloned());
        let Some(p) = self.palette.as_mut() else { return };
        let input = p.input.entity_id();
        p.response = Some((key.clone(), results));
        p.search = None;
        let pending = p.pending_enter.as_ref() == Some(&key);
        if pending {
            p.pending_enter = None;
        }
        self.palette_settle(cx);
        cx.notify();
        if let (true, Some(first)) = (pending, first) {
            // Only a pending Enter needs the window. Do not apply it to a
            // newly opened palette, even if the same query was typed again.
            self.with_main_window(cx, move |app, window, cx| {
                if app.palette.as_ref().is_some_and(|p| p.input.entity_id() == input)
                    && app.palette_search_key(cx).as_ref() == Some(&key)
                {
                    app.palette_choose(Choice::Mail(first), window, cx);
                }
            });
        }
    }

    fn palette_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.palette.as_mut().filter(|p| p.closed.is_none()) else { return };
        p.attempt += 1;
        let input = p.input.clone();
        window.focus(&input.read(cx).focus_handle(cx), cx);
        self.palette_schedule_search(window, cx);
        cx.notify();
    }

    fn palette_choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        // Nothing is chosen in a palette on its way out.
        if !self.palette_open() {
            return;
        }
        match choice {
            Choice::Mail(item) => {
                self.close_palette(window, cx);
                // `setViewMode("inbox")` first: out of 逐封处理 (at once, as the tour leaves it,
                // so the switch can't later put back the Inbox's conversation over the hit).
                // Out of 待办事项 as the hit is shown (app/list.rs `search_hit_found`).
                if self.flow.active {
                    self.leave_flow(false, None, cx);
                }
                // Opened at the message found (`selectThread(id, undefined, hit)`), the list
                // moving to its mailbox or to Junk where it is elsewhere (app/list.rs).
                self.open_search_hit(&item, cx);
                cx.notify();
            }
            Choice::AllAccounts => {
                if let Some(p) = self.palette.as_mut() {
                    p.all_accounts = true;
                    let input = p.input.clone();
                    window.focus(&input.read(cx).focus_handle(cx), cx);
                }
                self.palette_schedule_search(window, cx);
                cx.notify();
            }
            Choice::Command(command) => match command.run {
                Run::MovePage => self.palette_switch_page(Page::Move, window, cx),
                Run::Menu(action) => {
                    self.close_palette(window, cx);
                    self.run_menu_action(action, window, cx);
                }
                Run::Folder(role) => {
                    self.close_palette(window, cx);
                    self.select_folder(role, None, cx);
                }
                Run::Snooze => {
                    self.close_palette(window, cx);
                    self.open_snooze_menu(window, cx);
                }
                Run::Settings(tab) => {
                    self.close_palette(window, cx);
                    self.open_settings(tab, window, cx);
                }
                Run::MoveToFolder(ids, folder_id) => {
                    self.close_palette(window, cx);
                    self.palette_move(ids, folder_id, cx);
                }
            },
        }
    }

    /// `mutateThreads(ids, "move", { targetFolderId })`: 已移动会话, without 撤销.
    fn palette_move(&mut self, ids: Vec<String>, folder_id: String, cx: &mut Context<Self>) {
        let before = self.visible_ids();
        let current = self.selected.clone();
        if let Err(e) = self.mailbox.move_threads(&ids, &folder_id, self.folder) {
            let title = self.lang.tf("操作未完成：{0}", &[&e]);
            self.toast(toast::ToastKind::Error, title, None, cx);
            return;
        }
        // A move takes them out of the list at once (`mutateThreads` "move").
        self.list_changed(&ids, true, &before, current, cx);
        let title = self.lang.t("已移动会话");
        self.toast(toast::ToastKind::Success, title, None, cx);
        cx.notify();
    }

    pub(super) fn render_palette(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let p = self.palette.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let Presence { backdrop, opacity, offset: rise, scale, moving } = palette_frame(p.opened, p.closed, Instant::now())?;
        if moving {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        // `pt-[14vh]`, in WebKit's 1/64px layout units.
        let top = (0.14 * vh * 64.).floor() / 64.;
        let width = PANEL_W.min(vw - 32.);
        let lines = self.palette_lines(cx);
        let key = self.palette_search_key(cx);
        let current = self.palette_current(cx);
        let searching = key.as_ref().is_some_and(|k| !k.1.is_empty()) && current.is_none();
        let failed = current.is_some_and(|r| r.is_none());
        // Every row has a fixed height, so whether the list overflows is known before layout.
        let content: f32 = 16. + lines.iter().map(Line::height).sum::<f32>();
        let viewport = content.min(LIST_MAX_H);
        let offset = (-f32::from(p.scroll.offset().y)).clamp(0., content - viewport);
        let bar = Source::Known { viewport, content, offset, scroll: &p.scroll };
        let overflows = crate::scrollbar::overflows(&bar);

        let heading = |text: String| {
            // A 24px block (the 16px body text's line), its 10.5px text on that line's baseline.
            div()
                .relative()
                .h(px(24.))
                .child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .top(px(6.))
                        .text_size(px(10.5))
                        .line_height(px(15.75))
                        .font_weight(FontWeight::SEMIBOLD)
                        .letter_spacing(px(0.525))
                        .text_color(t.ink_3)
                        .whitespace_nowrap()
                        .child(text.to_uppercase()),
                )
                .into_any_element()
        };
        let tint = |tint: Tint| match tint {
            Tint::Ink2 => t.ink_2,
            Tint::Accent => t.accent,
            Tint::Amber => t.amber,
        };
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        for (n, line) in lines.into_iter().enumerate() {
            match line {
                Line::Heading(text) => rows.push(heading(text)),
                Line::NoFolder => rows.push(
                    div()
                        .py(px(32.))
                        .flex()
                        .justify_center()
                        .text_size(px(13.))
                        .line_height(px(19.5))
                        .text_color(t.ink_3)
                        .child(lang.t("没有匹配的文件夹"))
                        .into_any_element(),
                ),
                Line::NoMail(text, pad) => rows.push(
                    div()
                        .py(px(pad))
                        .flex()
                        .justify_center()
                        .text_size(px(13.))
                        .line_height(px(19.5))
                        .text_color(t.ink_3)
                        .child(text)
                        .into_any_element(),
                ),
                Line::Row(choice) => {
                    let key = choice.key();
                    let lit = p.active.as_deref() == Some(key.as_str());
                    let row = match &choice {
                        Choice::Command(c) => self.palette_command_row(t, c, lit, tint(c.tint)),
                        Choice::AllAccounts => {
                            let label = lang.tf("在全部账号中搜索 “{0}”", &[self.palette_query(cx).trim()]);
                            let mut c = Command::new("all", Group::Actions, label, &[], "layers", Run::MovePage);
                            c.shortcut = Some("↵".into());
                            self.palette_command_row(t, &c, lit, t.accent)
                        }
                        Choice::Mail(m) => self.palette_mail_row(t, m, lit, window),
                    };
                    let hover_key = key.clone();
                    rows.push(
                        row.id(("palette-row", n))
                            .on_mouse_move(cx.listener(move |app, _, _, cx| {
                                if let Some(p) = app.palette.as_mut() {
                                    if p.active.as_deref() != Some(hover_key.as_str()) {
                                        p.active = Some(hover_key.clone());
                                        cx.notify();
                                    }
                                }
                            }))
                            .on_click(cx.listener(move |app, _, window, cx| app.palette_choose(choice.clone(), window, cx)))
                            .into_any_element(),
                    );
                }
            }
        }

        let lead: gpui::AnyElement = if p.page == Page::Move {
            div()
                .id("palette-back")
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.))
                .rounded(px(6.))
                .bg(t.wash)
                .py(px(2.))
                .pl(px(4.))
                .pr(px(8.))
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
                .hover(|s| s.text_color(t.ink))
                .child(icon("chevron-left", 14., t.ink_2))
                .child({
                    // As wide as the text exactly; GPUI would round the label up a pixel.
                    let label = lang.t("移动到…");
                    let width = crate::compose::exact::text_width(window, &label, 12., FontWeight::MEDIUM);
                    div()
                        .relative()
                        .flex_none()
                        .child(exact_box(width, 18.))
                        .child(div().absolute().top_0().left_0().whitespace_nowrap().child(label))
                })
                .on_click(cx.listener(|app, _, window, cx| app.palette_switch_page(Page::Root, window, cx)))
                .into_any_element()
        } else {
            icon("search", 16., t.ink_3).into_any_element()
        };
        let header = div()
            .h(px(48.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .border_b_1()
            .border_color(t.border)
            .child(lead)
            .child(div().flex_1().min_w_0().child(p.input.clone()))
            // `animate-spin`, still under Reduce Motion.
            .when(searching && crate::motion::reduced_motion(), |d| d.child(icon("loader2", 14., t.ink_3)))
            .when(searching && !crate::motion::reduced_motion(), |d| {
                // `animate-spin`: a turn a second.
                d.child(gpui::AnimationExt::with_animation(icon("loader2", 14., t.ink_3),
                    "palette-spinner",
                    gpui::Animation::new(std::time::Duration::from_secs(1)).repeat(),
                    |svg, delta| svg.with_transformation(gpui::Transformation::rotate(gpui::percentage(delta))),
                ))
            });
        let failure = failed.then(|| {
            div()
                .mx(px(8.))
                .mt(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .rounded(px(12.))
                .bg(t.wash)
                .px(px(12.))
                .py(px(8.))
                .child(div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_2).child(lang.t("邮件搜索失败")))
                .child(
                    div()
                        .id("palette-retry")
                        .rounded(px(8.))
                        .px(px(10.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink_2)
                        .hover(|s| s.bg(t.wash_strong))
                        .child(lang.t("重试"))
                        .on_click(cx.listener(|app, _, window, cx| app.palette_retry(window, cx))),
                )
        });
        // An overflowing list keeps a 10px scrollbar gutter, yet WebKit lays its rows out as
        // if there were none and scrolls the highlighted row's right edge into view: the rows
        // sit 2px further left (`scrollLeft` 2) and end at the gutter.
        let (pad_l, pad_r) = if overflows { (8. - 2., 0.) } else { (8., 8.) };
        let list = div()
            .id("palette-list")
            .max_h(px(LIST_MAX_H))
            .overflow_y_scroll()
            .track_scroll(&p.scroll)
            .pt(px(8.))
            .pb(px(8.))
            .pl(px(pad_l))
            .pr(px(pad_r + if overflows { GUTTER } else { 0. }))
            .children(rows);
        let footer = div()
            .h(px(32.))
            .flex_none()
            .px(px(16.))
            .border_t_1()
            .border_color(t.border_subtle)
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(11.))
            .line_height(px(16.5))
            .text_color(t.ink_3)
            .child(lang.t("SQLite FTS5 毫秒级本地全文检索"))
            .child(lang.t("↑↓ 选择 · ↵ 打开 · ESC 关闭"));
        let panel = div()
            .id("palette")
            .occlude()
            .relative()
            .top(px(rise))
            .opacity(opacity)
            .w(px(width))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(t.border)
            .bg(t.glass)
            .backdrop_blur(px(22.))
            .backdrop_saturate(1.65)
            .shadow(shadows(&t.modal_shadow))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .children(failure)
            .child(div().relative().child(list).children(scrollbar(t, bar, 0.)))
            .child(footer);
        Some(
            gpui::deferred(
                div()
                    .id("palette-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(16.))
                    .opacity(backdrop)
                    .bg(gpui::rgba(0x0000004d))
                    .backdrop_blur(px(4.))
                    .occlude()
                    .key_context("Palette")
                    .capture_key_down(cx.listener(|app, e: &gpui::KeyDownEvent, window, cx| app.palette_key(e, window, cx)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| app.close_palette(window, cx)))
                    .child(exact_box(0., top))
                    .child(gpui::scaled(scale, panel)),
            )
            .with_priority(4),
        )
    }

    fn palette_command_row(&self, t: &Theme, c: &Command, lit: bool, tint: Rgba) -> gpui::Div {
        let lead: Option<gpui::AnyElement> = match (&c.dot, c.icon) {
            (Some(color), _) => Some(
                div()
                    .mx(px(4.))
                    .size(px(8.))
                    .flex_none()
                    .rounded_full()
                    .bg(parse_hex(color).unwrap_or(t.ink_3))
                    .into_any_element(),
            ),
            (None, Some(name)) => Some(icon(name, 16., tint).into_any_element()),
            (None, None) => None,
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .rounded(px(12.))
            .px(px(12.))
            .py(px(8.))
            .text_size(px(13.))
            .line_height(px(19.5))
            .text_color(t.ink)
            .when(lit, |d| d.bg(t.wash))
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(10.))
                    .children(lead)
                    .child(div().truncate().child(c.label.clone())),
            )
            .when(c.hint.is_some() || c.shortcut.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(t.ink_3)
                        .children(c.hint.clone().map(|h| div().truncate().child(h)))
                        .children(c.shortcut.clone().map(|k| div().font_family(MONO).child(k))),
                )
            })
    }

    fn palette_mail_row(&self, t: &Theme, m: &SearchResultItem, lit: bool, window: &Window) -> gpui::Div {
        let mut snippet = div().flex().min_w_0().overflow_hidden().mt(px(2.)).text_size(px(12.)).line_height(px(18.)).text_color(t.ink_2);
        let parts = marked_parts(&m.highlighted_snippet);
        let last = parts.len().saturating_sub(1);
        for (i, (text, marked)) in parts.into_iter().enumerate() {
            // Each piece as wide as its text exactly: GPUI would round a text box up to a pixel.
            let width = crate::compose::exact::text_width(window, &text, 12., FontWeight::NORMAL);
            let text: SharedString = text.into();
            snippet = snippet.child(if marked {
                // `mark`: `px-0.5 rounded`, its background the 12px font's content area.
                div()
                    .relative()
                    .flex_none()
                    .text_color(t.accent_text)
                    .child(exact_box(width + 4., 18.))
                    .child(div().absolute().left_0().right_0().top(px(2.)).h(px(14.)).rounded(px(4.)).bg(t.accent_soft))
                    .child(div().absolute().top_0().left(px(2.)).whitespace_nowrap().child(text))
                    .into_any_element()
            } else if i == last {
                div().flex_1().min_w_0().truncate().child(text).into_any_element()
            } else {
                div()
                    .relative()
                    .flex_none()
                    .child(exact_box(width, 18.))
                    .child(div().absolute().top_0().left_0().whitespace_nowrap().child(text))
                    .into_any_element()
            });
        }
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .rounded(px(12.))
            .px(px(12.))
            .py(px(8.))
            .when(lit, |d| d.bg(t.accent_soft))
            .child(
                div()
                    .mt(px(6.))
                    .size(px(8.))
                    .flex_none()
                    .rounded_full()
                    .bg(parse_hex(&m.account_color).unwrap_or(t.ink_3)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .h(px(19.5))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .line_height(px(19.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child(m.subject.clone()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(11.))
                                    .line_height(px(16.5))
                                    .text_color(t.ink_3)
                                    .when(m.has_attachments, |d| d.child(icon("paperclip", 12., t.ink_3)))
                                    .child(m.from_name.clone()),
                            ),
                    )
                    .child(snippet),
            )
    }

    /// `--demo palette…`: ⌘K, then a query typed ("palette-mail": "lumen", "palette-command":
    /// "归档").
    pub(super) fn palette_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo == "palette-check" {
            return self.palette_check(window, cx);
        }
        if let Some(query) = demo.strip_prefix("palette-e2e:") {
            return self.palette_end_to_end(query.to_owned(), window, cx);
        }
        self.open_palette(window, cx);
        // At rest from the first frame: a window behind others isn't redrawn, so a screenshot
        // would catch the entrance's first frame.
        if let Some(p) = self.palette.as_mut() {
            p.opened = Instant::now() - Duration::from_secs(2);
        }
        if demo == "palette-move" {
            return self.palette_switch_page(Page::Move, window, cx);
        }
        let typed = match demo {
            "palette-mail" => "lumen",
            "palette-command" => "归档",
            _ => return,
        };
        if let Some(p) = self.palette.as_ref() {
            p.input.update(cx, |input, cx| input.set_text(typed, cx));
        }
        // As if typed: `set_text` doesn't report a change.
        self.palette_changed(window, cx);
        // A window behind others isn't redrawn, so a screenshot would show the first frame:
        // the answer is filled in at once rather than 120ms later.
        if let Some(key) = self.palette_search_key(cx) {
            let req = SearchRequest {
                query: key.1.clone(),
                account_id: key.0.clone(),
                only_unread: false,
                has_attachment: false,
                limit: Some(SEARCH_LIMIT),
            };
            let results = match &self.mailbox.core {
                Some(core) => core.search_messages(&req).map_err(|e| e.to_string()),
                None => Ok(sample_search(&self.mailbox.sample, &self.mailbox.accounts, &req)),
            };
            self.palette_answered(key, results, cx);
        }
    }
}

impl WaftApp {
    fn palette_type(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.palette.as_ref() {
            p.input.update(cx, |input, cx| input.set_text(text, cx));
        }
        self.palette_changed(window, cx);
    }

    fn palette_log_rows(&self, cx: &gpui::App) {
        for line in self.palette_lines(cx) {
            match line {
                Line::Heading(h) => eprintln!("[palette-e2e]   # {h}"),
                Line::Row(Choice::Command(c)) => eprintln!("[palette-e2e]   cmd {}", c.label),
                Line::Row(Choice::Mail(m)) => {
                    eprintln!("[palette-e2e]   mail {} | {} | {:?}", m.thread_id, m.subject, m.highlighted_snippet)
                }
                Line::Row(Choice::AllAccounts) => eprintln!("[palette-e2e]   all-accounts"),
                Line::NoMail(t, _) => eprintln!("[palette-e2e]   {t}"),
                Line::NoFolder => eprintln!("[palette-e2e]   no folder"),
            }
        }
        eprintln!("[palette-e2e]   highlighted {:?}", self.palette.as_ref().and_then(|p| p.active.clone()));
    }

    /// `--demo palette-e2e:<query>` (with `--data-dir`): ⌘K, the query typed and Enter pressed
    /// at once, before the search answers, so the first result opens when it does; then ⌘K
    /// again, the query, the results listed, ↓ and Enter. Each step is printed.
    fn palette_end_to_end(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        eprintln!("[palette-e2e] selected before: {:?}", self.selected);
        self.open_palette(window, cx);
        self.palette_type(&query, window, cx);
        self.palette_event(&InputEvent::Enter, window, cx);
        eprintln!(
            "[palette-e2e] typed {query:?} and pressed Enter; waiting: {:?}; settings open: {} on {:?}",
            self.palette.as_ref().and_then(|p| p.pending_enter.clone()),
            self.settings.open,
            self.settings.page
        );
        if self.settings.open {
            self.close_settings(window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                eprintln!("[palette-e2e] palette open: {}; selected: {:?}", app.palette.is_some(), app.selected);
                app.open_palette(window, cx);
                app.palette_type(&query, window, cx);
            });
            cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                eprintln!("[palette-e2e] rows for {query:?}:");
                app.palette_log_rows(cx);
                app.palette_event(&InputEvent::Down, window, cx);
                eprintln!("[palette-e2e] after Down: {:?}", app.palette.as_ref().and_then(|p| p.active.clone()));
                app.palette_event(&InputEvent::Enter, window, cx);
                eprintln!("[palette-e2e] after Enter: palette open: {}; selected: {:?}", app.palette.is_some(), app.selected);
            });
            // A hit opens once it has been read in the background (app/detail.rs).
            cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
            let _ = this.update(cx, |app, _| eprintln!("[palette-e2e] once read: selected: {:?}", app.selected));
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(id: &str, label: &str, terms: &[&str]) -> Command {
        Command::new(id, Group::Actions, label.to_owned(), terms, "inbox", Run::Folder("inbox"))
    }

    #[test]
    fn normalize_drops_spaces_and_punctuation() {
        assert_eq!(normalize("设置：快捷键"), "设置快捷键");
        assert_eq!(normalize("设置 快捷"), "设置快捷");
        assert_eq!(normalize("AI 与安全"), "ai与安全");
        assert_eq!(normalize("Move to…"), "moveto");
        assert_eq!(normalize("a+b=c $5 ©"), "abc5");
        assert_eq!(normalize("　全角\u{feff}空格"), "全角空格");
    }

    #[test]
    fn scores_follow_the_app() {
        // Whole, start, word start, inside (three letters or more, or not ASCII).
        assert_eq!(match_score("inbox", &["Inbox"]), 4);
        assert_eq!(match_score("in", &["Inbox"]), 3);
        assert_eq!(match_score("mail", &["new mail"]), 2);
        assert_eq!(match_score("ox", &["inbox"]), 0);
        assert_eq!(match_score("box", &["inbox"]), 1);
        assert_eq!(match_score("快捷", &["设置：快捷键"]), 2);
        assert_eq!(match_score("捷键", &["设置快捷键"]), 1);
        assert_eq!(match_score("x", &["", "x"]), 4);
    }

    #[test]
    fn filtering_ranks_then_keeps_order() {
        let commands = vec![
            command("a", "稍后处理…", &["稍后处理", "snooze"]),
            command("b", "收件箱", &["收件箱", "inbox", "sjx"]),
            command("c", "稍后处理", &["稍后处理", "snoozed"]),
        ];
        assert_eq!(filter_commands(&commands, "  "), vec![0, 1, 2]);
        // Both are whole matches of 稍后处理 (after the … goes): the usual order.
        assert_eq!(filter_commands(&commands, "稍后处理"), vec![0, 2]);
        // "snoozed" is whole for c, only a start for a.
        assert_eq!(filter_commands(&commands, "snoozed"), vec![2]);
        assert_eq!(filter_commands(&commands, "snooze"), vec![0, 2]);
        assert_eq!(filter_commands(&commands, "sjx"), vec![1]);
        assert_eq!(filter_commands(&commands, "…"), Vec::<usize>::new());
    }

    #[test]
    fn account_restore_and_keyless_translation_are_searchable() {
        for (tab, queries) in [
            ("accounts", &["WebDAV", "iCloud", "恢复邮箱", "邮箱排序", "reorder", "backup", "szzh"][..]),
            ("translation", &["免费翻译", "免密钥", "Google Translate", "szfy"][..]),
        ] {
            let (_, _, _, terms) = SETTINGS_PAGES.iter().find(|p| p.0 == tab).unwrap();
            let terms = settings_terms(terms);
            let texts: Vec<_> = terms.iter().map(String::as_str).collect();
            for query in queries {
                assert_eq!(match_score(&normalize(query), &texts), 4, "{query} missing from {tab}");
            }
        }
    }

    #[test]
    fn settings_pages_have_the_generated_words() {
        let terms = settings_terms(&["快捷键", "键盘", "shortcuts", "keyboard", "hotkeys", "kjj"]);
        for word in ["设置快捷键", "快捷键设置", "settings shortcuts", "settings keyboard", "settings kjj", "szkjj"] {
            assert!(terms.iter().any(|t| t == word), "{word} missing from {terms:?}");
        }
        let ai = settings_terms(SETTINGS_PAGES[4].3);
        // "AI 与安全" has capitals and Chinese: no "settings" form for it.
        assert!(!ai.iter().any(|t| t == "settings AI 与安全"));
        assert!(ai.iter().any(|t| t == "szaiyaq"));
    }

    #[test]
    fn keys_move_as_cmdk_moves() {
        let none = gpui::Modifiers::default();
        let ctrl = gpui::Modifiers { control: true, ..none };
        let cmd = gpui::Modifiers { platform: true, ..none };
        let alt = gpui::Modifiers { alt: true, ..none };
        let shift = gpui::Modifiers { shift: true, ..none };
        assert_eq!(nav_for("down", none), Some(Nav::Step(1)));
        assert_eq!(nav_for("down", shift), Some(Nav::Step(1)));
        assert_eq!(nav_for("j", ctrl), Some(Nav::Step(1)));
        assert_eq!(nav_for("n", ctrl), Some(Nav::Step(1)));
        assert_eq!(nav_for("p", ctrl), Some(Nav::Step(-1)));
        assert_eq!(nav_for("k", ctrl), Some(Nav::Step(-1)));
        assert_eq!(nav_for("j", none), None);
        assert_eq!(nav_for("down", cmd), Some(Nav::Last));
        assert_eq!(nav_for("up", cmd), Some(Nav::First));
        assert_eq!(nav_for("down", alt), Some(Nav::Group(1)));
        assert_eq!(nav_for("up", alt), Some(Nav::Group(-1)));
        assert_eq!((nav_for("home", none), nav_for("end", none)), (Some(Nav::First), Some(Nav::Last)));
        assert_eq!(nav_for("left", none), None);

        // Two groups of two, then 在全部账号中搜索 in none.
        let rows = [Some(1), Some(1), Some(2), Some(2), None];
        assert_eq!(nav_target(&rows, None, Nav::Step(1)), Some(0));
        assert_eq!(nav_target(&rows, None, Nav::Step(-1)), None);
        assert_eq!(nav_target(&rows, Some(4), Nav::Step(1)), None);
        assert_eq!(nav_target(&rows, Some(0), Nav::Step(-1)), None);
        assert_eq!(nav_target(&rows, Some(2), Nav::Last), Some(4));
        assert_eq!(nav_target(&rows, Some(2), Nav::First), Some(0));
        assert_eq!(nav_target(&rows, Some(0), Nav::Group(1)), Some(2));
        assert_eq!(nav_target(&rows, Some(3), Nav::Group(-1)), Some(0));
        // No group further on: one row.
        assert_eq!(nav_target(&rows, Some(2), Nav::Group(1)), Some(3));
        assert_eq!(nav_target(&rows, Some(1), Nav::Group(-1)), Some(0));
        // Outside a group: one row.
        assert_eq!(nav_target(&rows, Some(4), Nav::Group(-1)), Some(3));
        assert_eq!(nav_target(&[], None, Nav::Last), None);
    }

    #[test]
    fn it_comes_and_goes_as_the_app_animates_it() {
        let t0 = Instant::now();
        let at = |ms: u64, from: Instant| from + Duration::from_millis(ms);
        let rest = |backdrop, opacity, offset, scale| Presence { backdrop, opacity, offset, scale, moving: false };
        let p = presence(t0, None, t0);
        assert!(p.backdrop == 0. && p.opacity == 0. && p.offset == -8. && p.scale == 0.97 && p.moving);
        let p = presence(t0, None, at(70, t0));
        assert!(p.backdrop > 0. && p.backdrop < 1. && p.opacity > 0. && p.offset > -8. && p.offset < 0. && p.scale > 0.97 && p.scale < 1. && p.moving, "{p:?}");
        // At rest: exactly 1, so the panel is drawn as without the transform.
        assert_eq!(presence(t0, None, at(2000, t0)), rest(1., 1., 0., 1.));
        let closed = at(2000, t0);
        let p = presence(t0, Some(closed), at(70, closed));
        assert!(p.backdrop < 1. && p.opacity < 1. && p.offset < 0. && p.offset > -6. && p.scale < 1. && p.scale > 0.97 && p.moving, "{p:?}");
        assert_eq!(presence(t0, Some(closed), at(2000, closed)), rest(0., 0., -6., 0.97));
        // Reduce Motion: the offset and the scale jump, the opacities still move.
        crate::motion::with_reduced_motion(true, || {
            let p = presence(t0, None, at(40, t0));
            assert!(p.offset == 0. && p.scale == 1. && p.backdrop > 0. && p.backdrop < 1. && p.opacity > 0. && p.opacity < 1. && p.moving, "{p:?}");
        });
    }

    #[test]
    fn a_faded_palette_cannot_intercept_the_next_dialogs_clicks() {
        let opened = Instant::now();
        let closed = opened + Duration::from_secs(2);
        let faded = closed + TRANSITION_FAST.duration;
        // A newly opened palette starts transparent too, but needs its first frame.
        assert!(palette_frame(opened, None, opened).is_some());
        assert!(palette_frame(opened, Some(closed), closed + TRANSITION_FAST.duration / 2).is_some());
        assert!(presence(opened, Some(closed), faded).moving);
        assert!(palette_frame(opened, Some(closed), faded).is_none());
        assert!(palette_frame(opened, None, faded).is_some());
    }

    #[test]
    fn marks_split_out() {
        assert_eq!(
            marked_parts("Thank you \u{1}Lumen\u{2} Cloud \u{1}x\u{2}"),
            vec![("Thank you ".into(), false), ("Lumen".into(), true), (" Cloud ".into(), false), ("x".into(), true)]
        );
        assert_eq!(marked_parts("plain"), vec![("plain".into(), false)]);
        assert_eq!(
            marked_parts("物流\r\n您的\u{1}包裹\u{2}已\n发货"),
            vec![("物流 您的".into(), false), ("包裹".into(), true), ("已 发货".into(), false)]
        );
        // An unclosed mark is left as text.
        assert_eq!(marked_parts("a\u{1}b"), vec![("a\u{1}b".into(), false)]);
    }

    #[test]
    fn sample_search_marks_the_snippet() {
        let thread = Thread {
            id: "t1".into(),
            account_id: "a".into(),
            sender_name: "Lumen Cloud".into(),
            sender_email: "billing@lumen.example".into(),
            subject: "Your plan".into(),
            snippet: "Thank you for being a Lumen customer".into(),
            date_ms: 1,
            unread: false,
            starred: false,
            attachments: false,
            message_count: 1,
            labels: vec![],
            otp: None,
            body: crate::model::BodySource::Stored,
            folder: "inbox".into(),
            snooze_until: None,
            previous_folder: None,
            is_draft: false,
            folder_id: "a:inbox".into(),
            archived: false,
            needs_reply: false,
            triage_category: None,
            security_risk: None,
            answered: false,
        };
        let req = SearchRequest { query: "lumen".into(), account_id: None, only_unread: false, has_attachment: false, limit: Some(20) };
        let found = sample_search(std::slice::from_ref(&thread), &[], &req);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].highlighted_snippet, "Thank you for being a \u{1}Lumen\u{2} customer");
        let other = SearchRequest { account_id: Some("b".into()), ..req };
        assert!(sample_search(&[thread], &[], &other).is_empty());
    }
}
