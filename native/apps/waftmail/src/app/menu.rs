//! Right-click and drop-down menus, as the Radix menus in MessageList.tsx and ThreadReader.tsx
//! are styled (`waftmail-context-content`): a 192px card with 12px corners, 4px padding, a
//! strong border and the modal shadow, items 12.5px with 10px/6px padding and 8px corners,
//! the highlighted one on the wash. The highlight follows the pointer and the arrow keys;
//! Enter or a click runs the item, Escape or a click elsewhere closes the menu. A submenu
//! opens to the right of its item, 4px away (or to the left when there is no room).

use std::time::Duration;

use gpui::{
    div, ease_out_quint, point, prelude::*, px, Animation, AnimationExt, Context, FocusHandle, FontWeight,
    KeyDownEvent, MouseButton, Pixels, Point, Rgba, SharedString, TextRun, Window,
};

use super::{MenuAction, WaftApp, MONO};
use crate::theme::{shadows, Theme};
use crate::widgets::{icon, tabular_nums};

/// What appears at the right of an item.
#[derive(Clone)]
pub enum Hint {
    /// The single-key shortcut (`text-[10.5px] font-mono`).
    Key(String),
    /// A detail such as a snooze time (`pl-3 text-[11px] tabular-nums`).
    Detail(String),
    /// A setting that is on (`Check w-3.5 h-3.5 opacity-90` at the right).
    Check,
    /// Not at the right but a second line under the label: the mailbox a folder belongs to,
    /// in the reader's 移到 submenu (`block truncate text-[10.5px] opacity-70`, the label and
    /// it at most `max-w-52`).
    Below(String),
}

#[derive(Clone)]
pub struct Item {
    pub icon: Option<(&'static str, Rgba)>,
    pub label: String,
    pub hint: Option<Hint>,
    pub danger: bool,
    pub action: MenuAction,
    pub submenu: Option<Vec<Entry>>,
}

#[derive(Clone)]
pub enum Entry {
    Label(String),
    Item(Item),
    Separator,
}

impl Entry {
    pub fn item(icon: &'static str, tint: Rgba, label: String, hint: Option<Hint>, action: MenuAction) -> Entry {
        Entry::Item(Item { icon: Some((icon, tint)), label, hint, danger: false, action, submenu: None })
    }

    fn height(&self) -> f32 {
        match self {
            Entry::Label(_) => LABEL_H,
            Entry::Item(_) => ITEM_H,
            Entry::Separator => SEPARATOR_H,
        }
    }

    fn selectable(&self) -> bool {
        matches!(self, Entry::Item(_))
    }
}

pub const MENU_W: f32 = 192.;
const ITEM_H: f32 = 30.75; // 18.75 line + 2 × 6
const LABEL_H: f32 = 26.5; // 16.5 line + 4 + 6
const SEPARATOR_H: f32 = 9.; // 1 + 2 × 4
const CHROME: f32 = 10.; // 2 × (1 border + 4 padding)
const MARGIN: f32 = 8.;

/// Which of the app's menu designs a menu has.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuStyle {
    /// The conversation menus (MessageList.tsx): 192px, 12.5px items, strong border.
    Standard,
    /// The reader's link menu (SandboxedEmailFrame.tsx): `waftmail-dropdown-menu min-w-32
    /// rounded-xl p-1.5 text-sm`, items `rounded-md px-2 py-1`, as wide as its longest item.
    Link,
    /// The snooze choices below the reader's clock button (SnoozePopover.tsx): `w-max min-w-56
    /// rounded-xl border-strong p-1.5`, a `font-semibold` 11px heading, items `rounded-lg
    /// px-2.5 py-1.5 text-[12.5px]` with the time and the item's number key at the right, and
    /// `自定义提醒时间` below a line. Number keys pick a choice; the arrow keys wrap around.
    Snooze,
    /// The reader's 更多操作 menu (ThreadReader.tsx): `waftmail-dropdown-menu waftmail-reader-menu
    /// min-w-[228px] rounded-[14px] p-1.5 text-[13px]` on the elevated surface with the menu
    /// shadow and no border; items `gap-2.5 rounded-[9px] px-2.5 py-1.5` with 15px icons at 80%,
    /// highlighted in the accent colour with white text (red for the delete item); 0.5px lines
    /// `my-1.5 mx-2`. Its 移到 submenu (`min-w-[176px] rounded-[13px] p-1.5 text-[12.5px]`,
    /// items `gap-2 rounded-[8px]` with 14px icons at 70%) opens 6px beside its item.
    Reader,
    /// The decision model's drop-downs (TriageChips.tsx, TriageTag.tsx): `waftmail-dropdown-menu
    /// min-w-[176px] rounded-[14px] p-1.5 text-[13px]`, items `gap-2 rounded-[9px] px-2.5
    /// py-1.5` with a 14px tick at the left (kept invisible when off), highlighted in the
    /// accent colour with white text; the 分类 chip's shows each category's count at the right
    /// (`tabular-nums text-[11.5px]`); lines `mx-1 my-1 h-px`. Below its trigger, its left
    /// edge on the trigger's (`align="start" sideOffset={6}`).
    Dropdown,
}

const SNOOZE_LABEL_H: f32 = 24.5; // 16.5 line + 2 × 4
const SNOOZE_CUSTOM_H: f32 = 35.75; // mt-1, 1px top border, an item
const SNOOZE_CHROME: f32 = 14.; // 2 × (1 border + 6 padding)
const SNOOZE_MIN_W: f32 = 224.;

const READER_ITEM_H: f32 = 31.5; // 19.5 line (13px × 1.5) + 2 × 6
const READER_SEPARATOR_H: f32 = 12.5; // 0.5 + 2 × 6
const READER_SUB_ITEM_H: f32 = 30.75; // 18.75 line + 2 × 6
const READER_SUB_SEPARATOR_H: f32 = 8.5; // 0.5 + 2 × 4
const READER_CHROME: f32 = 12.; // 2 × 6 padding
const READER_MIN_W: f32 = 228.;
const READER_SUB_MIN_W: f32 = 176.;

const LINK_ITEM_H: f32 = 28.; // 20 line + 2 × 4
const LINK_CHROME: f32 = 12.; // 2 × 6 padding

const DROPDOWN_SEPARATOR_H: f32 = 9.; // 1 + 2 × 4
const DROPDOWN_MIN_W: f32 = 176.;

pub struct MenuState {
    pub style: MenuStyle,
    /// Where the menu was asked for (the pointer, or below a button).
    pub origin: Point<Pixels>,
    /// A right-click menu, placed against the pointer as Radix's ContextMenu places it.
    pub at_pointer: bool,
    pub entries: Vec<Entry>,
    pub width: f32,
    pub highlighted: Option<usize>,
    /// The item whose submenu is open, and the highlighted entry in it.
    pub sub: Option<(usize, Option<usize>)>,
    /// The snooze choice each numbered item of a snooze popover stands for, in order.
    pub snooze_ids: Vec<crate::snooze::SnoozeId>,
    pub focus: FocusHandle,
    /// The top of the button a popover hangs from, when it may open above it instead (Radix's
    /// `flip`: the 逐封处理 bar's 稍后 sits at the bottom of the window, app/flow.rs).
    pub above: Option<f32>,
    /// The button a drop-down belongs to (`data-state="open"` on it), as `app/triage.rs` names it.
    pub trigger: Option<&'static str>,
}

fn height_of(entries: &[Entry]) -> f32 {
    CHROME + entries.iter().map(Entry::height).sum::<f32>()
}

fn top_of(entries: &[Entry], ix: usize) -> f32 {
    5. + entries[..ix].iter().map(Entry::height).sum::<f32>()
}

/// Where Radix (floating-ui) puts a panel of length `len` on the side axis, `gap` away from a
/// reference spanning `start..end`: after it, or before it when it doesn't fit there (`flip`,
/// keeping the side that overflows less when neither fits).
pub(super) fn flip(start: f32, end: f32, gap: f32, len: f32, limit: f32) -> f32 {
    let after = end + gap;
    let before = start - gap - len;
    let over_after = (after + len - limit).max(0.);
    let over_before = (-before).max(0.);
    if over_after <= 0. || over_after <= over_before { after } else { before }
}

/// Where Radix puts a panel of length `len` on the alignment axis, aligned to the start of a
/// reference spanning `start..end`: moved back inside `0..limit` (`shift`), but never so far
/// that it stops touching the reference (`limitShift`).
pub(super) fn shift(start: f32, end: f32, len: f32, limit: f32) -> f32 {
    start.min(limit - len).max(0.).max(start - len).min(end)
}

fn step(entries: &[Entry], from: Option<usize>, delta: isize) -> Option<usize> {
    let n = entries.len() as isize;
    if n == 0 {
        return None;
    }
    let mut i = match from {
        Some(i) => i as isize,
        None if delta > 0 => -1,
        None => n,
    };
    for _ in 0..n {
        i += delta;
        if i < 0 || i >= n {
            // Radix menus stop at the ends rather than wrapping.
            return from;
        }
        if entries[i as usize].selectable() {
            return Some(i as usize);
        }
    }
    from
}

impl MenuState {
    pub fn new(origin: Point<Pixels>, at_pointer: bool, entries: Vec<Entry>, cx: &mut Context<WaftApp>) -> MenuState {
        MenuState {
            style: MenuStyle::Standard,
            origin,
            at_pointer,
            entries,
            width: MENU_W,
            highlighted: None,
            sub: None,
            snooze_ids: Vec::new(),
            focus: cx.focus_handle(),
            above: None,
            trigger: None,
        }
    }

    fn sub_entries(&self) -> Option<&[Entry]> {
        let (ix, _) = self.sub?;
        match self.entries.get(ix) {
            Some(Entry::Item(Item { submenu: Some(sub), .. })) => Some(sub),
            _ => None,
        }
    }
}

impl WaftApp {
    /// A right-click menu at the pointer.
    pub(super) fn open_context_menu(&mut self, pointer: Point<Pixels>, entries: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) {
        let menu = MenuState::new(pointer, true, entries, cx);
        window.focus(&menu.focus, cx);
        // Opened by a mouse-down: keep the focusable element under the pointer (the main
        // window's content) from taking the focus back as that event bubbles on, which left the
        // menu without its arrow keys.
        window.prevent_default();
        self.menu = Some(menu);
        cx.notify();
    }

    /// The reader's link menu at the pointer.
    pub(super) fn open_link_menu(&mut self, pointer: Point<Pixels>, entries: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) {
        let mut menu = MenuState::new(pointer, true, entries, cx);
        menu.style = MenuStyle::Link;
        let widest = menu
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Item(item) => Some(text_width(window, &item.label, 14., ".SystemUIFont", FontWeight::NORMAL, false)),
                _ => None,
            })
            .fold(0f32, f32::max);
        menu.width = (widest + 16. + LINK_CHROME).max(128.);
        window.focus(&menu.focus, cx);
        self.menu = Some(menu);
        cx.notify();
    }

    /// The snooze popover, its right edge on `anchor`'s x and its top 8px below `anchor`'s y
    /// (the button's bottom right corner: `side="bottom" align="end" sideOffset={8}`). The
    /// choice picked last is highlighted, as SnoozePopover focuses it when it opens.
    pub(super) fn open_snooze_popover(
        &mut self,
        anchor: Point<Pixels>,
        ids: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lang = self.lang;
        let t = self.theme();
        let choices = crate::snooze::snooze_choices(self.now_ms(), lang);
        let mut entries = vec![Entry::Label(lang.t("稍后提醒我 (L)"))];
        let snooze_ids: Vec<_> = choices.iter().map(|c| c.id).collect();
        for c in choices {
            entries.push(Entry::item(
                c.id.icon(),
                t.amber,
                c.label,
                Some(Hint::Detail(c.hint)),
                MenuAction::Thread(ids.to_vec(), crate::model::ThreadAction::Snooze(c.until_ms)),
            ));
        }
        entries.push(Entry::item("calendar-days", t.amber, lang.t("自定义提醒时间"), None, MenuAction::CustomSnooze(ids.to_vec())));
        let preferred = self.last_snooze.and_then(|id| snooze_ids.iter().position(|&x| x == id)).unwrap_or(0);
        let mut menu = MenuState::new(anchor, false, entries, cx);
        menu.style = MenuStyle::Snooze;
        menu.width = SNOOZE_MIN_W.max(snooze_width(&menu.entries, window));
        menu.highlighted = Some(1 + preferred);
        menu.snooze_ids = snooze_ids;
        window.focus(&menu.focus, cx);
        self.menu = Some(menu);
        cx.notify();
    }

    /// The reader's 更多操作 menu, its right edge on `anchor`'s x and its top 8px below
    /// `anchor`'s y (the button's bottom right corner: `align="end" sideOffset={8}`). Opened
    /// by a click, so nothing is highlighted until the pointer or an arrow key moves.
    pub(super) fn open_reader_menu(&mut self, anchor: Point<Pixels>, entries: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) {
        let mut menu = MenuState::new(anchor, false, entries, cx);
        menu.style = MenuStyle::Reader;
        menu.width = READER_MIN_W.max(reader_width(&menu.entries, 13., 15., 10., window) + READER_CHROME);
        window.focus(&menu.focus, cx);
        self.menu = Some(menu);
        cx.notify();
    }

    fn press_beside_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        // The layer pressed would take the keys back, and it is going.
        window.prevent_default();
    }

    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            // The keys go back to the account popover or Settings when it was opened over one.
            let settings = self.settings.focus.as_ref().filter(|_| self.settings.open);
            window.focus(self.sidebar.account_menu_focus().or(settings).unwrap_or(&self.focus), cx);
            cx.notify();
        }
    }

    fn activate_menu_entry(&mut self, ix: usize, in_sub: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else { return };
        let entry = if in_sub {
            menu.sub_entries().and_then(|s| s.get(ix)).cloned()
        } else {
            menu.entries.get(ix).cloned()
        };
        let Some(Entry::Item(item)) = entry else { return };
        let chosen = snooze_choice_of(&menu.entries, menu.style, &menu.snooze_ids, menu.sub.map(|(p, _)| p), ix, in_sub);
        if item.submenu.is_some() {
            menu.sub = Some((ix, None));
            cx.notify();
            return;
        }
        if let Some(id) = chosen {
            self.remember_snooze(id, cx);
        }
        self.close_menu(window, cx);
        self.run_menu_action(item.action, window, cx);
    }

    fn menu_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else { return };
        let key = event.keystroke.key.as_str();
        cx.stop_propagation();
        if menu.style == MenuStyle::Snooze {
            let m = &event.keystroke.modifiers;
            if m.platform || m.control || m.alt {
                return;
            }
            let items: Vec<usize> = (0..menu.entries.len()).filter(|&i| menu.entries[i].selectable()).collect();
            let at = menu.highlighted.and_then(|h| items.iter().position(|&i| i == h));
            let n = items.len();
            let to = match key {
                // 1–5 pick that choice at once.
                k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() => {
                    let number = (k.as_bytes()[0] - b'0') as usize;
                    if number >= 1 && number <= menu.snooze_ids.len() {
                        self.activate_menu_entry(number, false, window, cx);
                    }
                    return;
                }
                "down" => at.map_or(0, |a| (a + 1) % n),
                "up" => at.map_or(n - 1, |a| (a + n - 1) % n),
                "home" => 0,
                "end" => n - 1,
                "escape" => {
                    self.close_menu(window, cx);
                    return;
                }
                "enter" | "space" => {
                    if let Some(h) = menu.highlighted {
                        self.activate_menu_entry(h, false, window, cx);
                    }
                    return;
                }
                _ => return,
            };
            menu.highlighted = items.get(to).copied();
            cx.notify();
            return;
        }
        match (key, menu.sub) {
            ("escape", Some((ix, _))) | ("left", Some((ix, _))) => {
                menu.sub = None;
                menu.highlighted = Some(ix);
            }
            ("escape", None) => {
                self.close_menu(window, cx);
                return;
            }
            ("down", Some((ix, h))) | ("up", Some((ix, h))) => {
                let delta = if key == "down" { 1 } else { -1 };
                let next = menu.sub_entries().and_then(|s| step(s, h, delta));
                menu.sub = Some((ix, next));
            }
            ("down", None) | ("up", None) => {
                menu.highlighted = step(&menu.entries, menu.highlighted, if key == "down" { 1 } else { -1 });
            }
            ("right", None) => {
                if let Some(ix) = menu.highlighted {
                    if let Some(Entry::Item(Item { submenu: Some(sub), .. })) = menu.entries.get(ix) {
                        let first = step(sub, None, 1);
                        menu.sub = Some((ix, first));
                    }
                }
            }
            ("enter", _) | ("space", _) => {
                let target = match menu.sub {
                    Some((_, Some(h))) => Some((h, true)),
                    Some((ix, None)) => Some((ix, false)),
                    None => menu.highlighted.map(|h| (h, false)),
                };
                if let Some((ix, in_sub)) = target {
                    if in_sub || menu.sub.is_none() {
                        self.activate_menu_entry(ix, in_sub, window, cx);
                        return;
                    }
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn render_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let menu = self.menu.as_ref()?;
        let t = self.theme();
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let h = match menu.style {
            MenuStyle::Standard => height_of(&menu.entries),
            MenuStyle::Link => LINK_CHROME + menu.entries.len() as f32 * LINK_ITEM_H,
            MenuStyle::Snooze => snooze_height(&menu.entries),
            MenuStyle::Reader => reader_height(&menu.entries, false),
            MenuStyle::Dropdown => dropdown_height(&menu.entries),
        };
        let (ox, oy) = (f32::from(menu.origin.x), f32::from(menu.origin.y));
        // The 分类 chip's counts arrive after it opened and widen it (`max-content`).
        let width = if menu.style == MenuStyle::Dropdown { menu.width.max(self.dropdown_counts_width(menu, window)) } else { menu.width };
        let (x, y) = if menu.style == MenuStyle::Dropdown {
            // Below the trigger (or above it when it doesn't fit, `flip`), its left edge on the
            // trigger's, kept in the window, at whole device pixels.
            let dpr = window.scale_factor();
            let round = |v: f32| (v * dpr).round() / dpr;
            let y = match menu.above {
                Some(top) => flip(top, oy, 6., h, vh),
                None => (oy + 6.).min(vh - h).max(0.),
            };
            (round(ox.min(vw - width).max(0.)), round(y))
        } else if matches!(menu.style, MenuStyle::Snooze | MenuStyle::Reader) {
            // Popover: right edges aligned, 8px below the button, kept in the window, at whole
            // device pixels (floating-ui's `roundByDPR`: 468.72 is drawn at 469).
            let dpr = window.scale_factor();
            let round = |v: f32| (v * dpr).round() / dpr;
            let y = match menu.above {
                // Below the button, or above it when it doesn't fit there (`flip`, no padding).
                Some(top) => flip(top, oy, 8., h, vh),
                None => (oy + 8.).min(vh - h).max(0.),
            };
            (round((ox - menu.width).min(vw - menu.width).max(0.)), round(y))
        } else if menu.at_pointer {
            // ContextMenu: to the right of the pointer, 2px away, top at the pointer; no
            // collision padding.
            (flip(ox, ox, 2., menu.width, vw), shift(oy, oy, h, vh))
        } else {
            // Radix shifts a menu that would leave the window back inside it.
            (ox.min(vw - MARGIN - menu.width).max(MARGIN), oy.min(vh - MARGIN - h).max(MARGIN))
        };

        let dpr = window.scale_factor();
        // In the reader menu an item whose submenu has the focus is not highlighted itself, only
        // marked open (Radix moves the focus into the submenu).
        let main_highlight = if menu.style == MenuStyle::Reader && menu.sub.is_some_and(|s| s.1.is_some()) {
            None
        } else {
            menu.highlighted
        };
        let main = self.menu_panel(t, menu.style, &menu.entries, width, main_highlight, menu.sub.map(|s| s.0), false, y, dpr, cx);
        let sub = menu.sub.and_then(|(ix, highlighted)| {
            let Entry::Item(Item { submenu: Some(entries), .. }) = &menu.entries[ix] else { return None };
            if menu.style == MenuStyle::Reader {
                // SubContent `sideOffset={6}`: 6px beside the item's edge, top aligned with
                // the item's top (Radix's sub menus are aligned to their item, not its padding).
                let sub_w = READER_SUB_MIN_W.max(reader_width(entries, 12.5, 14., 8., window) + READER_CHROME);
                let top = y + 6. + entries_height(&menu.entries[..ix], false);
                let sx = flip(x + 6., x + menu.width - 6., 6., sub_w, vw);
                let sy = shift(top, top + READER_ITEM_H, reader_height(entries, true), vh);
                return Some(
                    div()
                        .absolute()
                        .left(px(sx))
                        .top(px(sy))
                        .child(self.menu_panel(t, MenuStyle::Reader, entries, sub_w, highlighted, None, true, sy, window.scale_factor(), cx)),
                );
            }
            // `min-w-48` for the snooze choices, `min-w-44` for 分类: at least that, wider when a
            // label and its time need it; that width decides which side it opens on.
            let timed = entries.iter().any(|e| matches!(e, Entry::Item(Item { hint: Some(Hint::Detail(_)), .. })));
            let sub_min = if timed { MENU_W } else { 176. };
            let sub_w = sub_min.max(measured_width(entries, window));
            // SubContent: beside its item (inside the 1px border and 4px padding), 4px away,
            // top aligned with the item's top.
            let top = y + top_of(&menu.entries, ix);
            let item_h = menu.entries[ix].height();
            let sx = flip(x + 5., x + menu.width - 5., 4., sub_w, vw);
            let sy = shift(top, top + item_h, height_of(entries), vh);
            Some(
                div()
                    .absolute()
                    .left(px(sx))
                    .top(px(sy))
                    .child(self.menu_panel(t, MenuStyle::Standard, entries, sub_min, highlighted, None, true, sy, window.scale_factor(), cx)),
            )
        });

        // Opened from a row of the account popover or of Settings, it is drawn over that, and a
        // press beside it is for the menu alone.
        let nested = self.sidebar.account_menu_open() || self.settings.open;
        Some(
            gpui::deferred(
                div()
                    .id("menu-layer")
                    .absolute()
                    .size_full()
                    .when(nested, |d| d.occlude())
                    .key_context("Menu")
                    .track_focus(&menu.focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.menu_key_down(e, window, cx)))
                    // A click anywhere outside the panels closes the menu without reaching what
                    // is under it, as Radix's modal context menu does.
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| app.press_beside_menu(window, cx)))
                    .on_mouse_down(MouseButton::Right, cx.listener(|app, _, window, cx| app.press_beside_menu(window, cx)))
                    .child(div().absolute().left(px(x)).top(px(y)).child(main))
                    .children(sub),
            )
            .with_priority(if nested { 4 } else { 2 }),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn menu_panel(
        &self,
        t: &'static Theme,
        style: MenuStyle,
        entries: &[Entry],
        width: f32,
        highlighted: Option<usize>,
        open_sub: Option<usize>,
        in_sub: bool,
        top: f32,
        dpr: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(if in_sub { "submenu" } else { "menu" })
            .occlude()
            .when(!in_sub, |d| d.w(px(width)))
            .when(in_sub, |d| d.min_w(px(width)))
            .rounded(px(12.))
            .map(|d| match style {
                MenuStyle::Standard => d
                    .p(px(4.))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.surface_elevated)
                    .shadow(shadows(&t.modal_shadow))
                    .text_size(px(12.5))
                    .line_height(px(18.75)),
                // `.waftmail-dropdown-menu`: translucent over what is behind, blurred 28px with
                // 185% saturation.
                MenuStyle::Link => d
                    .p(px(6.))
                    .bg(t.menu_bg)
                    .backdrop_blur(px(28.))
                    .backdrop_saturate(1.85)
                    .shadow(shadows(&t.menu_shadow))
                    .text_size(px(14.))
                    .line_height(px(20.)),
                MenuStyle::Snooze => d
                    .p(px(6.))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.surface_elevated)
                    .shadow(shadows(&t.modal_shadow))
                    .text_size(px(12.5))
                    .line_height(px(18.75)),
                MenuStyle::Reader => d
                    .p(px(6.))
                    .rounded(px(if in_sub { 13. } else { 14. }))
                    .bg(t.surface_elevated)
                    .shadow(shadows(&t.menu_shadow))
                    .when(in_sub, |d| d.w(px(width)))
                    .text_size(px(if in_sub { 12.5 } else { 13. }))
                    .line_height(px(if in_sub { 18.75 } else { 19.5 })),
                MenuStyle::Dropdown => d
                    .p(px(6.))
                    .rounded(px(14.))
                    .bg(t.menu_bg)
                    .backdrop_blur(px(28.))
                    .backdrop_saturate(1.85)
                    .shadow(shadows(&t.menu_shadow))
                    .text_size(px(13.))
                    .line_height(px(19.5)),
            })
            .text_color(t.ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .children(entries.iter().enumerate().map(|(ix, entry)| match entry {
                Entry::Label(text) => div()
                    .px(px(10.))
                    .pt(px(4.))
                    .pb(px(if style == MenuStyle::Snooze { 4. } else { 6. }))
                    .text_size(px(11.))
                    .line_height(px(16.5))
                    .font_weight(if style == MenuStyle::Snooze { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                    .text_color(t.ink_3)
                    .child(text.clone())
                    .into_any_element(),
                Entry::Separator if style == MenuStyle::Dropdown => {
                    div().mx(px(4.)).my(px(4.)).h(px(1.)).bg(t.border_subtle).into_any_element()
                }
                Entry::Item(item) if style == MenuStyle::Dropdown => {
                    let lit = highlighted == Some(ix);
                    let fg: Rgba = if lit { gpui::white().into() } else { t.ink };
                    // The tick takes the text's colour, or stays invisible (`opacity-0`).
                    let tick = item.icon.map(|(name, tint)| icon(name, 14., if tint.a == 0. { tint } else { fg }));
                    let count = self.dropdown_count(ix).map(|n| {
                        div()
                            .text_size(px(11.5))
                            .line_height(px(17.25))
                            .font_features(tabular_nums())
                            .text_color(if lit { Theme::alpha(gpui::white().into(), 0.8) } else { t.ink_3 })
                            .child(n)
                    });
                    div()
                        .id(SharedString::from(format!("menu-main-{ix}")))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(9.))
                        .text_color(fg)
                        .when(lit, |d| d.bg(t.accent))
                        .children(tick)
                        .child(div().flex_1().whitespace_nowrap().child(item.label.clone()))
                        .children(count)
                        .on_mouse_move(cx.listener(move |app, _, _, cx| app.point_at_menu_entry(ix, in_sub, cx)))
                        .on_click(cx.listener(move |app, _, window, cx| app.activate_menu_entry(ix, in_sub, window, cx)))
                        .into_any_element()
                }
                Entry::Separator if style == MenuStyle::Reader => {
                    // `my-1.5 h-[0.5px]` (`my-1` in the submenu): WebKit snaps the 0.5px line to
                    // device pixels, so at 1x it is one pixel where its top is a whole pixel and
                    // gone where it is half way (`roundToDevicePixel` of both edges).
                    let (gap, inset) = if in_sub { (4., 6.) } else { (6., 8.) };
                    let line_top = top + 6. + entries_height(&entries[..ix], in_sub) + gap;
                    let (from, to) = ((line_top * dpr).round(), ((line_top + 0.5) * dpr).round());
                    let line = (to > from).then(|| {
                        div()
                            .absolute()
                            .left(px(inset))
                            .right(px(inset))
                            .top(px(gap + (from / dpr - line_top)))
                            .h(px((to - from) / dpr))
                            .bg(t.border_strong)
                    });
                    // Measured rather than stated: GPUI rounds a stated 12.5px height to 12.
                    div().relative().child(crate::compose::exact::exact_box(0., gap * 2. + 0.5)).children(line).into_any_element()
                }
                Entry::Separator => div().my(px(4.)).h(px(1.)).bg(t.border_subtle).into_any_element(),
                Entry::Item(item) if style == MenuStyle::Reader => {
                    let lit = highlighted == Some(ix);
                    // A submenu's item while the pointer or focus is in its submenu
                    // (`data-[state=open]:bg-wash`).
                    let open = open_sub == Some(ix) && !lit;
                    let fg: Rgba = if lit {
                        gpui::white().into()
                    } else if item.danger {
                        t.red
                    } else {
                        t.ink
                    };
                    let lit_bg = if item.danger { crate::theme::LIGHT.red } else { t.accent };
                    let (icon_size, icon_alpha, gap, radius) = if in_sub { (14., 0.7, 8., 8.) } else { (15., 0.8, 10., 9.) };
                    let item_icon = item.icon.map(|(name, tint)| {
                        // Icons take the text colour; the delete item's is not dimmed. A folder's
                        // own colour (an inline style in the app) stays when highlighted.
                        let base = if tint == t.ink || item.danger { fg } else { tint };
                        icon(name, icon_size, if item.danger { base } else { Theme::alpha(base, icon_alpha) })
                    });
                    // The 移到 submenu's folders: the name with its mailbox below, at most 208px.
                    let label = match &item.hint {
                        Some(Hint::Below(below)) => div()
                            .max_w(px(208.))
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(item.label.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .line_height(px(15.75))
                                    .text_color(Theme::alpha(fg, 0.7))
                                    .child(below.clone()),
                            ),
                        _ => div().flex_1().whitespace_nowrap().child(item.label.clone()),
                    };
                    let hint: Option<gpui::AnyElement> = match &item.hint {
                        Some(Hint::Key(k)) => Some(
                            div()
                                .text_size(px(11.))
                                .font_family(MONO)
                                .text_color(Theme::alpha(fg, 0.55))
                                .child(k.clone())
                                .into_any_element(),
                        ),
                        Some(Hint::Check) => Some(icon("check", 14., Theme::alpha(fg, 0.9)).into_any_element()),
                        _ if item.submenu.is_some() => Some(icon("chevron-right", 14., Theme::alpha(fg, 0.6)).into_any_element()),
                        _ => None,
                    };
                    div()
                        .id(SharedString::from(format!("menu-{}-{ix}", if in_sub { "sub" } else { "main" })))
                        .flex()
                        .items_center()
                        .gap(px(gap))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(radius))
                        .text_color(fg)
                        .when(lit, |d| d.bg(lit_bg))
                        .when(open, |d| d.bg(t.wash))
                        .children(item_icon)
                        .child(label)
                        .children(hint)
                        // Clicked by name in the end-to-end runs (app/mail/probe.rs).
                        .children(super::mail::probe::probe(format!("reader-menu-{}-{ix}", if in_sub { "sub" } else { "main" })))
                        .on_mouse_move(cx.listener(move |app, _, _, cx| app.point_at_menu_entry(ix, in_sub, cx)))
                        .on_click(cx.listener(move |app, _, window, cx| app.activate_menu_entry(ix, in_sub, window, cx)))
                        .into_any_element()
                }
                Entry::Item(item) => {
                    let lit = highlighted == Some(ix) || open_sub == Some(ix);
                    let (fg, lit_bg) = if item.danger {
                        (t.red, gpui::rgba(0xdc26261a).into())
                    } else {
                        (t.ink, t.wash)
                    };
                    let hint: Option<gpui::AnyElement> = match &item.hint {
                        Some(Hint::Key(k)) => Some(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .text_size(px(10.5))
                                .font_family(MONO)
                                .text_color(if item.danger { Theme::alpha(t.red, 0.7) } else { t.ink_3 })
                                .child(k.clone())
                                .when(item.submenu.is_some(), |d| d.child(icon("chevron-right", 12., t.ink_3)))
                                .into_any_element(),
                        ),
                        Some(Hint::Detail(d)) => Some(
                            div()
                                .pl(px(12.))
                                .text_size(px(11.))
                                .text_color(t.ink_3)
                                .font_features(tabular_nums())
                                .whitespace_nowrap()
                                .child(d.clone())
                                .into_any_element(),
                        ),
                        Some(Hint::Check) => Some(icon("check", 14., t.ink_2).into_any_element()),
                        None | Some(Hint::Below(_)) if item.submenu.is_some() => Some(icon("chevron-right", 12., t.ink_3).into_any_element()),
                        None | Some(Hint::Below(_)) => None,
                    };
                    let item_icon = item.icon.map(|(name, tint)| icon(name, 14., if item.danger { t.red } else { tint }));
                    // Two layouts, as in MessageList.tsx: a shortcut or chevron sits at the far
                    // right of a `justify-between` row (MENU_ITEM_KEYED); a detail such as a
                    // snooze time follows a `flex-1` label in a `gap-2` row.
                    let keyed = matches!(item.hint, Some(Hint::Key(_))) || (item.hint.is_none() && item.submenu.is_some());
                    let label = div().whitespace_nowrap().child(item.label.clone());
                    let row = div()
                        .id(SharedString::from(format!("menu-{}-{ix}", if in_sub { "sub" } else { "main" })))
                        .flex()
                        .items_center();
                    let row = if keyed {
                        row.justify_between()
                            .child(div().flex().items_center().gap(px(8.)).children(item_icon).child(label))
                    } else {
                        row.gap(px(8.)).children(item_icon).child(label.flex_1())
                    };
                    let (pad_x, pad_y, radius) = if style == MenuStyle::Link { (8., 4., 6.) } else { (10., 6., 8.) };
                    // A snooze choice's number key (`kbd ml-1 w-4 text-center`), and the custom
                    // time below a line (`mt-1 border-t`).
                    let snooze = style == MenuStyle::Snooze && !in_sub;
                    let number = (snooze && matches!(item.hint, Some(Hint::Detail(_)))).then(|| {
                        div()
                            .ml(px(4.))
                            .w(px(16.))
                            .flex()
                            .justify_center()
                            .text_size(px(10.5))
                            .font_family(MONO)
                            .text_color(t.ink_3)
                            .child(ix.to_string())
                    });
                    let custom = snooze && item.hint.is_none();
                    row
                        .px(px(pad_x))
                        .py(px(pad_y))
                        .rounded(px(radius))
                        .text_color(fg)
                        .when(lit, |d| d.bg(lit_bg))
                        .when(custom, |d| d.mt(px(4.)).border_t_1().border_color(t.border))
                        .children(hint)
                        .children(number)
                        .on_mouse_move(cx.listener(move |app, _, _, cx| app.point_at_menu_entry(ix, in_sub, cx)))
                        .on_click(cx.listener(move |app, _, window, cx| app.activate_menu_entry(ix, in_sub, window, cx)))
                        .into_any_element()
                }
            }))
            .with_animation(
                if in_sub { "submenu-in" } else { "menu-in" },
                Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
                // waftmail-pop-in: from opacity 0, scale 0.95 and 2px up; under Reduce Motion
                // index.css's rule ends the keyframes at once.
                |el, delta| {
                    let delta = if crate::motion::reduced_motion() { 1. } else { delta };
                    el.opacity(delta).mt(px(-2. * (1. - delta)))
                },
            )
    }
}

impl WaftApp {
    /// The pointer over a menu entry: it is highlighted. Pointing at another item closes an
    /// open submenu; pointing at a submenu's item opens it.
    fn point_at_menu_entry(&mut self, ix: usize, in_sub: bool, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.as_mut() else { return };
        if in_sub {
            if let Some((s, h)) = menu.sub {
                if h != Some(ix) {
                    menu.sub = Some((s, Some(ix)));
                    cx.notify();
                }
            }
        } else if menu.highlighted != Some(ix) || (menu.sub.is_some() && menu.sub.map(|s| s.0) != Some(ix)) || menu.sub.is_some_and(|s| s.1.is_some()) {
            menu.highlighted = Some(ix);
            let has_sub = matches!(menu.entries.get(ix), Some(Entry::Item(Item { submenu: Some(_), .. })));
            menu.sub = if has_sub { Some((ix, None)) } else { None };
            cx.notify();
        }
    }
}

/// A drop-down's height: its padding, 31.5px items and 9px lines.
fn dropdown_height(entries: &[Entry]) -> f32 {
    READER_CHROME
        + entries
            .iter()
            .map(|e| match e {
                Entry::Separator => DROPDOWN_SEPARATOR_H,
                _ => READER_ITEM_H,
            })
            .sum::<f32>()
}

/// A drop-down's width without counts: at least 176px, or its widest item (the 10px padding,
/// the tick and the 8px gap, the label) and the panel's padding.
pub(super) fn dropdown_width(entries: &[Entry], window: &Window) -> f32 {
    let widest = entries
        .iter()
        .filter_map(|e| match e {
            Entry::Item(item) => Some(20. + 14. + 8. + text_width(window, &item.label, 13., ".SystemUIFont", FontWeight::NORMAL, false)),
            _ => None,
        })
        .fold(0., f32::max);
    DROPDOWN_MIN_W.max(widest + READER_CHROME)
}

impl WaftApp {
    /// The count at the right of the 分类 chip's item `ix` (TriageChips: the counts read as
    /// it opened; empty until they come).
    fn dropdown_count(&self, ix: usize) -> Option<String> {
        let menu = self.menu.as_ref()?;
        if menu.trigger != Some(super::triage::CHIP_MENU) {
            return None;
        }
        let (id, _) = super::triage::CATEGORIES.get(ix)?;
        Some(self.triage.counts.as_ref().and_then(|c| c.categories.get(*id)).map(|n| n.to_string()).unwrap_or_default())
    }

    /// The 分类 chip's drop-down is as wide as its widest item with its count.
    fn dropdown_counts_width(&self, menu: &MenuState, window: &Window) -> f32 {
        if menu.trigger != Some(super::triage::CHIP_MENU) {
            return 0.;
        }
        let widest = menu
            .entries
            .iter()
            .enumerate()
            .filter_map(|(ix, e)| match e {
                Entry::Item(item) => {
                    let count = self.dropdown_count(ix).unwrap_or_default();
                    let count_w = if count.is_empty() { 0. } else { 8. + text_width(window, &count, 11.5, ".SystemUIFont", FontWeight::NORMAL, true) };
                    Some(20. + 14. + 8. + text_width(window, &item.label, 13., ".SystemUIFont", FontWeight::NORMAL, false) + count_w)
                }
                _ => None,
            })
            .fold(0., f32::max);
        widest + READER_CHROME
    }
}

/// The reader menu's height: its padding, items and lines (`sub`: the 移到 submenu's sizes).
fn reader_height(entries: &[Entry], sub: bool) -> f32 {
    READER_CHROME + entries_height(entries, sub)
}

fn entries_height(entries: &[Entry], sub: bool) -> f32 {
    entries
        .iter()
        .map(|e| match (e, sub) {
            (Entry::Separator, false) => READER_SEPARATOR_H,
            (Entry::Separator, true) => READER_SUB_SEPARATOR_H,
            // A folder with its mailbox's 15.75px line (10.5px × 1.5) below the name.
            (Entry::Item(Item { hint: Some(Hint::Below(_)), .. }), true) => READER_SUB_ITEM_H + 15.75,
            (_, false) => READER_ITEM_H,
            (_, true) => READER_SUB_ITEM_H,
        })
        .sum()
}

/// The reader menu's max-content width without its padding: per item the 10px padding,
/// icon, gap, label and whatever sits at the right.
fn reader_width(entries: &[Entry], size: f32, icon_size: f32, gap: f32, window: &Window) -> f32 {
    entries
        .iter()
        .filter_map(|e| match e {
            Entry::Item(item) => {
                let icon = if item.icon.is_some() { icon_size + gap } else { 0. };
                let label = text_width(window, &item.label, size, ".SystemUIFont", FontWeight::NORMAL, false);
                let label = match &item.hint {
                    Some(Hint::Below(below)) => label.max(text_width(window, below, 10.5, ".SystemUIFont", FontWeight::NORMAL, false)).min(208.),
                    _ => label,
                };
                let right = match &item.hint {
                    Some(Hint::Key(k)) => gap + text_width(window, k, 11., MONO, FontWeight::NORMAL, false),
                    Some(Hint::Check) => gap + 14.,
                    _ if item.submenu.is_some() => gap + 14.,
                    _ => 0.,
                };
                Some(20. + icon + label + right)
            }
            _ => None,
        })
        .fold(0., f32::max)
}

fn text_width(window: &Window, text: &str, size: f32, family: &'static str, weight: FontWeight, tabular: bool) -> f32 {
    let mut font = gpui::font(family);
    font.weight = weight;
    if tabular {
        font.features = tabular_nums();
    }
    let run = TextRun { letter_spacing: Default::default(), len: text.len(), font, color: gpui::black(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(SharedString::from(text.to_string()), px(size), &[run], None).width)
}

/// The width a menu's widest entry asks for (its max-content width), measured with the same
/// fonts the panel draws with: icon and gap, label, hint and the 10px item padding, plus the
/// panel's border and padding.
fn measured_width(entries: &[Entry], window: &Window) -> f32 {
    let sans = ".SystemUIFont";
    entries
        .iter()
        .filter_map(|e| match e {
            Entry::Item(item) => {
                let icon = if item.icon.is_some() { 14. + 8. } else { 0. };
                let label = text_width(window, &item.label, 12.5, sans, FontWeight::NORMAL, false);
                let chevron = if item.submenu.is_some() { 12. } else { 0. };
                let hint = match &item.hint {
                    Some(Hint::Detail(d)) => 12. + text_width(window, d, 11., sans, FontWeight::NORMAL, true),
                    Some(Hint::Key(k)) => text_width(window, k, 10.5, MONO, FontWeight::NORMAL, false) + if chevron > 0. { 4. + chevron } else { 0. },
                    Some(Hint::Check) => 14.,
                    None | Some(Hint::Below(_)) => chevron,
                };
                // A detail follows the label after the row's 8px gap.
                let gap = if matches!(item.hint, Some(Hint::Detail(_))) { 8. } else { 0. };
                Some(icon + label + gap + hint + 20.)
            }
            Entry::Label(text) => Some(text_width(window, text, 11., sans, FontWeight::MEDIUM, false) + 20.),
            Entry::Separator => None,
        })
        .fold(0., f32::max)
        + CHROME
}

fn snooze_height(entries: &[Entry]) -> f32 {
    SNOOZE_CHROME
        + entries
            .iter()
            .map(|e| match e {
                Entry::Label(_) => SNOOZE_LABEL_H,
                Entry::Item(Item { hint: None, .. }) => SNOOZE_CUSTOM_H,
                Entry::Item(_) => ITEM_H,
                Entry::Separator => SEPARATOR_H,
            })
            .sum::<f32>()
}

/// The snooze popover's max-content width: per choice the 10px padding, icon, label, time
/// (after `pl-3`) and number key (`ml-1 w-4`) with the row's 8px gaps between them.
fn snooze_width(entries: &[Entry], window: &Window) -> f32 {
    let sans = ".SystemUIFont";
    entries
        .iter()
        .map(|e| match e {
            Entry::Label(text) => 20. + text_width(window, text, 11., sans, FontWeight::SEMIBOLD, false),
            Entry::Item(item) => {
                let label = text_width(window, &item.label, 12.5, sans, FontWeight::NORMAL, false);
                match &item.hint {
                    Some(Hint::Detail(d)) => {
                        20. + 14. + 8. + label + 8. + 12. + text_width(window, d, 11., sans, FontWeight::NORMAL, true) + 8. + 4. + 16.
                    }
                    _ => 20. + 14. + 8. + label,
                }
            }
            Entry::Separator => 0.,
        })
        .fold(0., f32::max)
        + SNOOZE_CHROME
}

#[allow(dead_code)]
fn origin_below(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

/// `rememberSnoozeChoice`: the snooze time entry `ix` picks, if it is one. The L popover's
/// entries follow its heading; the row menu's 稍后提醒 submenu (`parent`, MessageList.tsx)
/// remembers too, its five times in `snooze_choices` order before 自定义提醒时间.
fn snooze_choice_of(
    entries: &[Entry],
    style: MenuStyle,
    snooze_ids: &[crate::snooze::SnoozeId],
    parent: Option<usize>,
    ix: usize,
    in_sub: bool,
) -> Option<crate::snooze::SnoozeId> {
    if in_sub {
        let parent = parent.and_then(|p| entries.get(p));
        let snooze_sub = matches!(parent, Some(Entry::Item(Item { action: MenuAction::Pending("snooze"), .. })));
        snooze_sub.then(|| crate::snooze::SnoozeId::ALL.get(ix).copied()).flatten()
    } else {
        (style == MenuStyle::Snooze).then(|| ix.checked_sub(1).and_then(|i| snooze_ids.get(i).copied())).flatten()
    }
}

#[cfg(test)]
mod snooze_memory_tests {
    use super::*;
    use crate::snooze::SnoozeId;

    #[test]
    fn the_row_menus_snooze_submenu_remembers_its_choice_too() {
        let tint = gpui::rgb(0);
        let ids = vec!["t1".to_string()];
        let mut sub: Vec<Entry> = SnoozeId::ALL
            .iter()
            .map(|id| Entry::item("clock", tint, id.as_str().into(), None, MenuAction::Thread(ids.clone(), crate::model::ThreadAction::Snooze(0))))
            .collect();
        sub.push(Entry::item("clock", tint, "custom".into(), None, MenuAction::CustomSnooze(ids.clone())));
        let snooze = Entry::Item(Item {
            icon: None,
            label: "稍后提醒".into(),
            hint: None,
            danger: false,
            action: MenuAction::Pending("snooze"),
            submenu: Some(sub.clone()),
        });
        let other = Entry::Item(Item { icon: None, label: "分类".into(), hint: None, danger: false, action: MenuAction::Pending("triage"), submenu: Some(sub) });
        let entries = vec![Entry::item("archive", tint, "归档".into(), None, MenuAction::Thread(ids.clone(), crate::model::ThreadAction::Archive)), snooze, other];
        let pick = |parent, ix| snooze_choice_of(&entries, MenuStyle::Standard, &[], Some(parent), ix, true);
        assert_eq!(pick(1, 0), Some(SnoozeId::Hour));
        assert_eq!(pick(1, 3), Some(SnoozeId::Weekend));
        assert_eq!(pick(1, 4), Some(SnoozeId::Monday));
        // 自定义提醒时间, and another submenu's entries, are no snooze choice.
        assert_eq!(pick(1, 5), None);
        assert_eq!(pick(2, 1), None);
        // The row menu's own entries aren't either.
        assert_eq!(snooze_choice_of(&entries, MenuStyle::Standard, &[], None, 1, false), None);
        // The L popover: its heading, then the choices it was opened with.
        let popover = [SnoozeId::Evening, SnoozeId::Morning];
        assert_eq!(snooze_choice_of(&entries, MenuStyle::Snooze, &popover, None, 2, false), Some(SnoozeId::Morning));
        assert_eq!(snooze_choice_of(&entries, MenuStyle::Snooze, &popover, None, 0, false), None);
    }
}

/// `top` composited over an opaque `bottom`.
fn over(top: gpui::Rgba, bottom: gpui::Rgba) -> gpui::Rgba {
    let mix = |a: f32, b: f32| a * top.a + b * (1. - top.a);
    gpui::Rgba { r: mix(top.r, bottom.r), g: mix(top.g, bottom.g), b: mix(top.b, bottom.b), a: 1. }
}
