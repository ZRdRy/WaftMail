//! The sidebar (Sidebar.tsx): the account switcher in the header, the system folders, and
//! 文件夹 / 标签. With one mailbox shown its labels are one tree under a heading; with all of
//! several mailboxes shown, each mailbox's tree sits under a closed 文件夹 / 标签. A label's
//! right-click menu sets its colour, hides a system label, renames or deletes it, and hidden
//! labels wait under 已隐藏的标签. Conversations dragged from the list drop on the Inbox, the
//! archive, the Trash or a label (src/lib/threadDrag.ts).
//!
//! Sizes are the React ones (`Sidebar.tsx`, measured in WebKit at 1x): 30px rows 2px apart,
//! labels indented 14px a level (at most five), the account popover 256px wide 6px below its
//! button, the label menu 192px at the pointer, the rename dialog 380px in the middle.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, ease_out_quint, point, prelude::*, px, Animation, AnimationExt, AnyElement, Bounds, ClickEvent, Context,
    CursorStyle, DispatchPhase, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba, ScrollHandle, SharedString, Subscription, Window,
};

use super::confirm::ConfirmState;
use super::mailbox_order::OrderList;
use super::{settings, toast, MenuAction, ThemeChoice, WaftApp, SYSTEM_FOLDERS};
use crate::compose::input::{InputEvent, InputStyle, TextInput};
use crate::model::{Account, Folder, ThreadAction};
use crate::move_targets::{folder_segments, Destination, Target};
use crate::scrollbar::{gutter_px, scrollbar, Source};
use crate::theme::{parse_hex, shadows, Shadow, Theme};
use crate::motion::{Spring, Transition, Tween, EASE_APPLE, EASE_TAILWIND, SPRING_SNAPPY};

/// `transition-transform` (Tailwind's 150ms and ease).
const SWATCH_TWEEN: Tween = Tween { duration: Duration::from_millis(150), ease: EASE_TAILWIND };
use crate::widgets::{dialog_button, equal_buttons, icon, icon_pill, labels_width, tabular_nums, DialogButton, Hairline};

/// Where the folded label branches are kept (`waftmail.collapsedLabels` in the WebView's
/// localStorage): a JSON array of their keys.
const COLLAPSED_KEY: &str = "collapsedLabels";

/// `LABEL_COLORS`: the colours a label's menu offers.
const LABEL_COLORS: [&str; 7] = ["#0088FF", "#16A34A", "#F59E0B", "#8E4EC6", "#E5484D", "#0D9488", ""];

/// A press on a list row becomes a drag once the pointer has moved this far (`THRESHOLD`).
pub(super) const DRAG_THRESHOLD: f32 = 5.;
/// After a drag the row's click is ignored for this long (`suppressClickUntil`).
const CLICK_GRACE: Duration = Duration::from_millis(350);

/// The account popover (`w-64 p-1.5`, `sideOffset={6}` below its button).
const POPOVER_W: f32 = 256.;
/// Where the account button ends: the 52px title bar, then `py-1.5` around a 16.25px name,
/// `mt-0.5` and a 13.125px address.
const TRIGGER_BOTTOM: f32 = 52. + 6. + 16.25 + 2. + 13.125 + 6.;
/// Windows and Linux draw their own title bar above the window, so the header's first row
/// holds the account button and the toggle side by side (index.css,
/// `:root:is([data-window-platform="windows"], [data-window-platform="linux"])
/// .waftmail-sidebar-header`: `"account toggle" 52px`, `column-gap: 4px`, no bottom padding;
/// folded, `"toggle" 52px "account" auto` with 8px below).
const TITLE_BAR_APART: bool = cfg!(not(target_os = "macos"));

/// Where the account button ends, for its popover: on Windows and Linux centred in the 52px
/// row, or below the toggle's row when folded (a 32px button). Folded on macOS, below the
/// window buttons' row, the toggle's and 8px, the button only its 20px icon in `py-1.5`.
fn trigger_bottom(collapsed: bool) -> f32 {
    const BUTTON: f32 = 6. + 16.25 + 2. + 13.125 + 6.;
    match (TITLE_BAR_APART, collapsed) {
        (false, false) => TRIGGER_BOTTOM,
        (false, true) => 52. + 32. + 8. + 6. + 20. + 6.,
        (true, false) => (52. - BUTTON) / 2. + BUTTON,
        (true, true) => 52. + 32.,
    }
}
/// A label's menu (`w-48 p-1.5`, 1px border): 选择标签颜色 (`py-1` 11px), the colours
/// (`py-1.5` around 16px), a line (`my-1`), and each item (`py-1.5` 12.5px).
const LABEL_MENU_W: f32 = 192.;
const LABEL_MENU_CHROME: f32 = 14.;
const LABEL_MENU_HEAD: f32 = 24.5 + 28.;
const LABEL_MENU_LINE: f32 = 9.;
const LABEL_MENU_ITEM: f32 = 30.75;
/// 设置's key in its tooltip (`PRIMARY_MODIFIER + ","`).
const SETTINGS_KEY: &str = if cfg!(target_os = "macos") { "⌘," } else { "Ctrl+," };
/// The rename dialog (`max-w-[380px]` in a `p-4` overlay).
const RENAME_W: f32 = 380.;

/// The `sidebar-tree` demos' extra labels for Alex Chen's Gmail (ui-reference/main-window.tsx
/// `TREE_FOLDERS`): nested Gmail labels, a system label and a hidden one. Name, unread,
/// total, colour, system, hidden.
const TREE_FOLDERS: [(&str, u32, u32, Option<&str>, bool, bool); 6] = [
    ("工作", 0, 2, None, false, false),
    ("工作/客户", 2, 5, Some("#0088FF"), false, false),
    ("工作/客户/2026", 0, 1, None, false, false),
    ("工作/周报", 0, 3, None, false, false),
    ("重要", 1, 4, None, true, false),
    ("社交", 0, 9, None, true, true),
];

/// What the sidebar's menu items and dialogs do once chosen or confirmed.
#[derive(Clone, Debug)]
pub(crate) enum SidebarAction {
    /// `selectAccount`: one mailbox, or all of them.
    SelectAccount(Option<String>),
    CreateFolder(String),
    /// 删除标签 / 删除文件夹, confirmed.
    DeleteLabel(String),
}

/// A sidebar row that takes dropped conversations (`data-drop-role`, `data-drop-folder`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DropTarget {
    /// The Inbox, the archive or the Trash.
    Role(&'static str),
    /// A label or folder: its id, its mailbox and the name the move's toast uses (`folderPath`).
    Folder { id: String, account: String, name: String },
}

/// A press on a list row, and once it has moved far enough, a drag.
struct Drag {
    ids: Vec<String>,
    from: Point<Pixels>,
    at: Point<Pixels>,
    active: bool,
}

/// A label's right-click menu.
struct LabelMenu {
    folder: String,
    at: Point<Pixels>,
    highlighted: Option<usize>,
    focus: FocusHandle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LabelItem {
    Hide,
    CreateChild,
    Rename,
    Delete,
}

#[derive(Clone)]
pub(super) struct FolderParent {
    id: String,
    path: Vec<String>,
}

#[derive(Clone)]
pub(super) enum FolderTarget {
    Create { account: String, parent: Option<FolderParent> },
    Rename { folder: String },
}

struct Rename {
    target: FolderTarget,
    input: Entity<TextInput>,
    error: Option<String>,
    _events: Subscription,
}

/// One row of a label tree (`labelRows`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LabelRow {
    pub key: String,
    pub label: String,
    /// The folder's id; `None` for a path segment no folder stands for.
    pub folder: Option<String>,
    pub depth: usize,
    pub has_children: bool,
}

pub(crate) struct SidebarState {
    /// `activeAccountId`: the mailbox the window shows, or all of them.
    pub active_account: Option<String>,
    /// `activeFolderId` while a label or folder is open (`activeFolderRole` "label").
    pub label: Option<String>,
    /// `collapsedLabels`, in the order they were folded.
    collapsed: Vec<String>,
    /// The `<details>` opened: 文件夹 / 标签 in the unified view, each mailbox in it, and
    /// 已隐藏的标签 of each list ("" for the single list).
    folders_open: bool,
    accounts_open: HashSet<String>,
    hidden_open: HashSet<String>,
    /// The account popover, open, with its focus.
    account_menu: Option<FocusHandle>,
    /// Where the press that closed the popover was, so a press on its button closes it only.
    dismissed_at: Option<Point<Pixels>>,
    label_menu: Option<LabelMenu>,
    rename: Option<Rename>,
    /// `labelBusy`: a rename or delete is under way.
    busy: bool,
    drag: Option<Drag>,
    /// The row under the pointer that would take the dragged conversations.
    over: Option<DropTarget>,
    drag_ended: Option<Instant>,
    scroll: ScrollHandle,
    /// The account popover's, when it is taller than the window.
    pub(super) menu_scroll: ScrollHandle,
    /// Screenshots: popovers appear at once rather than popping in.
    still: bool,
    /// The account popover's focused item (Radix focuses the first as it opens): its index
    /// in `account_menu_items`, None once Tab took the focus out of the page.
    menu_focus: Option<usize>,
    /// The open folder's pill, which moves from row to row (`layoutId`, `FolderPill`).
    pill: FolderPill,
    /// The header's name and address fading in as the sidebar unfolds: when they began.
    title_in: Cell<Option<Instant>>,
    was_collapsed: Cell<Option<bool>>,
    /// 切换主题's icon: the theme it shows, and the one leaving with when it changed.
    theme_icon: Cell<Option<(ThemeChoice, Option<(ThemeChoice, Instant)>)>>,
    /// The icon's last turn, from and to, and when it began (for the e2e: a slow machine may
    /// draw no frame while it turns).
    theme_turned: Cell<Option<(ThemeChoice, ThemeChoice, Instant)>>,
    /// The label menu's colours growing under the pointer (0 → 1 each).
    swatches: Cell<[Transition; LABEL_COLORS.len()]>,
}

/// `<motion.span layoutId="waftmail-folder-pill" transition={SPRING_SNAPPY}>`: the open
/// folder's background. When another folder opens it moves there from where it was, its
/// left, top and width on springs (Reduce Motion puts it there at once).
#[derive(Default)]
pub(crate) struct FolderPill {
    /// The row it is in (`pill_key`).
    key: RefCell<Option<String>>,
    /// Its offset from that row: x, y and width, on springs towards 0.
    springs: Cell<Option<[Spring; 3]>>,
    /// The offsets this frame.
    now: Cell<(f32, f32, f32)>,
    /// Every row's bounds as last laid out, by key.
    rows: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// When it last set off for another row and the offsets it set off from (for the e2e,
    /// which can't count on drawing a frame near that moment on a slow machine).
    set_off: Cell<Option<(Instant, (f32, f32, f32))>>,
}

impl FolderPill {
    /// The pill in `key`'s row at `now`: when it was in another row it sets off from there.
    /// True while it moves.
    fn follow(&self, key: &str, now: Instant) -> bool {
        let before = self.key.replace(Some(key.to_owned()));
        if let Some(before) = before.filter(|b| b != key) {
            let rows = self.rows.borrow();
            let (dx, dy, dw) = self.at(now);
            self.springs.set(match (rows.get(&before), rows.get(key)) {
                (Some(old), Some(new)) => {
                    let from = [
                        f32::from(old.origin.x - new.origin.x) + dx,
                        f32::from(old.origin.y - new.origin.y) + dy,
                        f32::from(old.size.width - new.size.width) + dw,
                    ];
                    self.set_off.set(Some((now, (from[0], from[1], from[2]))));
                    Some(from.map(|v| {
                        let mut spring = Spring::at_rest(SPRING_SNAPPY, v);
                        spring.retarget(0., now);
                        spring
                    }))
                }
                // A row not drawn before: it appears where it is.
                _ => None,
            });
        }
        let moving = self.springs.get().is_some_and(|s| s.iter().any(|s| !s.sample(now).2));
        self.now.set(self.at(now));
        moving
    }

    fn at(&self, now: Instant) -> (f32, f32, f32) {
        match self.springs.get() {
            Some([x, y, w]) => (x.sample(now).0, y.sample(now).0, w.sample(now).0),
            None => (0., 0., 0.),
        }
    }

    /// The pill in its row: `absolute inset-0 -z-10` moved by the offsets.
    fn draw(&self, radius: f32, bg: Rgba, shadow: Option<Vec<gpui::BoxShadow>>) -> gpui::Div {
        let (dx, dy, dw) = self.now.get();
        div()
            .absolute()
            .left(px(dx))
            .top(px(dy))
            .bottom(px(-dy))
            .right(px(-(dx + dw)))
            .rounded(px(radius))
            .bg(bg)
            .when_some(shadow, |d, s| d.shadow(s))
    }

    /// Notes `key`'s row's bounds as it is laid out.
    fn probe(&self, key: String) -> impl IntoElement {
        let rows = self.rows.clone();
        canvas(move |bounds, _, _| {
            rows.borrow_mut().insert(key, bounds);
        }, |_, _, _, _| {})
        .absolute()
        .inset_0()
    }

    /// A row's bounds as last laid out (for the e2e).
    pub(crate) fn row(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.rows.borrow().get(key).copied()
    }

    /// Where the pill is now, for the e2e: its row and its offsets.
    pub(crate) fn state(&self) -> (Option<String>, (f32, f32, f32)) {
        (self.key.borrow().clone(), self.at(Instant::now()))
    }

    /// When it last set off and from where, and where its springs put it at that moment.
    pub(crate) fn set_off(&self) -> Option<(Instant, (f32, f32, f32), (f32, f32, f32))> {
        self.set_off.get().map(|(at, from)| (at, from, self.at(at)))
    }
}

/// For the e2e (app/columns_e2e.rs).
impl SidebarState {
    pub(crate) fn pill_row(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.pill.row(key)
    }

    pub(crate) fn pill_state(&self) -> (Option<String>, (f32, f32, f32)) {
        self.pill.state()
    }

    pub(crate) fn pill_set_off(&self) -> Option<(Instant, (f32, f32, f32), (f32, f32, f32))> {
        self.pill.set_off()
    }

    /// 切换主题's icon is turning.
    pub(crate) fn theme_turning(&self) -> bool {
        self.theme_icon.get().is_some_and(|(_, leaving)| leaving.is_some())
    }

    /// 切换主题's icon's last turn: from, to, and when it began.
    pub(crate) fn theme_turned(&self) -> Option<(ThemeChoice, ThemeChoice, Instant)> {
        self.theme_turned.get()
    }

    pub(crate) fn account_menu_open(&self) -> bool {
        self.account_menu.is_some()
    }

    pub(super) fn account_menu_focus(&self) -> Option<&FocusHandle> {
        self.account_menu.as_ref()
    }

    /// A label menu colour's size now (1 to 1.1).
    pub(crate) fn swatch_scale(&self, ix: usize) -> f32 {
        1. + 0.1 * self.swatches.get()[ix].sample(Instant::now()).0
    }
}

impl SidebarState {
    pub fn new() -> SidebarState {
        SidebarState {
            active_account: None,
            label: None,
            collapsed: Vec::new(),
            folders_open: false,
            accounts_open: HashSet::new(),
            hidden_open: HashSet::new(),
            account_menu: None,
            dismissed_at: None,
            label_menu: None,
            rename: None,
            busy: false,
            drag: None,
            over: None,
            drag_ended: None,
            scroll: ScrollHandle::new(),
            menu_scroll: ScrollHandle::new(),
            still: false,
            menu_focus: None,
            pill: Default::default(),
            title_in: Cell::new(None),
            was_collapsed: Cell::new(None),
            theme_icon: Cell::new(None),
            theme_turned: Cell::new(None),
            swatches: Cell::new([Transition::at_rest(SWATCH_TWEEN, 0.); LABEL_COLORS.len()]),
        }
    }
}

/// The default folder and its server counterpart can both carry the same account-wide count.
pub(super) fn sidebar_count(folders: &[Folder], role: &str, account: Option<&str>) -> u32 {
    let mut counted = HashSet::new();
    folders.iter()
        .filter(|f| f.role == role && account.is_none_or(|id| id == f.account_id))
        .filter(|f| counted.insert(f.account_id.as_str()))
        .map(|f| if role == "drafts" { f.total } else { f.unread })
        .sum()
}

// ---------------------------------------------------------------------- the tree

/// `folderPath`: the path the server lists, else the IMAP path, else the name.
pub(crate) fn folder_path(folder: &Folder) -> String {
    match (&folder.path_segments, &folder.imap_path) {
        (Some(path), _) => path.join(" › "),
        (None, Some(path)) => path.clone(),
        (None, None) => folder.name.clone(),
    }
}

struct Node {
    key: String,
    label: String,
    folder: Option<String>,
    children: Vec<Node>,
}

/// `roots.set(key, node)`: replaced where it is, else added last (a JavaScript Map).
fn set_node(level: &mut Vec<Node>, node: Node) {
    match level.iter_mut().find(|n| n.key == node.key) {
        Some(slot) => *slot = node,
        None => level.push(node),
    }
}

/// `labelRows`: the label tree, depth first, without the branches under folded keys. A system
/// label, or a folder without a listed path in a mailbox that doesn't use Gmail labels, is a
/// row of its own; anything else is placed by its path (`folderSegments`), keyed by
/// `JSON.stringify([accountId, ...segments])`, with rows for path segments no folder stands
/// for. A second folder with the same path shows at the top under its full path.
pub(crate) fn label_rows(folders: &[&Folder], accounts: &[Account], collapsed: &[String]) -> Vec<LabelRow> {
    let gmail: HashSet<&str> = accounts.iter().filter(|a| a.gmail_labels).map(|a| a.id.as_str()).collect();
    let mut roots: Vec<Node> = Vec::new();
    for folder in folders {
        let is_gmail = gmail.contains(folder.account_id.as_str());
        if folder.is_system || (folder.path_segments.is_none() && !is_gmail) {
            let node = Node { key: folder.id.clone(), label: folder.name.clone(), folder: Some(folder.id.clone()), children: Vec::new() };
            set_node(&mut roots, node);
            continue;
        }
        let segments = folder_segments(folder, is_gmail);
        let mut path = vec![folder.account_id.clone()];
        let mut duplicate = false;
        let mut level = &mut roots;
        for (i, segment) in segments.iter().enumerate() {
            path.push(segment.clone());
            let key = serde_json::to_string(&path).unwrap_or_default();
            let ix = match level.iter().position(|n| n.key == key) {
                Some(ix) => ix,
                None => {
                    level.push(Node { key, label: segment.clone(), folder: None, children: Vec::new() });
                    level.len() - 1
                }
            };
            if i + 1 == segments.len() {
                let node = &mut level[ix];
                if node.folder.is_some() {
                    duplicate = true;
                } else {
                    node.folder = Some(folder.id.clone());
                }
                break;
            }
            level = &mut level[ix].children;
        }
        if duplicate {
            let node = Node { key: folder.id.clone(), label: folder_path(folder), folder: Some(folder.id.clone()), children: Vec::new() };
            set_node(&mut roots, node);
        }
    }
    fn visit(nodes: &[Node], depth: usize, collapsed: &[String], rows: &mut Vec<LabelRow>) {
        for node in nodes {
            let has_children = !node.children.is_empty();
            rows.push(LabelRow { key: node.key.clone(), label: node.label.clone(), folder: node.folder.clone(), depth, has_children });
            if has_children && !collapsed.contains(&node.key) {
                visit(&node.children, depth + 1, collapsed, rows);
            }
        }
    }
    let mut rows = Vec::new();
    visit(&roots, 0, collapsed, &mut rows);
    rows
}

/// `mailboxGroups`: the mailboxes by the group the user gave them, in the order the groups
/// first appear, those without a group first.
pub(crate) fn mailbox_groups(accounts: &[Account]) -> Vec<(String, Vec<&Account>)> {
    let mut groups: Vec<(String, Vec<&Account>)> = Vec::new();
    for account in accounts {
        match groups.iter_mut().find(|(g, _)| *g == account.group) {
            Some((_, members)) => members.push(account),
            None => groups.push((account.group.clone(), vec![account])),
        }
    }
    groups.sort_by_key(|(g, _)| !g.is_empty());
    groups
}

/// `accepts`: whether a row would take these conversations. The Inbox takes them when one is
/// elsewhere, the archive when one isn't archived, the Trash when one isn't in it; a label
/// when they all come from its mailbox and one isn't filed there.
pub(crate) fn accepts(target: &DropTarget, threads: &[Target]) -> bool {
    match target {
        DropTarget::Role("inbox") => threads.iter().any(|t| t.is_trash || t.is_spam || !t.in_inbox),
        DropTarget::Role("archive") => threads.iter().any(|t| t.is_trash || t.is_spam || !t.is_archived),
        DropTarget::Role("trash") => threads.iter().any(|t| !t.is_trash),
        DropTarget::Role(_) => false,
        DropTarget::Folder { id, account, .. } => {
            threads.iter().all(|t| &t.account_id == account) && threads.iter().any(|t| &t.folder_id != id)
        }
    }
}

/// The saved `collapsedLabels`: the strings of a JSON array, anything else ignored.
fn parse_collapsed(saved: &str) -> Vec<String> {
    match serde_json::from_str::<serde_json::Value>(saved) {
        Ok(serde_json::Value::Array(items)) => {
            let mut keys: Vec<String> = Vec::new();
            for item in items {
                if let serde_json::Value::String(key) = item {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
            keys
        }
        _ => Vec::new(),
    }
}

/// `--waftmail-shadow-md`, under the dragged conversation or mailbox.
pub(super) fn shadow_md(t: &Theme) -> [Shadow; 2] {
    if t.dark {
        [
            Shadow(0., 10., 28., 0., Rgba { r: 0., g: 0., b: 0., a: 0.40 }, false),
            Shadow(0., 0., 0., 0.5, Rgba { r: 1., g: 1., b: 1., a: 0.08 }, true),
        ]
    } else {
        let ink = |a| Rgba { r: 15. / 255., g: 18. / 255., b: 28. / 255., a };
        [Shadow(0., 8., 24., 0., ink(0.08), false), Shadow(0., 0., 0., 0.5, ink(0.06), false)]
    }
}

/// `ring-1 ring-[var(--waftmail-accent)]/45` around a row that would take a drop.
fn drop_ring(t: &Theme, radius: f32) -> gpui::Div {
    div()
        .absolute()
        .top(px(-1.))
        .left(px(-1.))
        .right(px(-1.))
        .bottom(px(-1.))
        .rounded(px(radius + 1.))
        .border_1()
        .border_color(Theme::alpha(t.accent, 0.45))
}

impl WaftApp {
    // ------------------------------------------------------------------ state

    /// The folded labels and the mailbox shown, as saved by an earlier run (read before the
    /// first frame, so the window opens on them).
    pub(super) fn load_sidebar(&mut self) {
        let Some(core) = self.mailbox.core.clone() else { return };
        if let Some(saved) = core.ui_value(COLLAPSED_KEY).ok().flatten() {
            self.sidebar.collapsed = parse_collapsed(&saved);
        }
        // The mailbox shown is not kept between runs: React starts on 全部邮箱 and carries the
        // active account over only when it rebuilds a released window (`releasedView.ts`),
        // which the native window never needs to.
    }

    fn save_ui_value(&self, key: &'static str, value: String, _cx: &mut Context<Self>) {
        // As `localStorage.setItem`: reads back at once, written in order on another thread
        // through the app's own write connection (so it can no longer make the next change to
        // the mail fail as "database is locked"; see db_writer.rs in waftmail-core).
        if let Some(core) = &self.mailbox.core {
            core.save_ui_value(key, &value);
        }
    }

    /// `currentAccount`: the mailbox shown, or the only one there is.
    fn current_account(&self) -> Option<&Account> {
        match &self.sidebar.active_account {
            Some(id) => self.mailbox.account(id),
            None if self.mailbox.accounts.len() == 1 => self.mailbox.accounts.first(),
            None => None,
        }
    }

    /// `unifiedLabels`: all of several mailboxes are shown, so each has its own tree.
    fn unified_labels(&self) -> bool {
        self.sidebar.active_account.is_none() && self.mailbox.accounts.len() > 1
    }

    /// The `<summary>`s drawn, in document order, the only keyboard stops in the sidebar
    /// (app/multiselect.rs `TabStop`): "" for 文件夹 / 标签, then while it's open each mailbox
    /// with labels by its account id.
    pub(super) fn label_summaries(&self) -> Vec<String> {
        let has_labels = |account: &str| self.mailbox.folders.iter().any(|f| f.role == "label" && f.account_id == account);
        if self.sidebar_collapsed || !self.unified_labels() || !self.mailbox.accounts.iter().any(|a| has_labels(&a.id) || self.can_create_folder(a)) {
            return Vec::new();
        }
        let mut keys = vec![String::new()];
        if self.sidebar.folders_open {
            keys.extend(self.mailbox.accounts.iter().filter(|a| has_labels(&a.id) || self.can_create_folder(a)).map(|a| a.id.clone()));
        }
        keys
    }

    /// Opens or closes the `<details>` of a summary of [`Self::label_summaries`].
    pub(super) fn toggle_summary(&mut self, key: &str) {
        if key.is_empty() {
            self.sidebar.folders_open = !self.sidebar.folders_open;
        } else if !self.sidebar.accounts_open.remove(key) {
            self.sidebar.accounts_open.insert(key.to_owned());
        }
    }

    /// The row the folder pill is in: the open label's, else the open system folder's (or
    /// 待办事项's).
    fn pill_key(&self) -> String {
        match self.open_label() {
            Some(id) => format!("label-{id}"),
            None => format!("nav-{}", self.folder),
        }
    }

    /// The open label's id, while one is open (`activeFolderId`).
    pub(super) fn open_label(&self) -> Option<&str> {
        (self.folder == "label").then_some(self.sidebar.label.as_deref()).flatten()
    }

    /// The list's title: the open label's name, else the folder's.
    pub(super) fn list_title(&self) -> Option<String> {
        let id = self.open_label()?;
        self.mailbox.folders.iter().find(|f| f.id == id).map(|f| f.name.clone())
    }

    /// `selectAccount`: the mailbox (or all of them) shown from its Inbox.
    pub(super) fn select_account(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.account_menu.take().is_some() {
            window.focus(&self.focus, cx);
        }
        self.show_account(id, cx);
    }

    /// `selectAccount` without the popover: the list reads the mailbox's Inbox (app/list.rs).
    pub(super) fn show_account(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let was_unified = self.unified_labels();
        self.sidebar.active_account = id.filter(|id| self.mailbox.accounts.iter().any(|a| &a.id == id));
        // The label section is built anew when it changes between one tree and a tree per
        // mailbox, with its `<details>` closed.
        if self.unified_labels() != was_unified {
            self.sidebar.folders_open = false;
            self.sidebar.accounts_open.clear();
            self.sidebar.hidden_open.clear();
        }
        self.folder = "inbox";
        self.sidebar.label = None;
        self.show_new_scope(cx);
        cx.notify();
    }

    /// `selectFolder(role, folderId)`: a system folder, or with `label` a label or folder; the
    /// list reads it (app/list.rs).
    pub(super) fn select_folder(&mut self, role: &'static str, label: Option<String>, cx: &mut Context<Self>) {
        self.folder = role;
        self.sidebar.label = label;
        self.show_new_scope(cx);
        cx.notify();
    }

    /// After the folders were read again (`refreshFolders`): an open label that is gone or
    /// hidden gives way to the Inbox (true).
    pub(super) fn reload_open_label(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.open_label() else { return false };
        if self.mailbox.folders.iter().any(|f| f.id == id && !f.is_hidden) {
            return false;
        }
        self.select_folder("inbox", None, cx);
        true
    }

    /// `toggleLabelChildren`: a branch folded or unfolded, and saved.
    fn toggle_label_children(&mut self, key: &str, cx: &mut Context<Self>) {
        match self.sidebar.collapsed.iter().position(|k| k == key) {
            Some(ix) => {
                self.sidebar.collapsed.remove(ix);
            }
            None => self.sidebar.collapsed.push(key.to_owned()),
        }
        let json = serde_json::to_string(&self.sidebar.collapsed).unwrap_or_else(|_| "[]".into());
        self.save_ui_value(COLLAPSED_KEY, json, cx);
        cx.notify();
    }

    pub(super) fn run_sidebar_action(&mut self, action: SidebarAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            SidebarAction::SelectAccount(id) => self.select_account(id, window, cx),
            SidebarAction::CreateFolder(account) => self.start_create_folder(account, None, window, cx),
            SidebarAction::DeleteLabel(folder) => self.delete_label_confirmed(folder, window, cx),
        }
    }

    // ------------------------------------------------------------------ labels

    fn label_items(&self, folder: &Folder) -> Vec<LabelItem> {
        if folder.is_system {
            return vec![LabelItem::Hide];
        }
        let Some(account) = self.mailbox.account(&folder.account_id).filter(|a| a.provider != "demo" && !a.pop3) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        if self.can_create_folder(account) {
            items.push(LabelItem::CreateChild);
        }
        items.extend([LabelItem::Rename, LabelItem::Delete]);
        items
    }

    fn open_label_menu(&mut self, folder: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar.account_menu = None;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        window.prevent_default();
        self.sidebar.label_menu = Some(LabelMenu { folder: folder.to_owned(), at, highlighted: None, focus });
        // A new menu's colours start at their size.
        self.sidebar.swatches.set([Transition::at_rest(SWATCH_TWEEN, 0.); LABEL_COLORS.len()]);
        cx.notify();
    }

    fn close_label_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.label_menu.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn label_item_enabled(&self, item: LabelItem) -> bool {
        item == LabelItem::Hide || !self.sidebar.busy
    }

    fn activate_label_item(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.sidebar.label_menu.as_ref() else { return };
        let folder = menu.folder.clone();
        let Some(item) = self.mailbox.folders.iter().find(|f| f.id == folder).map(|f| self.label_items(f)).and_then(|i| i.get(ix).copied())
        else {
            return;
        };
        if !self.label_item_enabled(item) {
            return;
        }
        self.close_label_menu(window, cx);
        match item {
            LabelItem::Hide => self.set_label_hidden(&folder, true, cx),
            LabelItem::CreateChild => {
                let Some(parent) = self.mailbox.folders.iter().find(|f| f.id == folder) else { return };
                let account = parent.account_id.clone();
                let gmail = self.mailbox.account(&account).is_some_and(|a| a.gmail_labels);
                let parent = FolderParent { id: folder, path: folder_segments(parent, gmail) };
                self.start_create_folder(account, Some(parent), window, cx);
            }
            LabelItem::Rename => self.start_rename(&folder, window, cx),
            LabelItem::Delete => self.start_delete(&folder, window, cx),
        }
    }

    fn label_menu_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(menu) = self.sidebar.label_menu.as_ref() else { return };
        let highlighted = menu.highlighted;
        let Some(folder) = self.mailbox.folders.iter().find(|f| f.id == menu.folder) else { return };
        let enabled: Vec<usize> =
            self.label_items(folder).into_iter().enumerate().filter(|(_, i)| self.label_item_enabled(*i)).map(|(ix, _)| ix).collect();
        let at = highlighted.and_then(|h| enabled.iter().position(|&i| i == h));
        let next = match event.keystroke.key.as_str() {
            "escape" => return self.close_label_menu(window, cx),
            "enter" | "space" => {
                if let Some(h) = highlighted {
                    self.activate_label_item(h, window, cx);
                }
                return;
            }
            // Radix menus stop at the ends.
            "down" => match at {
                Some(a) => enabled.get(a + 1).or(enabled.get(a)).copied(),
                None => enabled.first().copied(),
            },
            "up" => match at {
                Some(a) => enabled.get(a.saturating_sub(1)).copied(),
                None => enabled.last().copied(),
            },
            "home" => enabled.first().copied(),
            "end" => enabled.last().copied(),
            _ => return,
        };
        if let Some(menu) = self.sidebar.label_menu.as_mut() {
            menu.highlighted = next;
        }
        cx.notify();
    }

    /// `handleSetFolderColor`: saved, then 标签颜色已更新. The menu stays open (the colours
    /// are not menu items).
    fn set_label_color(&mut self, folder: &str, color: &str, cx: &mut Context<Self>) {
        match self.mailbox.set_folder_color(folder, color) {
            Ok(()) => {
                let done = self.lang.t("标签颜色已更新");
                self.toast(toast::ToastKind::Success, done, None, cx);
            }
            // The app does not say anything either (an unhandled rejection).
            Err(e) => eprintln!("[waftmail-native] could not colour {folder}: {e}"),
        }
        cx.notify();
    }

    /// `setLabelHidden`: a system label hidden from the tree or shown again.
    fn set_label_hidden(&mut self, folder: &str, hidden: bool, cx: &mut Context<Self>) {
        if let Err(e) = self.mailbox.set_folder_hidden(folder, hidden) {
            let text = self.lang.t(&e);
            self.toast(toast::ToastKind::Error, text, None, cx);
        }
        cx.notify();
    }

    /// `startRenameLabel`: the dialog with the name selected (a Gmail label's last part).
    fn start_rename(&mut self, folder_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.mailbox.folders.iter().find(|f| f.id == folder_id) else { return };
        let Some(account) = self.mailbox.account(&folder.account_id) else { return };
        let name = if account.provider == "gmail" && account.auth_method == "oauth" {
            folder.name.rsplit('/').next().unwrap_or_default().to_owned()
        } else {
            folder.name.clone()
        };
        self.open_folder_dialog(FolderTarget::Rename { folder: folder_id.to_owned() }, &name, window, cx);
    }

    fn start_create_folder(&mut self, account: String, parent: Option<FolderParent>, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.busy || !self.mailbox.account(&account).is_some_and(|a| self.can_create_folder(a)) {
            return;
        }
        self.open_folder_dialog(FolderTarget::Create { account, parent }, "", window, cx);
    }

    pub(super) fn open_folder_dialog(&mut self, target: FolderTarget, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.theme();
        let (selection, selection_inactive) = if t.dark {
            (gpui::rgb(0x3f638b).into(), gpui::rgb(0x464646).into())
        } else {
            (gpui::rgb(0xb3d7ff).into(), gpui::rgb(0xdcdcdc).into())
        };
        // `h-9 px-3 text-sm`.
        let style = InputStyle {
            size: 14.,
            line_height: 20.,
            weight: FontWeight::NORMAL,
            color: t.ink,
            placeholder: t.ink_3,
            selection,
            selection_inactive,
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", style, window, cx);
            input.set_text(name, cx);
            input
        });
        let events = cx.subscribe_in(&input, window, |app, _, event: &InputEvent, window, cx| app.rename_event(event, window, cx));
        window.focus(&input.read(cx).focus_handle(cx), cx);
        // `onFocus={(event) => event.currentTarget.select()}`.
        input.update(cx, |input, cx| input.select_all(cx));
        self.sidebar.rename = Some(Rename { target, input, error: None, _events: events });
        cx.notify();
    }

    fn rename_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Enter => self.submit_rename(window, cx),
            InputEvent::Escape => self.close_rename(window, cx),
            _ => cx.notify(),
        }
    }

    fn close_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.busy {
            return;
        }
        if self.sidebar.rename.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// `renameLabel`: the new name, trimmed, for the server.
    pub(super) fn submit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.sidebar.rename.as_mut() else { return };
        let name = rename.input.read(cx).text().trim().to_owned();
        if self.sidebar.busy || name.is_empty() {
            return;
        }
        rename.error = None;
        let target = rename.target.clone();
        self.save_folder(target, name, window, cx);
    }

    pub(super) fn save_folder(&mut self, target: FolderTarget, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            return self.run_menu_action(MenuAction::Pending("rename-label"), window, cx);
        };
        self.sidebar.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = match &target {
                FolderTarget::Create { account, parent } => {
                    core.create_folder_under(account, parent.as_ref().map(|p| p.id.as_str()), &name).await
                }
                FolderTarget::Rename { folder } => core.rename_folder(folder, &name).await,
            };
            let _ = this.update_in(cx, |app, window, cx| {
                app.sidebar.busy = false;
                match result {
                    Ok(()) => {
                        if let FolderTarget::Create { account, parent } = target {
                            app.sidebar.folders_open = true;
                            app.sidebar.accounts_open.insert(account.clone());
                            if let Some(parent) = parent {
                                let mut path = vec![account];
                                path.extend(parent.path);
                                let key = serde_json::to_string(&path).unwrap_or_default();
                                if app.sidebar.collapsed.contains(&key) {
                                    app.toggle_label_children(&key, cx);
                                }
                            }
                        }
                        if app.sidebar.rename.take().is_some() {
                            window.focus(&app.focus, cx);
                        }
                        app.refresh_mailbox(None, window, cx);
                    }
                    Err(e) => {
                        let text = app.lang.diagnostic(e.message());
                        match app.sidebar.rename.as_mut() {
                            Some(rename) => rename.error = Some(text),
                            None => app.toast(super::toast::ToastKind::Error, text, None, cx),
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `deleteLabel`: asks first (`confirmMailAction`).
    fn start_delete(&mut self, folder_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.busy {
            return;
        }
        let Some(folder) = self.mailbox.folders.iter().find(|f| f.id == folder_id) else { return };
        let Some(account) = self.mailbox.account(&folder.account_id) else { return };
        let lang = self.lang;
        let gmail = account.gmail_labels;
        let state = ConfirmState {
            title: lang.t(if gmail { "删除标签？" } else { "删除文件夹？" }),
            reason: lang.t(if gmail {
                "此标签会从 Gmail 邮件上移除，邮件会保留。"
            } else {
                "删除会同步到邮箱服务器。里面的邮件可能永久删除，子文件夹也可能受影响。"
            }),
            rows: vec![(lang.t(if gmail { "标签" } else { "文件夹" }), folder.name.clone()), (lang.t("邮箱"), account.email.clone())],
            cancel: lang.t("取消"),
            accept: lang.t("删除"),
            on_accept: MenuAction::Sidebar(SidebarAction::DeleteLabel(folder_id.to_owned())),
            focused: 0,
            keyboard: false,
            focus: cx.focus_handle(),
        };
        self.ask(state, window, cx);
    }

    /// `deleteLabel`, confirmed: `delete_folder(folderId)` (commands.rs `edit_folder` →
    /// mail::folders::edit_label on the server), then `refreshAll`; a failure is a toast
    /// (`uiDiagnostic`). Without the mail code running (sample mode) nothing is deleted and
    /// the toast says so.
    fn delete_label_confirmed(&mut self, folder: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            return self.run_menu_action(MenuAction::Pending("delete-label"), window, cx);
        };
        if self.sidebar.busy {
            return;
        }
        self.sidebar.busy = true;
        cx.notify();
        let task = core.delete_folder(&folder);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.sidebar.busy = false;
                match result {
                    Ok(()) => app.refresh_mailbox(None, window, cx),
                    Err(e) => {
                        let text = app.lang.diagnostic(e.message());
                        app.toast(super::toast::ToastKind::Error, text, None, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ account popover

    fn toggle_account_menu(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The press on this button already closed the popover (a press outside it).
        if let ClickEvent::Mouse(click) = event {
            if self.sidebar.dismissed_at.take() == Some(click.down.position) {
                return;
            }
        }
        if self.sidebar.account_menu.take().is_some() {
            window.focus(&self.focus, cx);
        } else {
            self.open_account_menu(window, cx);
        }
        cx.notify();
    }

    pub(super) fn open_account_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.sidebar.account_menu = Some(focus);
        self.sidebar.menu_scroll = ScrollHandle::new();
        // Radix focuses the first button as the popover opens (no ring after a click).
        self.sidebar.menu_focus = Some(0);
        cx.notify();
    }

    /// The popover's buttons in order: 全部邮箱 (None), each mailbox as grouped, then
    /// 添加邮箱账号… (Some("")).
    fn account_menu_items(&self) -> Vec<Option<String>> {
        let mut items = vec![None];
        for (_, members) in mailbox_groups(&self.mailbox.accounts) {
            items.extend(members.into_iter().map(|a| Some(a.id.clone())));
        }
        items.push(Some(String::new()));
        items
    }

    /// A key in the open popover. Esc closes it; Enter or Space presses the focused button;
    /// Tab and Shift+Tab take the focus out of the page (WebKit with full keyboard access
    /// off stops at no button, and the popover is the page's last content), leaving the
    /// popover open with nothing focused, as the non-modal Radix popover does.
    fn account_menu_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                if self.sidebar.account_menu.take().is_some() {
                    window.focus(&self.focus, cx);
                    cx.notify();
                }
            }
            "enter" | "space" => {
                cx.stop_propagation();
                let Some(ix) = self.sidebar.menu_focus else { return };
                match self.account_menu_items().get(ix).cloned() {
                    Some(Some(id)) if id.is_empty() => {
                        if self.sidebar.account_menu.take().is_some() {
                            window.focus(&self.focus, cx);
                        }
                        self.run_menu_action(MenuAction::Mail(super::mail::MailAction::OpenAddAccount), window, cx);
                    }
                    Some(id) => self.select_account(id, window, cx),
                    None => {}
                }
            }
            "tab" => {
                cx.stop_propagation();
                self.sidebar.menu_focus = None;
                cx.notify();
            }
            _ => {}
        }
    }

    /// A press outside the popover closes it and goes on to what it was on (a non-modal
    /// Radix popover). One in a mailbox's own menu is the menu's (app/mailbox_order.rs).
    fn dismiss_account_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_none() && self.sidebar.account_menu.take().is_some() {
            self.sidebar.dismissed_at = Some(at);
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    // ------------------------------------------------------------------ dragging

    /// A press on a list row (no modifier keys): it may become a drag (`startThreadDrag`).
    /// The conversation dragged is that row's (the native list has no multiple selection).
    pub(super) fn press_thread(&mut self, id: &str, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let m = event.modifiers;
        if m.shift || m.platform || m.control || m.alt {
            return;
        }
        // The whole selection when the row is ticked (app/multiselect.rs).
        self.sidebar.drag = Some(Drag { ids: self.row_targets(id), from: event.position, at: event.position, active: false });
        self.sidebar.over = None;
        cx.notify();
    }

    pub(super) fn note_drag_ended(&mut self) {
        self.sidebar.drag_ended = Some(Instant::now());
    }

    /// `dragJustEnded`: a row's click right after a drag is not a click.
    pub(super) fn drag_just_ended(&self) -> bool {
        self.sidebar.drag_ended.is_some_and(|at| at.elapsed() < CLICK_GRACE)
    }

    fn drag_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.sidebar.drag.as_mut() else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            // The button came up where the window didn't see it.
            let was_active = drag.active;
            self.sidebar.drag = None;
            self.sidebar.over = None;
            if was_active {
                self.sidebar.drag_ended = Some(Instant::now());
                cx.notify();
            }
            return;
        }
        drag.at = event.position;
        if !drag.active {
            let d = event.position - drag.from;
            if f32::from(d.x).hypot(f32::from(d.y)) < DRAG_THRESHOLD {
                return;
            }
            drag.active = true;
        }
        cx.notify();
    }

    /// The pointer onto (or off) a row that takes drops: it lights up while it would take
    /// the dragged conversations.
    fn drag_hover(&mut self, target: &DropTarget, hovered: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.sidebar.drag.as_ref().filter(|d| d.active) else { return };
        if hovered {
            let threads: Vec<Target> = drag
                .ids
                .iter()
                .filter_map(|id| self.mailbox.thread(id))
                .map(Target::from)
                .collect();
            let next = (!threads.is_empty() && accepts(target, &threads)).then(|| target.clone());
            if self.sidebar.over != next {
                self.sidebar.over = next;
                cx.notify();
            }
        } else if self.sidebar.over.as_ref() == Some(target) {
            self.sidebar.over = None;
            cx.notify();
        }
    }

    fn drag_released(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.sidebar.drag.take() else { return };
        let target = self.sidebar.over.take();
        if !drag.active {
            return;
        }
        self.sidebar.drag_ended = Some(Instant::now());
        cx.notify();
        if let Some(target) = target {
            self.drop_on(target, drag.ids, window, cx);
        }
    }

    /// Escape during a drag: it ends where it is, nothing moved.
    pub(super) fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.sidebar.drag.as_ref().is_some_and(|d| d.active) {
            return false;
        }
        self.sidebar.drag = None;
        self.sidebar.over = None;
        self.sidebar.drag_ended = Some(Instant::now());
        cx.notify();
        true
    }

    /// `dropOn`: the Trash as delete does it (asking first with 删除前确认 on), the Inbox and
    /// the archive as 移到 does it, a label as 移到 that folder (`folderPath` in the toast).
    fn drop_on(&mut self, target: DropTarget, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            DropTarget::Role("trash") => self.mutate(ids, ThreadAction::Trash, window, cx),
            DropTarget::Role("inbox") => {
                self.move_threads(ids, Destination::Inbox, cx);
            }
            DropTarget::Role("archive") => {
                self.move_threads(ids, Destination::Archive, cx);
            }
            DropTarget::Role(_) => {}
            DropTarget::Folder { id, account, name } => {
                self.move_threads(ids, Destination::Folder { name, folder_ids: vec![(account, id)] }, cx);
                // `refreshAll`: the folders' counts as the database has them now.
                if let Err(e) = self.mailbox.reload_folders() {
                    eprintln!("[waftmail-native] could not reload the folders: {e}");
                }
            }
        }
    }

    // ------------------------------------------------------------------ rendering

    pub(super) fn render_sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let lang = self.lang;
        let collapsed = self.sidebar_collapsed;
        // On its spring between the two widths (app/columns.rs).
        let width = self.sidebar_width();
        let account = self.current_account();
        let now = Instant::now();
        // The open folder's pill, moving from the row it was in (`FolderPill`).
        if self.sidebar.pill.follow(&self.pill_key(), now) {
            window.request_animation_frame();
        }
        // Unfolding, the name and address come in from 6px left in 140ms (`EASE_APPLE`); the
        // offset jumps with Reduce Motion. Folding hides them at once.
        if self.sidebar.was_collapsed.replace(Some(collapsed)) == Some(true) && !collapsed {
            self.sidebar.title_in.set(Some(now));
        }
        let title_in = match self.sidebar.title_in.get() {
            Some(start) if !collapsed => {
                let p = (now.saturating_duration_since(start).as_secs_f32() / 0.14).min(1.);
                if p < 1. {
                    window.request_animation_frame();
                } else {
                    self.sidebar.title_in.set(None);
                }
                EASE_APPLE.at(p)
            }
            _ => 1.,
        };
        let title_x = if crate::motion::reduced_motion() { 0. } else { -6. * (1. - title_in) };

        let trigger = div()
            .id("account-button")
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .py(px(6.))
            .map(|d| if collapsed { d.justify_center().px(px(0.)) } else { d.px(px(8.)) })
            .hover(|s| s.bg(t.wash))
            .child(div().size(px(20.)).flex().flex_none().items_center().justify_center().child(match account {
                Some(a) => crate::compose::mailbox_icon(&a.provider, &a.email, &a.color, 17., t),
                None => icon("layers", 16., t.ink_2).into_any_element(),
            }))
            .when(!collapsed, |d| {
                let (name, detail) = match account {
                    Some(a) => (
                        self.mail.visible_name(&a.id, &a.email, a.mailbox_name()).to_owned(),
                        self.mail.visible_address(&a.id, &a.email).to_owned(),
                    ),
                    None => (lang.t("全部邮箱"), lang.tf("{0} 个账号", &[&self.mailbox.accounts.len().to_string()])),
                };
                d.child(
                    div()
                        .relative()
                        .left(px(title_x))
                        .opacity(title_in)
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(16.25))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.ink)
                                        .truncate()
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .mt(px(2.))
                                        .text_size(px(11.5))
                                        .line_height(px(14.375))
                                        .text_color(t.sidebar_detail(false))
                                        .truncate()
                                        .font_features(tabular_nums())
                                        .child(detail),
                                ),
                        )
                        .child(icon("chevron-down", 14., t.sidebar_icon())),
                )
            })
            .children(super::mail::probe::probe("account-button"))
            .on_click(cx.listener(|app, e: &ClickEvent, window, cx| app.toggle_account_menu(e, window, cx)));

        // A `PressButton` with its tooltip; it keeps its press from the drag region around it.
        let toggle = icon_pill(t, t.sidebar_opaque(), "sidebar-toggle", "panel-left")
            .tooltip(crate::compose::tooltip::tip(lang.t(if collapsed { "展开侧栏" } else { "收起侧栏" }), t, t.dark))
            .tooltip_show_delay(crate::compose::tooltip::DELAY)
            .on_mouse_down(MouseButton::Left, super::columns::keep_press)
            .children(super::mail::probe::probe("sidebar-toggle"))
            .on_click(cx.listener(|app, _, _, cx| app.toggle_sidebar(cx)));
        let drag = super::columns::drag_window;
        let header = if !TITLE_BAR_APART && collapsed {
            // macOS, folded (index.css `[data-collapsed="true"]`: `"." 52px "toggle" 32px "."
            // 8px "account" auto`): the window buttons keep the first row to themselves.
            div()
                .flex()
                .flex_col()
                .flex_none()
                .px(px(10.))
                .pb(px(8.))
                .on_mouse_down(MouseButton::Left, drag)
                .child(div().h(px(52.)))
                .child(div().h(px(32.)).flex().items_center().justify_center().child(toggle))
                .child(div().h(px(8.)))
                .child(trigger.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
        } else if !TITLE_BAR_APART {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .px(px(10.))
                .pb(px(8.))
                .child(div().h(px(52.)).flex().items_center().justify_end().on_mouse_down(MouseButton::Left, drag).child(toggle))
                .child(trigger)
        } else if collapsed {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .px(px(10.))
                .pb(px(8.))
                .child(div().h(px(52.)).flex().items_center().justify_center().on_mouse_down(MouseButton::Left, drag).child(toggle))
                .child(trigger)
        } else {
            // The header itself is the drag region; its buttons keep their clicks.
            div()
                .flex()
                .flex_none()
                .h(px(52.))
                .px(px(10.))
                .items_center()
                .gap(px(4.))
                .on_mouse_down(MouseButton::Left, drag)
                .child(div().flex_1().min_w_0().child(trigger.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())))
                .child(toggle)
        };

        // `space-y-0.5`: 2px below every item but the last (each item's wrapper below). The
        // line's own `my-1.5` and the compose button's `mb-1` win over it, and the line's
        // top margin collapses with the 2px above it: 6px each side of the line.
        let scope = self.sidebar.active_account.clone();
        let mut items: Vec<AnyElement> = Vec::new();
        if collapsed {
            items.push(
                div()
                    .id("sidebar-compose")
                    .h(px(30.))
                    .mb(px(2.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .hover(|s| s.bg(t.wash))
                    .child(icon("square-pen", 15., t.ink_2))
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.run_compose_action(super::composing::ComposeAction::New, window, cx)
                    }))
                    .into_any_element(),
            );
        }
        for (role, label, icon_name) in SYSTEM_FOLDERS {
            if role == "sent" {
                items.push(self.nav_row(t, "todos", "待办事项", "list-todo", 0, cx).into_any_element());
                items.push(div().mt(px(4.)).mb(px(4.)).mx(px(4.)).h(px(1.)).flex_none().bg(t.border_subtle).into_any_element());
            }
            let count = if matches!(role, "inbox" | "drafts") { sidebar_count(&self.mailbox.folders, role, scope.as_deref()) } else { 0 };
            items.push(self.nav_row(t, role, label, icon_name, count, cx).into_any_element());
        }
        let labels = !collapsed && (self.mailbox.folders.iter().any(|f| f.role == "label" && scope.as_ref().is_none_or(|a| &f.account_id == a))
            || self.mailbox.accounts.iter().any(|a| scope.as_ref().is_none_or(|id| id == &a.id) && self.can_create_folder(a)));
        if labels {
            items.push(self.render_labels(t, cx).into_any_element());
        }
        let n = items.len();
        let source = Source::Div(&self.sidebar.scroll);
        let gutter = gutter_px(&source);
        let nav = div()
            .id("sidebar-nav")
            .size_full()
            .flex()
            .flex_col()
            .pl(px(10.))
            .pr(px(10.) + gutter)
            .pb(px(12.))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar.scroll)
            .children(items.into_iter().enumerate().map(|(ix, item)| div().flex_none().when(ix + 1 < n, |d| d.pb(px(2.))).child(item)));
        let _ = window;

        let footer = div()
            .h(px(40.))
            .flex_none()
            .px(px(10.))
            .border_t_w(1.)
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .map(|d| {
                if collapsed {
                    // Folded, the gear alone and larger (`w-4 h-4`).
                    return d.child(
                        div().w_full().flex().items_center().justify_center().child(
                            self.footer_button(t, "settings", icon("settings", 16., t.ink_2), lang.t("设置"), Some(SETTINGS_KEY))
                                .on_click(cx.listener(|app, _, window, cx| app.open_settings(None, window, cx))),
                        ),
                    );
                }
                d.child(
                    div()
                        .id("add-account")
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded(px(8.))
                        .px(px(6.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink_2)
                        .hover(|s| s.bg(t.wash).text_color(t.ink))
                        .child(icon("plus", 14., t.sidebar_icon()))
                        .child(lang.t("添加邮箱"))
                        .children(super::mail::probe::probe("add-account"))
                        // Where the tour's last step points (app/tour.rs).
                        .child(super::tour::anchor(&self.tour.anchors, "add-account"))
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.run_menu_action(MenuAction::Mail(super::mail::MailAction::OpenAddAccount), window, cx)
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(
                            self.footer_button(t, "theme", self.theme_glyph(t, now, window), lang.t("切换主题"), None)
                            .on_click(cx.listener(|app, _, _, cx| {
                                let next = match app.theme_choice {
                                    ThemeChoice::System => ThemeChoice::Light,
                                    ThemeChoice::Light => ThemeChoice::Dark,
                                    ThemeChoice::Dark => ThemeChoice::System,
                                };
                                // Saved as Settings' 外观主题 is (`cycleTheme`), then applied.
                                app.change_setting(settings::values::Change::Theme(settings::values::theme_value(next).into()), cx);
                            })),
                        )
                        .child(
                            self.footer_button(t, "settings", icon("settings", 14., t.ink_2), lang.t("设置"), Some(SETTINGS_KEY))
                                .on_click(cx.listener(|app, _, window, cx| app.open_settings(None, window, cx))),
                        ),
                )
            });

        div()
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_r_w(1.)
            .border_color(t.border)
            .bg(t.sidebar)
            .overflow_hidden()
            .child(header)
            .child(div().relative().flex_1().min_h_0().child(nav).children(scrollbar(t, Source::Div(&self.sidebar.scroll), 0.)))
            // DesktopUpdateCard, above the footer (app/updater/view.rs).
            .children(self.render_update_card(collapsed, cx))
            .child(footer)
    }

    /// A footer `PressButton` (`size="icon"`, ghost): 28px, its icon ink-2 turning ink on
    /// the wash under the pointer, and its tooltip (with the key, `shortcut`) after 380ms.
    fn footer_button(&self, t: &'static Theme, id: &'static str, glyph: gpui::Svg, tip: String, key: Option<&'static str>) -> gpui::Stateful<gpui::Div> {
        let ink = t.ink;
        div()
            .id(id)
            .group(id)
            .size(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .hover(|s| s.bg(t.wash))
            .child(glyph.group_hover(id, move |s| s.text_color(ink)))
            .children(super::mail::probe::probe(id))
            .tooltip(super::batch_bar::key_tip(tip, key, t))
            .tooltip_show_delay(crate::compose::tooltip::DELAY)
    }

    /// 切换主题's icon for the theme (sun, moon, monitor). When the theme changes the old one
    /// leaves (to 25°, 75%, transparent) and then the new one comes (from -25°, 75%), 140ms
    /// each on `EASE_APPLE` (`AnimatePresence mode="wait"`); with Reduce Motion the turn and
    /// the size jump and only the fade runs.
    fn theme_glyph(&self, t: &Theme, now: Instant, window: &mut Window) -> gpui::Svg {
        const STEP: f32 = 0.14;
        let name = |c: ThemeChoice| match c {
            ThemeChoice::Light => "sun",
            ThemeChoice::Dark => "moon",
            ThemeChoice::System => "monitor",
        };
        let current = self.theme_choice;
        let (shown, leaving) = match self.sidebar.theme_icon.get() {
            None => (current, None),
            Some((shown, leaving)) if shown == current => (shown, leaving),
            // Changed: what was shown leaves from where it is (an entry cut short leaves too).
            Some((shown, _)) => {
                self.sidebar.theme_turned.set(Some((shown, current, now)));
                (current, Some((shown, now)))
            }
        };
        let elapsed = leaving.map(|(_, start)| now.saturating_duration_since(start).as_secs_f32());
        let leaving = leaving.filter(|_| elapsed.is_some_and(|e| e < 2. * STEP));
        self.sidebar.theme_icon.set(Some((shown, leaving)));
        let Some((old, _)) = leaving else { return icon(name(shown), 14., t.ink_2) };
        window.request_animation_frame();
        let e = elapsed.unwrap_or(0.);
        let reduce = crate::motion::reduced_motion();
        // (glyph, opacity, turn in degrees, scale)
        let (glyph, opacity, turn, scale) = if e < STEP {
            let p = EASE_APPLE.at(e / STEP);
            let p_move = if reduce { 1. } else { p };
            (name(old), 1. - p, 25. * p_move, 1. - 0.25 * p_move)
        } else {
            let p = EASE_APPLE.at((e - STEP) / STEP);
            let p_move = if reduce { 1. } else { p };
            (name(shown), p, -25. * (1. - p_move), 0.75 + 0.25 * p_move)
        };
        icon(glyph, 14., t.ink_2).with_transformation(
            gpui::Transformation::rotate(gpui::radians(turn.to_radians())).with_scaling(gpui::size(scale, scale)).with_alpha(opacity),
        )
    }

    /// A system folder (or 待办事项): `h-[30px] gap-2.5 rounded-[7px] pl-[10px] pr-2`, the open
    /// one on the stronger wash. The Inbox, the archive and the Trash take dropped mail.
    fn nav_row(
        &self,
        t: &'static Theme,
        role: &'static str,
        label: &str,
        icon_name: &str,
        count: u32,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let active = self.folder == role;
        let collapsed = self.sidebar_collapsed;
        let target = matches!(role, "inbox" | "archive" | "trash").then_some(DropTarget::Role(role));
        let lit = target.is_some() && self.sidebar.over == target;
        let (ink, ink2) = (t.ink, t.ink_2);
        let me = self.me.clone();
        if count == 0 || collapsed {
            // Hidden: it shows again without moving (AnimatePresence initial={false}).
            self.numbers.forget(&format!("nav-{role}"));
        }
        div()
            .id(SharedString::from(format!("nav-{role}")))
            .relative()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(7.))
            .map(|d| if collapsed { d.justify_center() } else { d.pl(px(10.)).pr(px(8.)) })
            .text_size(px(13.))
            .line_height(px(19.5))
            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
            // `data-[drop-active=true]`: comes after `hover:` in the stylesheet, so it wins.
            .map(|d| {
                if lit {
                    d.bg(t.accent_soft).text_color(t.accent_text)
                } else if active {
                    d.text_color(ink)
                } else {
                    d.text_color(ink2).hover(move |s| s.bg(t.wash).text_color(ink))
                }
            })
            // The pill behind it while open (`FolderPill`), and where the row is for the pill.
            .when(active, |d| {
                d.child(self.sidebar.pill.draw(7., t.wash_strong, Some(shadows(&[Shadow(0., 1., 0., 0., Rgba { r: 1., g: 1., b: 1., a: 0.06 }, true)]))))
            })
            .child(self.sidebar.pill.probe(format!("nav-{role}")))
            .child(icon(icon_name, 15., if active { ink } else { t.sidebar_icon() }))
            .when(!collapsed, |d| {
                d.child(div().flex_1().min_w_0().truncate().child(self.lang.t(label))).when(count > 0, |d| {
                    // AnimatedNumber (app/animated_number.rs).
                    d.child(self.numbers.draw(&format!("nav-{role}"), count as usize, |n| {
                        n.text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).font_features(tabular_nums()).text_color(t.sidebar_detail(active))
                    }))
                })
            })
            .when(lit, |d| d.child(drop_ring(t, 7.)))
            .when_some(target, |d, target| {
                d.on_hover(move |hovered, _, cx| {
                    let _ = me.update(cx, |app, cx| app.drag_hover(&target, *hovered, cx));
                })
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                if role == "todos" {
                    app.show_todos(cx);
                    cx.notify();
                } else {
                    app.select_folder(role, None, cx);
                }
            }))
    }

    fn can_create_folder(&self, account: &Account) -> bool {
        !account.pop3 && account.provider != "demo" && self.mailbox.core.as_ref().is_some_and(|core| core.mail_started())
    }

    fn open_folder_account_menu(&mut self, account: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.busy || !self.mailbox.account(account).is_some_and(|a| self.can_create_folder(a)) {
            return;
        }
        let action = MenuAction::Sidebar(SidebarAction::CreateFolder(account.to_owned()));
        let create = super::menu::Entry::item("plus", self.theme().ink_2, self.lang.t("新建文件夹"), None, action);
        self.open_context_menu(at, vec![create], window, cx);
    }

    fn create_folder_button(&self, account: &Account, t: &'static Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.can_create_folder(account) {
            return None;
        }
        let id = account.id.clone();
        Some(div()
            .id(SharedString::from(format!("create-folder-{id}")))
            .flex_none().size(px(21.)).flex().items_center().justify_center().rounded(px(5.))
            .hover(|s| s.bg(t.wash))
            .child(icon("plus", 14., t.ink_2))
            .tooltip(crate::compose::tooltip::tip(self.lang.t("新建文件夹"), t, t.dark))
            .tooltip_show_delay(crate::compose::tooltip::DELAY)
            .on_click(cx.listener(move |app, _, window, cx| {
                cx.stop_propagation();
                app.start_create_folder(id.clone(), None, window, cx);
            }))
            .into_any_element())
    }

    /// 文件夹 / 标签 has a separate tree for each mailbox in the unified view.
    fn render_labels(&self, t: &'static Theme, cx: &mut Context<Self>) -> gpui::Div {
        let lang = self.lang;
        let heading = lang.t("文件夹 / 标签").to_uppercase();
        let owned = |account: Option<&str>| -> Vec<&Folder> {
            self.mailbox.folders.iter().filter(|f| f.role == "label" && account.is_none_or(|a| f.account_id == a)).collect()
        };
        let section = div().pt(px(14.)).flex().flex_col();
        if !self.unified_labels() {
            let scope = self.sidebar.active_account.as_deref();
            return section
                .child(
                    div()
                        .px(px(10.))
                        .pb(px(4.))
                        .text_size(px(11.5))
                        .line_height(px(17.25))
                        .font_weight(FontWeight::SEMIBOLD)
                        .letter_spacing(px(0.525))
                        .text_color(t.sidebar_detail(false))
                        .flex().items_center()
                        .child(div().flex_1().min_w_0().truncate().child(heading))
                        .children(self.current_account().and_then(|a| self.create_folder_button(a, t, cx))),
                )
                .child(self.label_list(t, "", &owned(scope), cx));
        }
        let open = self.sidebar.folders_open;
        let summary = div()
            .id("folders-summary")
            .children(super::mail::probe::probe("folders-summary"))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(8.))
            .px(px(10.))
            .py(px(6.))
            .text_size(px(11.5))
            .line_height(px(17.25))
            .font_weight(FontWeight::SEMIBOLD)
            .letter_spacing(px(0.525))
            .text_color(t.sidebar_detail(false))
            .hover(|s| s.bg(t.wash))
            .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., t.sidebar_icon()))
            .child(heading)
            .when(self.multi.summary_ring(""), |d| d.shadow(super::multiselect::summary_ring()))
            .on_click(cx.listener(|app, _, _, cx| {
                app.sidebar.folders_open = !app.sidebar.folders_open;
                cx.notify();
            }));
        let mut section = section.child(summary);
        if open {
            for account in &self.mailbox.accounts {
                let folders = owned(Some(&account.id));
                if folders.is_empty() && !self.can_create_folder(account) {
                    continue;
                }
                let open = self.sidebar.accounts_open.contains(&account.id);
                let id = account.id.clone();
                let menu_id = id.clone();
                let ctrl_id = id.clone();
                let row_id = SharedString::from(format!("folders-of-{}", account.id));
                let summary = div()
                    .id(row_id.clone())
                    .children(super::mail::probe::probe(row_id))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(8.))
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(t.ink_2)
                    .hover(|s| s.bg(t.wash))
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., t.ink_2))
                    .child(crate::compose::mailbox_icon(&account.provider, &account.email, &account.color, 14., t))
                    .child(div().flex_1().min_w_0().truncate().child(self.mail.visible_name(&account.id, &account.email, account.mailbox_name()).to_owned()))
                    .children(self.create_folder_button(account, t, cx))
                    .when(self.multi.summary_ring(&account.id), |d| d.shadow(super::multiselect::summary_ring()))
                    .on_mouse_down(MouseButton::Right, cx.listener(move |app, e: &MouseDownEvent, window, cx| {
                        app.open_folder_account_menu(&menu_id, e.position, window, cx);
                    }))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |app, e: &MouseDownEvent, window, cx| {
                        if e.modifiers.control {
                            cx.stop_propagation();
                            app.open_folder_account_menu(&ctrl_id, e.position, window, cx);
                        }
                    }))
                    .on_click(cx.listener(move |app, e: &ClickEvent, _, cx| {
                        if !e.modifiers().control {
                            app.toggle_summary(&id);
                            cx.notify();
                        }
                    }));
                section = section.child(summary).when(open, |d| {
                    d.child(div().ml(px(12.)).border_l_1().border_color(t.border).pl(px(4.)).child(self.label_list(t, &account.id, &folders, cx)))
                });
            }
        }
        section
    }

    /// `renderLabelList`: the tree, then 已隐藏的标签 (closed) with the hidden ones.
    fn label_list(&self, t: &'static Theme, list: &str, owned: &[&Folder], cx: &mut Context<Self>) -> gpui::Div {
        let visible: Vec<&Folder> = owned.iter().filter(|f| !f.is_hidden).copied().collect();
        let hidden: Vec<&Folder> = owned.iter().filter(|f| f.is_hidden).copied().collect();
        let rows = label_rows(&visible, &self.mailbox.accounts, &self.sidebar.collapsed);
        let n = rows.len();
        let mut tree = div().flex().flex_col();
        for (ix, row) in rows.into_iter().enumerate() {
            let row = self.label_row(t, row, cx);
            tree = tree.child(div().when(ix + 1 < n, |d| d.pb(px(2.))).child(row));
        }
        let mut out = div().flex().flex_col().child(tree);
        if !hidden.is_empty() {
            let open = self.sidebar.hidden_open.contains(list);
            let key = list.to_owned();
            out = out.child(
                div()
                    .id(SharedString::from(format!("hidden-labels-{list}")))
                    .mt(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.sidebar_detail(false))
                    .hover(|s| s.bg(t.wash))
                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., t.sidebar_icon()))
                    .child(self.lang.t("已隐藏的标签"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !app.sidebar.hidden_open.remove(&key) {
                            app.sidebar.hidden_open.insert(key.clone());
                        }
                        cx.notify();
                    })),
            );
            if open {
                for folder in hidden {
                    let id = folder.id.clone();
                    out = out.child(
                        div()
                            .id(SharedString::from(format!("hidden-{}", folder.id)))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(px(8.))
                            .px(px(10.))
                            .py(px(6.))
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .text_color(t.ink_2)
                            .hover(|s| s.bg(t.wash))
                            .child(icon("eye", 14., t.ink_2))
                            .child(div().min_w_0().truncate().child(folder.name.clone()))
                            .on_click(cx.listener(move |app, _, _, cx| app.set_label_hidden(&id, false, cx))),
                    );
                }
            }
        }
        out
    }

    /// One label row: a folder (`h-[30px] gap-2.5 rounded-[8px] pr-2`, indented, its tag in
    /// its colour, its unread count), with the fold button over its left when it has
    /// children; or a path segment no folder stands for, which only folds.
    fn label_row(&self, t: &'static Theme, row: LabelRow, cx: &mut Context<Self>) -> AnyElement {
        let expanded = !self.sidebar.collapsed.contains(&row.key);
        let indent = 10. + row.depth.min(5) as f32 * 14.;
        let chevron = if expanded { "chevron-down" } else { "chevron-right" };
        let folder = row.folder.as_ref().and_then(|id| self.mailbox.folders.iter().find(|f| &f.id == id));
        let Some(folder) = folder else {
            let key = row.key.clone();
            return div()
                .id(SharedString::from(format!("label-node-{}", row.key)))
                .h(px(30.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .pl(px(indent))
                .pr(px(8.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .text_color(t.ink_2)
                .hover(|s| s.bg(t.wash))
                .child(icon(chevron, 12., t.ink_2))
                .child(icon("tag", 14., t.sidebar_icon()))
                .child(div().min_w_0().truncate().child(row.label))
                .on_click(cx.listener(move |app, _, _, cx| app.toggle_label_children(&key, cx)))
                .into_any_element();
        };
        let active = self.open_label() == Some(folder.id.as_str());
        if folder.unread == 0 {
            // Hidden: it shows again without moving (AnimatePresence initial={false}).
            self.numbers.forget(&format!("label-{}", folder.id));
        }
        let target = DropTarget::Folder { id: folder.id.clone(), account: folder.account_id.clone(), name: folder_path(folder) };
        let lit = self.sidebar.over.as_ref() == Some(&target);
        let pad = indent + if row.has_children || row.depth > 0 { 18. } else { 0. };
        let tint = folder.color.as_deref().and_then(parse_hex).unwrap_or_else(|| t.sidebar_icon());
        let (ink, ink2) = (t.ink, t.ink_2);
        let me = self.me.clone();
        let (open_id, menu_id, ctrl_id) = (folder.id.clone(), folder.id.clone(), folder.id.clone());
        let row_id = SharedString::from(format!("label-{}", folder.id));
        let button = div()
            .id(row_id.clone())
            .relative()
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(8.))
            .pl(px(pad))
            .pr(px(8.))
            .text_size(px(13.))
            .line_height(px(19.5))
            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
            .map(|d| {
                if lit {
                    d.bg(t.accent_soft).text_color(t.accent_text)
                } else if active {
                    d.text_color(ink)
                } else {
                    d.text_color(ink2).hover(move |s| s.bg(t.wash).text_color(ink))
                }
            })
            // The folder pill (`rounded-[8px]`, no inner line), and the row's place for it.
            .when(active, |d| d.child(self.sidebar.pill.draw(8., t.wash_strong, None)))
            .child(self.sidebar.pill.probe(format!("label-{}", folder.id)))
            .children(super::mail::probe::probe(row_id))
            .child(icon("tag", 14., tint))
            .child(div().flex_1().min_w_0().truncate().child(row.label.clone()))
            .when(folder.unread > 0, |d| {
                // AnimatedNumber (app/animated_number.rs).
                d.child(self.numbers.draw(&format!("label-{}", folder.id), folder.unread as usize, |n| {
                    n.text_size(px(12.)).line_height(px(18.)).font_features(tabular_nums()).text_color(t.sidebar_detail(active))
                }))
            })
            .when(lit, |d| d.child(drop_ring(t, 8.)))
            .on_hover(move |hovered, _, cx| {
                let _ = me.update(cx, |app, cx| app.drag_hover(&target, *hovered, cx));
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |app, e: &MouseDownEvent, window, cx| app.open_label_menu(&menu_id, e.position, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, window, cx| {
                    // Control-click is a right click on the Mac.
                    if e.modifiers.control {
                        cx.stop_propagation();
                        app.open_label_menu(&ctrl_id, e.position, window, cx);
                    }
                }),
            )
            .on_click(cx.listener(move |app, e: &ClickEvent, _, cx| {
                if !e.modifiers().control {
                    app.select_folder("label", Some(open_id.clone()), cx);
                }
            }));
        let fold = row.has_children.then(|| {
            let key = row.key.clone();
            div()
                .id(SharedString::from(format!("label-fold-{}", row.key)))
                .children(super::mail::probe::probe(format!("fold-{}", folder.id)))
                .absolute()
                .left(px(indent - 4.))
                .top(px(4.))
                .w(px(20.))
                .h(px(22.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .hover(|s| s.bg(t.wash_strong))
                // Over the folder's button (`z-20`): a press here is the fold button's only.
                .occlude()
                .child(icon(chevron, 12., t.sidebar_icon()))
                .on_click(cx.listener(move |app, _, _, cx| app.toggle_label_children(&key, cx)))
        });
        div().relative().child(button).children(fold).into_any_element()
    }

    /// What the sidebar puts over the window: the account popover, a label's menu, the
    /// rename dialog, the dragged conversation, and while a press may become a drag, the
    /// listeners that follow the pointer anywhere in the window.
    pub(super) fn render_sidebar_layers(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.theme();
        let mut layers = Vec::new();
        layers.extend(self.drag_listeners());
        layers.extend(self.mailbox_drag_listeners());
        layers.extend(self.render_account_menu(t, window, cx));
        layers.extend(self.render_label_menu(t, window, cx));
        layers.extend(self.render_rename(t, window, cx));
        layers.extend(self.render_drag_ghost(t));
        layers
    }

    fn drag_listeners(&self) -> Option<AnyElement> {
        let active = self.sidebar.drag.as_ref()?.active;
        let me = self.me.clone();
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    if active {
                        window.set_window_cursor_style(CursorStyle::ClosedHand);
                    }
                    let moved = me.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            let _ = moved.update(cx, |app, cx| app.drag_moved(e, cx));
                        }
                    });
                    let released = me.clone();
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                            let _ = released.update(cx, |app, cx| app.drag_released(window, cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    /// The dragged conversation by the pointer (`max-w-[260px] truncate rounded-lg px-2.5
    /// py-1 text-[12px] font-medium`, 14px right of and 12px below it).
    fn render_drag_ghost(&self, t: &'static Theme) -> Option<AnyElement> {
        let drag = self.sidebar.drag.as_ref().filter(|d| d.active)?;
        let lang = self.lang;
        let text = if drag.ids.len() > 1 {
            lang.tf("移动 {0} 个会话", &[&drag.ids.len().to_string()])
        } else {
            let subject = drag.ids.first().and_then(|id| self.mailbox.thread(id)).map(|t| t.subject.clone());
            subject.filter(|s| !s.is_empty()).unwrap_or_else(|| lang.t("(无主题)"))
        };
        let (x, y) = (f32::from(drag.at.x) + 14., f32::from(drag.at.y) + 12.);
        Some(
            gpui::deferred(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .max_w(px(260.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.surface_elevated)
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink)
                    .shadow(shadows(&shadow_md(t)))
                    .child(div().truncate().child(text)),
            )
            .with_priority(6)
            .into_any_element(),
        )
    }

    /// The account popover below the account button (`align="start" sideOffset={6}`, at
    /// whole device pixels): 全部邮箱（统一视图）, the mailboxes by group, 添加邮箱账号….
    fn render_account_menu(&self, t: &'static Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let focus = self.sidebar.account_menu.as_ref()?;
        let lang = self.lang;
        let dpr = window.scale_factor();
        let vh = f32::from(window.viewport_size().height);
        let y = ((trigger_bottom(self.sidebar_collapsed) + 6.) * dpr).round() / dpr;
        let total: u32 = self.mailbox.accounts.iter().map(|a| a.unread).sum();
        let unified = self.sidebar.active_account.is_none();
        let separator = || div().my(px(4.)).h(px(1.)).flex_none().bg(t.border);

        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(
            div()
                .id("account-all")
                .flex()
                .items_center()
                .justify_between()
                .rounded(px(8.))
                .px(px(10.))
                .py(px(8.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .when(unified, |d| d.bg(t.wash).font_weight(FontWeight::MEDIUM))
                .hover(|s| s.bg(t.wash))
                .child(div().flex().items_center().gap(px(10.)).child(icon("layers", 16., t.accent)).child(lang.t("全部邮箱（统一视图）")))
                .when(total > 0, |d| {
                    d.child(div().text_size(px(12.)).line_height(px(18.)).font_features(tabular_nums()).text_color(t.sidebar_detail(unified)).child(total.to_string()))
                })
                .on_click(cx.listener(|app, _, window, cx| app.select_account(None, window, cx)))
                .into_any_element(),
        );
        rows.push(separator().into_any_element());
        for (group, members) in mailbox_groups(&self.mailbox.accounts) {
            if !group.is_empty() {
                rows.push(
                    div()
                        .truncate()
                        .px(px(10.))
                        .pb(px(2.))
                        .pt(px(8.))
                        .text_size(px(11.5))
                        .line_height(px(17.25))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.sidebar_detail(false))
                        .child(group)
                        .into_any_element(),
                );
            }
            for account in members {
                let active = self.sidebar.active_account.as_deref() == Some(account.id.as_str());
                let id = account.id.clone();
                let (pressed, asked) = (id.clone(), id.clone());
                rows.push(
                    div()
                        .id(SharedString::from(format!("account-{}", account.id)))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(8.))
                        .px(px(10.))
                        .py(px(6.))
                        .when(active, |d| d.bg(t.wash))
                        .when(!self.dragging_mailbox(), |d| d.hover(|s| s.bg(t.wash)))
                        .child(crate::compose::mailbox_icon(&account.provider, &account.email, &account.color, 16., t))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(13.))
                                                .line_height(px(19.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(t.ink)
                                                .child(self.mail.visible_name(&account.id, &account.email, account.mailbox_name()).to_owned()),
                                        )
                                        // 需要重新授权.
                                        .when(account.needs_reauth, |d| d.child(div().size(px(6.)).flex_none().rounded_full().bg(t.amber)))
                                        // Syncing (app/mail.rs).
                                        .children(self.account_sync_dot(&account.id)),
                                )
                                .child(div().truncate().text_size(px(12.)).line_height(px(18.)).text_color(t.sidebar_detail(active))
                                    .child(self.mail.visible_address(&account.id, &account.email).to_owned())),
                        )
                        .when(active, |d| d.child(icon("check", 14., t.accent)))
                        // Dragging it, and its right-click menu, put it elsewhere (app/mailbox_order.rs).
                        .on_mouse_down(MouseButton::Left, cx.listener(move |app, e, _, cx| app.press_mailbox(OrderList::Popover, &pressed, e, cx)))
                        .on_mouse_down(MouseButton::Right, cx.listener(move |app, e: &MouseDownEvent, window, cx| {
                            app.open_mailbox_menu(OrderList::Popover, &asked, e.position, window, cx)
                        }))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            if !app.drag_just_ended() {
                                app.select_account(Some(id.clone()), window, cx);
                            }
                        }))
                        .map(|row| self.movable_mailbox(OrderList::Popover, &account.id, t.surface_elevated, 8., row.into_any_element())),
                );
            }
        }
        rows.push(separator().into_any_element());
        rows.push(
            div()
                .id("account-add")
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .px(px(10.))
                .py(px(8.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.accent_text)
                .hover(|s| s.bg(t.accent_soft))
                .child(icon("plus", 16., t.accent_text))
                .child(lang.t("添加邮箱账号…"))
                .children(super::mail::probe::probe("account-add"))
                .on_click(cx.listener(|app, _, window, cx| {
                    if app.sidebar.account_menu.take().is_some() {
                        window.focus(&app.focus, cx);
                    }
                    app.run_menu_action(MenuAction::Mail(super::mail::MailAction::OpenAddAccount), window, cx);
                }))
                .into_any_element(),
        );

        let panel = div()
            .id("account-menu")
            .occlude()
            .w(px(POPOVER_W))
            .max_h(px((vh - y).max(0.)))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar.menu_scroll)
            .rounded(px(12.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .p(px(6.))
            .shadow(shadows(&t.modal_shadow))
            .text_color(t.ink)
            .track_focus(focus)
            // `Menu`: the list's keys (main.rs `LIST`) stay out of the popover.
            .key_context("Menu AccountMenu")
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.account_menu_key(e, window, cx)))
            .on_mouse_down_out(cx.listener(|app, e: &MouseDownEvent, window, cx| app.dismiss_account_menu(e.position, window, cx)))
            .children(rows);
        // Under Reduce Motion index.css's rule ends the pop-in at once.
        let panel = if self.sidebar.still || crate::motion::reduced_motion() {
            panel.into_any_element()
        } else {
            // `waftmail-pop-in` (170ms).
            panel
                .with_animation("account-menu-in", Animation::new(Duration::from_millis(170)).with_easing(ease_out_quint()), |el, d| {
                    el.opacity(d).mt(px(-2. * (1. - d)))
                })
                .into_any_element()
        };
        Some(gpui::deferred(div().absolute().left(px(10.)).top(px(y)).child(panel)).with_priority(3).into_any_element())
    }

    /// A label's menu opened at `at` (for the e2e).
    pub(super) fn sidebar_label_menu(&mut self, folder: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_label_menu(folder, at, window, cx);
    }

    /// A label's right-click menu at the pointer: 选择标签颜色 and the colours, then
    /// 隐藏标签 or the actions for a custom folder below a line.
    fn render_label_menu(&self, t: &'static Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.sidebar.label_menu.as_ref()?;
        let folder = self.mailbox.folders.iter().find(|f| f.id == menu.folder)?;
        let lang = self.lang;
        let items = self.label_items(folder);
        let h = LABEL_MENU_CHROME
            + LABEL_MENU_HEAD
            + if items.is_empty() { 0. } else { LABEL_MENU_LINE + items.len() as f32 * LABEL_MENU_ITEM };
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let (ox, oy) = (f32::from(menu.at.x), f32::from(menu.at.y));
        // As a ContextMenu is placed: 2px right of the pointer, its top at the pointer.
        let x = super::menu::flip(ox, ox, 2., LABEL_MENU_W, vw);
        let y = super::menu::shift(oy, oy, h, vh);
        let gmail = self.mailbox.account(&folder.account_id).is_some_and(|a| a.gmail_labels);

        // `hover:scale-110 transition-transform`: each grows to 110% under the pointer in
        // 150ms, drawn over a 16px place that keeps the row still.
        let now = Instant::now();
        let grown = self.sidebar.swatches.get();
        if grown.iter().any(|g| !g.sample(now).1) {
            window.request_animation_frame();
        }
        let swatches = div().flex().items_center().gap(px(6.)).px(px(8.)).py(px(6.)).children(LABEL_COLORS.iter().enumerate().map(|(ix, &c)| {
            let id = folder.id.clone();
            let size = 16. * (1. + 0.1 * grown[ix].sample(now).0);
            div()
                .id(if c.is_empty() { "default-label-color" } else { c })
                .when(c.is_empty(), |d| d.tooltip(crate::compose::tooltip::tip(lang.t("默认"), t, t.dark)))
                .relative()
                .size(px(16.))
                .flex_none()
                .children(super::mail::probe::probe(format!("swatch-{ix}")))
                .child(
                    div()
                        .absolute()
                        .left(px((16. - size) / 2.))
                        .top(px((16. - size) / 2.))
                        .size(px(size))
                        .rounded_full()
                        .border_1()
                        .border_color(Rgba { r: 1., g: 1., b: 1., a: 0.2 })
                        .bg(parse_hex(c).unwrap_or_else(|| t.sidebar_icon())),
                )
                .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                    let mut grown = app.sidebar.swatches.get();
                    grown[ix].retarget(if *on { 1. } else { 0. }, Instant::now());
                    app.sidebar.swatches.set(grown);
                    cx.notify();
                }))
                .on_click(cx.listener(move |app, _, _, cx| app.set_label_color(&id, c, cx)))
        }));
        let mut panel = div()
            .id("label-menu")
            .w(px(LABEL_MENU_W))
            .rounded(px(12.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .p(px(6.))
            .shadow(shadows(&t.modal_shadow))
            .text_color(t.ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(div().px(px(8.)).py(px(4.)).text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(lang.t("选择标签颜色")))
            .child(swatches);
        if !items.is_empty() {
            panel = panel.child(div().my(px(4.)).h(px(1.)).bg(t.border));
        }
        for (ix, item) in items.into_iter().enumerate() {
            let (icon_name, label, danger) = match item {
                LabelItem::Hide => ("eye-off", "隐藏标签", false),
                LabelItem::CreateChild => ("plus", "新建子文件夹", false),
                LabelItem::Rename => ("pencil", "重命名", false),
                LabelItem::Delete => ("trash2", if gmail { "删除标签" } else { "删除文件夹" }, true),
            };
            let enabled = self.label_item_enabled(item);
            let lit = enabled && menu.highlighted == Some(ix);
            let fg = if danger { t.red } else { t.ink };
            panel = panel.child(
                div()
                    .id(("label-item", ix))
                    .when(item == LabelItem::CreateChild, |d| d.children(super::mail::probe::probe("new-subfolder")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .text_color(fg)
                    .when(lit, |d| d.bg(t.wash))
                    .when(!enabled, |d| d.opacity(0.5))
                    .child(icon(icon_name, 14., fg))
                    .child(lang.t(label))
                    .on_mouse_move(cx.listener(move |app, _, _, cx| {
                        if let Some(menu) = app.sidebar.label_menu.as_mut() {
                            let next = enabled.then_some(ix);
                            if menu.highlighted != next {
                                menu.highlighted = next;
                                cx.notify();
                            }
                        }
                    }))
                    .on_hover(cx.listener(move |app, hovered: &bool, _, cx| {
                        if let Some(menu) = app.sidebar.label_menu.as_mut().filter(|m| !*hovered && m.highlighted == Some(ix)) {
                            menu.highlighted = None;
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |app, _, window, cx| app.activate_label_item(ix, window, cx))),
            );
        }
        // Under Reduce Motion index.css's rule ends the pop-in at once.
        let panel = if self.sidebar.still || crate::motion::reduced_motion() {
            panel.into_any_element()
        } else {
            panel
                .with_animation("label-menu-in", Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()), |el, d| {
                    el.opacity(d).mt(px(-2. * (1. - d)))
                })
                .into_any_element()
        };
        Some(
            gpui::deferred(
                div()
                    .id("label-menu-layer")
                    .absolute()
                    .size_full()
                    .occlude()
                    .track_focus(&menu.focus)
                    .key_context("Menu")
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.label_menu_key_down(e, window, cx)))
                    // A press outside closes it without reaching what is under it (a modal
                    // Radix context menu).
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| app.close_label_menu(window, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(|app, _, window, cx| app.close_label_menu(window, cx)))
                    .child(div().absolute().left(px(x)).top(px(y)).child(panel)),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    /// Folder creation and rename share a name field, validation and save actions.
    fn render_rename(&self, t: &'static Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rename = self.sidebar.rename.as_ref()?;
        let lang = self.lang;
        let (title, field_label, account, parent) = match &rename.target {
            FolderTarget::Create { account, parent } => {
                let title = if parent.is_some() { "新建子文件夹" } else { "新建文件夹" };
                (title, "文件夹名称", self.mailbox.account(account), parent.as_ref())
            }
            FolderTarget::Rename { .. } => ("重命名", "新名称", None, None),
        };
        let vw = f32::from(window.viewport_size().width);
        let width = RENAME_W.min(vw - 32.);
        let busy = self.sidebar.busy;
        let focused = rename.input.read(cx).focus_handle(cx).is_focused(window);
        let empty = rename.input.read(cx).text().trim().is_empty();
        // As wide as 保存中… from the start: saving changes no sizes.
        let least = labels_width(window, &[&lang.t("取消"), &lang.t("保存"), &lang.t("保存中…")], 14., FontWeight::MEDIUM) + 26.;
        let button = |id: &'static str, label: String, primary: bool, enabled: bool, cx: &mut Context<Self>| {
            dialog_button(t, id, label, if primary { DialogButton::Main } else { DialogButton::Cancel }, false, window)
                .min_w(px(least))
                .when(primary, |d| d.font_weight(FontWeight::MEDIUM))
                .when(!enabled, |d| d.opacity(0.5))
                .on_click(cx.listener(move |app, _, window, cx| {
                    if !enabled {
                        return;
                    }
                    if primary {
                        app.submit_rename(window, cx);
                    } else {
                        app.close_rename(window, cx);
                    }
                }))
        };
        let panel = div()
            .id("rename-label")
            .w(px(width))
            .rounded(px(16.))
            .border_1()
            .border_color(t.border)
            .bg(t.surface_elevated)
            .p(px(20.))
            .shadow(shadows(&t.modal_shadow))
            .text_color(t.ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(lang.t(title)))
            .children(account.map(|account| {
                div().mt(px(4.)).truncate().text_size(px(12.)).text_color(t.ink_2)
                    .children(super::mail::probe::probe(format!("creating-in-{}", account.id)))
                    .child(account.email.clone())
            }))
            .children(parent.map(|parent| {
                let path = lang.tf("父文件夹：{0}", &[&parent.path.join(" › ")]);
                div().id("parent-folder").mt(px(4.)).truncate().text_size(px(12.)).text_color(t.ink_2)
                    .tooltip(crate::compose::tooltip::tip(path.clone(), t, t.dark)).child(path)
            }))
            .child(div().mt(px(12.)).mb(px(4.)).text_size(px(13.)).line_height(px(18.)).text_color(t.ink_2)
                .child(lang.t(field_label)))
            .child(
                div()
                    .h(px(36.))
                    .w_full()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if focused { t.accent } else { t.border })
                    .bg(t.surface)
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .text_size(px(14.))
                    .child(div().flex_1().min_w_0().child(rename.input.clone())),
            )
            .when_some(rename.error.clone(), |d, error| {
                d.child(div().mt(px(8.)).text_size(px(13.)).line_height(px(18.)).text_color(t.red).child(error))
            })
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .justify_end()
                    .child(
                        equal_buttons(2, 8.)
                            .child(button("rename-cancel", lang.t("取消"), false, !busy, cx))
                            .child(button("rename-save", lang.t(if busy { "保存中…" } else { "保存" }), true, !busy && !empty, cx)),
                    ),
            );
        Some(
            gpui::deferred(
                div()
                    .id("rename-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(16.))
                    .bg(gpui::rgba(0x0000004d))
                    .backdrop_blur(px(4.))
                    .occlude()
                    .key_context("RenameLabel")
                    // A press outside the dialog closes it (Radix's Dialog), unless it is saving.
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| app.close_rename(window, cx)))
                    .child(panel),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    // ------------------------------------------------------------------ demos

    /// `--demo sidebar-…`, as ui-reference/main-window.tsx opens them: `sidebar-accounts`
    /// (the popover), `sidebar-accounts-scoped` and `sidebar-account` (Alex Chen chosen),
    /// `sidebar-folders` (the unified tree opened), `sidebar-label` (账单 open),
    /// `sidebar-label-menu`, `sidebar-rename`, `sidebar-delete` (账单's menu at 80, 483 and
    /// what it opens), `sidebar-tree` and `sidebar-tree-collapsed` (nested labels, 工作
    /// folded), `sidebar-drag-label` and `sidebar-drag-archive` (the first conversation
    /// dragged over 账单 or 归档邮件), and `sidebar-e2e` (see below).
    pub(super) fn sidebar_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar.still = true;
        if demo.starts_with("sidebar-tree") && self.mailbox.core.is_none() {
            for (name, unread, total, color, system, hidden) in TREE_FOLDERS {
                self.mailbox.folders.push(Folder {
                    id: format!("acct-personal:{name}"),
                    account_id: "acct-personal".into(),
                    role: "label".into(),
                    name: name.into(),
                    unread,
                    total,
                    color: color.map(str::to_owned),
                    path_segments: None,
                    imap_path: None,
                    is_system: system,
                    is_hidden: hidden,
                });
            }
        }
        let scoped = demo == "sidebar-account"
            || ["sidebar-accounts-scoped", "sidebar-label", "sidebar-rename", "sidebar-delete", "sidebar-tree", "sidebar-drag-label"]
                .iter()
                .any(|p| demo.starts_with(p));
        if scoped {
            self.select_account(Some("acct-personal".into()), window, cx);
        }
        let bills = "acct-personal:账单";
        match demo {
            "sidebar-accounts" | "sidebar-accounts-scoped" => self.open_account_menu(window, cx),
            "sidebar-folders" => {
                self.sidebar.folders_open = true;
                self.sidebar.accounts_open = self.mailbox.accounts.iter().map(|a| a.id.clone()).collect();
                self.sidebar.hidden_open = self.sidebar.accounts_open.clone();
            }
            "sidebar-label" => self.select_folder("label", Some(bills.into()), cx),
            "sidebar-tree" => {
                self.sidebar.hidden_open.insert(String::new());
            }
            "sidebar-tree-collapsed" => {
                let key = serde_json::to_string(&["acct-personal", "工作"]).unwrap_or_default();
                self.toggle_label_children(&key, cx);
            }
            "sidebar-label-menu" | "sidebar-rename" | "sidebar-delete" => {
                self.open_label_menu(bills, point(px(80.), px(483.)), window, cx);
                let item = match demo {
                    "sidebar-rename" => Some(LabelItem::Rename),
                    "sidebar-delete" => Some(LabelItem::Delete),
                    _ => None,
                };
                let ix = item.and_then(|item| {
                    self.mailbox.folders.iter().find(|f| f.id == bills).and_then(|f| self.label_items(f).iter().position(|&i| i == item))
                });
                if let Some(ix) = ix {
                    self.activate_label_item(ix, window, cx);
                }
            }
            "sidebar-drag-label" | "sidebar-drag-archive" => {
                // A press on the first conversation (420, 200), then the pointer over the
                // row's middle as WebKit lays it out: 账单 at 483, 归档邮件 at 321.
                let (target, y) = if demo == "sidebar-drag-label" {
                    (DropTarget::Folder { id: bills.into(), account: "acct-personal".into(), name: "账单".into() }, 483.)
                } else {
                    (DropTarget::Role("archive"), 321.)
                };
                if let Some(id) = self.visible_ids().into_iter().next() {
                    self.sidebar.drag = Some(Drag { ids: vec![id], from: point(px(420.), px(200.)), at: point(px(80.), px(y)), active: true });
                    self.sidebar.over = Some(target);
                }
            }
            // An end-to-end run against a database (`--data-dir … --demo sidebar-e2e`): the
            // first mailbox chosen, its first label opened and coloured, the first
            // conversation of its Inbox dropped on that label, then all mailboxes again.
            // What changed is printed, for a check with sqlite3.
            "sidebar-e2e" => self.sidebar_end_to_end(window, cx),
            _ => {}
        }
        cx.notify();
    }

    /// Each step once the list has read what the step before asked of it (app/list.rs).
    fn sidebar_end_to_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.mailbox.accounts.first().map(|a| a.id.clone()) else { return };
        self.select_account(Some(account.clone()), window, cx);
        // Each drag goes through the same hover / release steps the pointer drives.
        fn drag_onto(app: &mut WaftApp, id: String, target: DropTarget, window: &mut Window, cx: &mut Context<WaftApp>) {
            app.sidebar.drag = Some(Drag { ids: vec![id.clone()], from: point(px(420.), px(200.)), at: point(px(80.), px(483.)), active: true });
            app.drag_hover(&target, true, cx);
            eprintln!("[sidebar-e2e] dragging {id} over {target:?}: accepted {}", app.sidebar.over.is_some());
            app.drag_released(window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let limit = Duration::from_secs(20);
            super::list::list_settles(&this, cx, limit).await;
            let label = this.update_in(cx, |app, window, cx| {
                eprintln!("[sidebar-e2e] account {account}: {} conversations in its Inbox", app.visible_ids().len());
                let first = app.visible_ids().into_iter().next();
                let label = app
                    .mailbox
                    .folders
                    .iter()
                    .find(|f| f.account_id == account && f.role == "label" && !f.is_system && !f.is_hidden)
                    .map(|f| (f.id.clone(), folder_path(f)));
                let Some((label, name)) = label else {
                    eprintln!("[sidebar-e2e] no label in {account}");
                    return None;
                };
                app.set_label_color(&label, LABEL_COLORS[1], cx);
                if let Some(id) = first {
                    drag_onto(app, id.clone(), DropTarget::Folder { id: label.clone(), account: account.clone(), name }, window, cx);
                    eprintln!("[sidebar-e2e] {id} left the Inbox: {}", !app.visible_ids().contains(&id));
                }
                Some(label)
            });
            let Ok(Some(label)) = label else { return };
            super::list::list_settles(&this, cx, limit).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let inbox = app.visible_ids();
                if let [a, b, c, ..] = inbox.as_slice() {
                    drag_onto(app, a.clone(), DropTarget::Role("inbox"), window, cx);
                    drag_onto(app, b.clone(), DropTarget::Role("archive"), window, cx);
                    drag_onto(app, c.clone(), DropTarget::Role("trash"), window, cx);
                }
            });
            super::list::list_settles(&this, cx, limit).await;
            let _ = this.update_in(cx, |app, _, cx| {
                eprintln!("[sidebar-e2e] selected after the drops: {:?}", app.selected);
                let system =
                    app.mailbox.folders.iter().find(|f| f.account_id == account && f.role == "label" && f.is_system).map(|f| f.id.clone());
                if let Some(system) = system {
                    app.set_label_hidden(&system, true, cx);
                    let hidden = app.mailbox.folders.iter().any(|f| f.id == system && f.is_hidden);
                    app.set_label_hidden(&system, false, cx);
                    let back = app.mailbox.folders.iter().any(|f| f.id == system && !f.is_hidden);
                    eprintln!("[sidebar-e2e] {system} hidden {hidden}, then shown again {back}");
                }
                app.select_folder("label", Some(label.clone()), cx);
            });
            super::list::list_settles(&this, cx, limit).await;
            let _ = this.update_in(cx, |app, window, cx| {
                eprintln!("[sidebar-e2e] {label} lists {:?}", app.visible_ids());
                let key = serde_json::to_string(&[account.as_str(), "e2e"]).unwrap_or_default();
                app.toggle_label_children(&key, cx);
                eprintln!("[sidebar-e2e] collapsed {:?}", app.sidebar.collapsed);
                // Back to every mailbox, then the last one.
                app.select_account(None, window, cx);
            });
            super::list::list_settles(&this, cx, limit).await;
            let last = this.update_in(cx, |app, window, cx| {
                eprintln!("[sidebar-e2e] all mailboxes: {} conversations in the Inbox", app.visible_ids().len());
                let last = app.mailbox.accounts.last().map(|a| a.id.clone());
                if let Some(last) = &last {
                    app.select_account(Some(last.clone()), window, cx);
                }
                last
            });
            let Ok(Some(last)) = last else { return };
            super::list::list_settles(&this, cx, limit).await;
            let _ = this.update(cx, |app, _| {
                eprintln!("[sidebar-e2e] account {last}: {} conversations in its Inbox", app.visible_ids().len());
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pill's path is set by the clock, not by how many frames are drawn: one drawn every
    /// 8ms and one drawn only twice in 600ms are in the same place at the same moments.
    #[test]
    fn the_pill_moves_by_the_clock_however_few_frames_are_drawn() {
        crate::motion::with_reduced_motion(false, || {
            let pills = [FolderPill::default(), FolderPill::default()];
            let t0 = Instant::now();
            for pill in &pills {
                let mut rows = pill.rows.borrow_mut();
                rows.insert("nav-inbox".into(), Bounds::new(gpui::point(px(8.), px(100.)), gpui::size(px(200.), px(32.))));
                rows.insert("nav-archive".into(), Bounds::new(gpui::point(px(8.), px(200.)), gpui::size(px(200.), px(32.))));
                drop(rows);
                pill.follow("nav-inbox", t0);
                assert!(pill.follow("nav-archive", t0));
                assert_eq!(pill.set_off().map(|(_, from, at)| (from, at)), Some(((0., -100., 0.), (0., -100., 0.))));
            }
            let ms = |n: u64| t0 + std::time::Duration::from_millis(n);
            for n in (8..=600).step_by(8) {
                pills[0].follow("nav-archive", ms(n));
            }
            pills[1].follow("nav-archive", ms(300));
            pills[1].follow("nav-archive", ms(600));
            for n in [0, 40, 120, 300, 600] {
                assert_eq!(pills[0].at(ms(n)), pills[1].at(ms(n)));
            }
            // Under way after 40ms, at rest by 600ms.
            assert!(pills[0].at(ms(40)).1 < -20.);
            assert!(!pills[1].follow("nav-archive", ms(600)));
            assert_eq!(pills[1].at(ms(600)), (0., 0., 0.));
        });
    }

    #[test]
    fn the_account_popover_opens_below_the_button_where_each_platform_puts_it() {
        if cfg!(target_os = "macos") {
            // Below the traffic lights' 52px row; folded, below the toggle's row too.
            assert_eq!(trigger_bottom(false), 95.375);
            assert_eq!(trigger_bottom(true), 124.);
        } else {
            // Centred in the 52px row beside the toggle; folded, below the toggle's row.
            assert_eq!(trigger_bottom(false), 47.6875);
            assert_eq!(trigger_bottom(true), 84.);
        }
    }

    fn account(id: &str, gmail: bool) -> Account {
        Account {
            id: id.into(),
            email: format!("{id}@example.test"),
            display_name: id.into(),
            provider: if gmail { "gmail".into() } else { "customImap".into() },
            color: "#397afb".into(),
            unread: 0,
            gmail_labels: gmail,
            alias: String::new(),
            auth_method: if gmail { "oauth".into() } else { "password".into() },
            group: String::new(),
            needs_reauth: false,
            pop3: false,
        }
    }

    fn label(account: &str, name: &str) -> Folder {
        Folder {
            id: format!("{account}:{name}"),
            account_id: account.into(),
            role: "label".into(),
            name: name.into(),
            unread: 0,
            total: 0,
            color: None,
            path_segments: None,
            imap_path: None,
            is_system: false,
            is_hidden: false,
        }
    }

    #[test]
    fn sidebar_counts_each_mailbox_once_when_server_and_default_folders_share_a_role() {
        let folders = [
            Folder { role: "drafts".into(), total: 1, ..label("a", "DRAFTS") },
            Folder { role: "drafts".into(), total: 1, ..label("a", "Drafts") },
            Folder { role: "drafts".into(), total: 3, ..label("b", "Drafts") },
            Folder { role: "inbox".into(), total: 9, unread: 2, ..label("a", "INBOX") },
        ];
        assert_eq!(sidebar_count(&folders, "drafts", Some("a")), 1);
        assert_eq!(sidebar_count(&folders, "drafts", Some("b")), 3);
        assert_eq!(sidebar_count(&folders, "drafts", None), 4);
        assert_eq!(sidebar_count(&folders, "inbox", None), 2);
    }

    fn shape(rows: &[LabelRow]) -> Vec<(String, usize, bool, bool)> {
        rows.iter().map(|r| (r.label.clone(), r.depth, r.has_children, r.folder.is_some())).collect()
    }

    #[test]
    fn gmail_labels_nest_by_their_slashes() {
        let accounts = [account("g", true)];
        let folders = [label("g", "工作"), label("g", "工作/客户"), label("g", "工作/客户/2026"), label("g", "工作/周报"), label("g", "旅行")];
        let refs: Vec<&Folder> = folders.iter().collect();
        let rows = label_rows(&refs, &accounts, &[]);
        assert_eq!(
            shape(&rows),
            vec![
                ("工作".into(), 0, true, true),
                ("客户".into(), 1, true, true),
                ("2026".into(), 2, false, true),
                ("周报".into(), 1, false, true),
                ("旅行".into(), 0, false, true),
            ]
        );
        assert_eq!(rows[0].key, r#"["g","工作"]"#);
        assert_eq!(rows[1].key, r#"["g","工作","客户"]"#);
        // Folding 工作 hides everything under it.
        let folded = label_rows(&refs, &accounts, &[r#"["g","工作"]"#.to_owned()]);
        assert_eq!(shape(&folded), vec![("工作".into(), 0, true, true), ("旅行".into(), 0, false, true)]);
    }

    #[test]
    fn a_path_without_its_parent_folder_gets_a_row_that_only_folds() {
        let accounts = [account("g", true)];
        let folders = [label("g", "A/B")];
        let refs: Vec<&Folder> = folders.iter().collect();
        assert_eq!(shape(&label_rows(&refs, &accounts, &[])), vec![("A".into(), 0, true, false), ("B".into(), 1, false, true)]);
    }

    #[test]
    fn imap_names_stay_whole_unless_the_server_lists_a_path() {
        let accounts = [account("i", false)];
        let mut listed = label("i", "Receipts");
        listed.path_segments = Some(vec!["Work".into(), "Receipts".into()]);
        let folders = [label("i", "A/B"), listed];
        let refs: Vec<&Folder> = folders.iter().collect();
        let rows = label_rows(&refs, &accounts, &[]);
        assert_eq!(
            shape(&rows),
            vec![("A/B".into(), 0, false, true), ("Work".into(), 0, true, false), ("Receipts".into(), 1, false, true)]
        );
        assert_eq!(rows[0].key, "i:A/B", "a folder of its own is keyed by its id");
    }

    #[test]
    fn system_labels_and_duplicates_stay_whole_on_the_top_level() {
        let accounts = [account("g", true)];
        let mut system = label("g", "重要/x");
        system.is_system = true;
        let mut twin = label("g", "Work");
        twin.id = "g:twin".into();
        twin.path_segments = Some(vec!["Work".into()]);
        let folders = [label("g", "Work"), system, twin];
        let refs: Vec<&Folder> = folders.iter().collect();
        let rows = label_rows(&refs, &accounts, &[]);
        assert_eq!(
            rows.iter().map(|r| (r.key.as_str(), r.label.as_str())).collect::<Vec<_>>(),
            vec![(r#"["g","Work"]"#, "Work"), ("g:重要/x", "重要/x"), ("g:twin", "Work")]
        );
    }

    #[test]
    fn mailbox_groups_put_the_ungrouped_first_and_keep_their_order() {
        let mut a = account("a", false);
        a.group = "工作".into();
        let b = account("b", false);
        let mut c = account("c", false);
        c.group = "家庭".into();
        let mut d = account("d", false);
        d.group = "工作".into();
        let accounts = [a, b, c, d];
        let groups: Vec<(String, Vec<&str>)> =
            mailbox_groups(&accounts).into_iter().map(|(g, m)| (g, m.into_iter().map(|a| a.id.as_str()).collect())).collect();
        assert_eq!(groups, vec![("".into(), vec!["b"]), ("工作".into(), vec!["a", "d"]), ("家庭".into(), vec!["c"])]);
    }

    fn target(account: &str, folder: &str, inbox: bool) -> Target {
        Target {
            id: "t".into(),
            account_id: account.into(),
            folder_id: folder.into(),
            in_inbox: inbox,
            in_sent: false,
            is_draft: false,
            is_archived: !inbox,
            is_trash: false,
            is_spam: false,
            snooze_until: None,
        }
    }

    #[test]
    fn drops_are_taken_only_where_something_would_move() {
        let inbox = [target("a", "a:inbox", true)];
        assert!(!accepts(&DropTarget::Role("inbox"), &inbox));
        assert!(accepts(&DropTarget::Role("archive"), &inbox));
        assert!(accepts(&DropTarget::Role("trash"), &inbox));
        let archived = [target("a", "a:archive", false)];
        assert!(accepts(&DropTarget::Role("inbox"), &archived));
        assert!(!accepts(&DropTarget::Role("archive"), &archived));
        let folder = |id: &str, account: &str| DropTarget::Folder { id: id.into(), account: account.into(), name: "x".into() };
        assert!(accepts(&folder("a:x", "a"), &inbox));
        assert!(!accepts(&folder("b:x", "b"), &inbox), "another mailbox's folder");
        assert!(!accepts(&folder("a:x", "a"), &[target("a", "a:x", false)]), "already there");
        assert!(!accepts(&DropTarget::Role("sent"), &inbox));
    }

    #[test]
    fn saved_keys_are_read_leniently() {
        assert_eq!(parse_collapsed(r#"["a",1,"b","a"]"#), vec!["a".to_owned(), "b".to_owned()]);
        assert!(parse_collapsed("{}").is_empty());
        assert!(parse_collapsed("not json").is_empty());
    }

    #[test]
    fn folder_paths_prefer_the_listed_path() {
        let mut f = label("i", "Receipts");
        assert_eq!(folder_path(&f), "Receipts");
        f.imap_path = Some("INBOX/Receipts".into());
        assert_eq!(folder_path(&f), "INBOX/Receipts");
        f.path_segments = Some(vec!["INBOX".into(), "Receipts".into()]);
        assert_eq!(folder_path(&f), "INBOX › Receipts");
    }
}
