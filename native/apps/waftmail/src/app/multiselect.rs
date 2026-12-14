//! Ticking conversations in the list (MessageList.tsx `ThreadRow`, useHotkeys.ts): ⌘-click
//! (Ctrl-click on Windows and Linux) ticks one, Shift-click picks a range, the avatar ticks
//! (or with Shift ranges) and turns into a check mark; ⌘A, Shift+↑/↓, X and Escape from the
//! keyboard. What the keyboard, the toolbar, the menus and drags act on is then the
//! selection (`targetIds`). The logic is app/selection.rs; the bar above the list is
//! app/batch_bar.rs.
//!
//! Rows also take keyboard focus as WebKit gives it to their `tabIndex={0}`: a press focuses
//! the row without a ring, Tab / Shift+Tab move between rows with it, any other key shows it
//! (`:focus-visible`), Enter and Space open the row. The ring is `ring-2` in the accent at
//! 45%, clipped at the sides by the row's `overflow-hidden` wrapper.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{actions, div, prelude::*, px, size, App, Context, Div, KeyBinding, Modifiers, MouseButton, Rgba, Stateful, Transformation, Window};

use super::selection::{avatar_click, drawn_rows, next_stop, row_click, RowClick, RowFocus, Selection};
use super::{Row, WaftApp};
use crate::model::Thread;
use crate::motion::{reduced_motion, Spring, Transition, Tween, EASE_APPLE, EASE_TAILWIND, SPRING_TACTILE, TRANSITION_FAST};
use crate::theme::{avatar_tone, shadows, Shadow, Theme};
use crate::widgets::icon;

actions!(
    multiselect,
    [ClearSelection, SelectAllRows, ExtendSelectionDown, ExtendSelectionUp, ToggleChecked, FocusNextRow, FocusPreviousRow, OpenFocusedRow]
);

/// Where Tab and Shift+Tab go on from a mail body that has the focus: a `MailBody` inside the
/// main window. (`MailWindow && MailBody` would ask for one context with both, which the window's
/// and the body's separate contexts never are; `>` looks down from the window to the body.)
const BODY_TAB: &str = "MailWindow > MailBody && !Menu";

/// A stop of Tab in the main window. In the React DOM's order, WebKit stops (with the Mac's
/// default keyboard settings, full keyboard access off) on elements with a `tabIndex` of 0 or
/// more, on `<summary>`, on text fields and on frames, not on buttons or links. Measured in
/// WKWebView (webkit-interact, Tab and Shift+Tab from nothing, a row and the reader): the
/// sidebar's 文件夹 / 标签 `<summary>` (and each mailbox's while it's open); then the rows the
/// virtualizer has drawn (`tabIndex={0}`); then each message body in the reader (its iframe,
/// whose frame WebKit focuses); past either end out of the page, and the next Tab starts over.
/// The link buttons over a frame (`tabIndex={0}` on each link's first box) follow it there,
/// in the links' document order (app/link_focus.rs).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TabStop {
    /// A `<summary>` in the sidebar (app/sidebar.rs `label_summaries`): "" for 文件夹 / 标签,
    /// else a mailbox's account id. They come before the rows.
    Summary(String),
    Row(String),
    /// The card at this index of the open conversation.
    Body(usize),
    /// Link `.1` of that card's body (app/link_focus.rs).
    Link(usize, usize),
}

/// WebKit's own focus ring on a `<summary>` (index.css styles none: `outline: auto`), as
/// macOS draws it: 3px of the keyboard focus colour around the box, following its corners.
pub(crate) fn summary_ring() -> Vec<gpui::BoxShadow> {
    shadows(&[Shadow(0., 0., 0., 3., Rgba { r: 0., g: 103. / 255., b: 244. / 255., a: 0.5 }, false)])
}

/// The selection keys, in the list's key context (main.rs `LIST`).
pub fn bind_keys(cx: &mut App, list: &str) {
    cx.bind_keys([
        KeyBinding::new("escape", ClearSelection, Some(list)),
        // `(e.metaKey || e.ctrlKey) && key === "a"`, on every system.
        KeyBinding::new("cmd-a", SelectAllRows, Some(list)),
        KeyBinding::new("ctrl-a", SelectAllRows, Some(list)),
        KeyBinding::new("shift-down", ExtendSelectionDown, Some(list)),
        KeyBinding::new("shift-up", ExtendSelectionUp, Some(list)),
        KeyBinding::new("x", ToggleChecked, Some(list)),
        KeyBinding::new("tab", FocusNextRow, Some(list)),
        KeyBinding::new("shift-tab", FocusPreviousRow, Some(list)),
        // From a mail body (the reader's iframe in the app) on to the next stop or back.
        KeyBinding::new("tab", FocusNextRow, Some(BODY_TAB)),
        KeyBinding::new("shift-tab", FocusPreviousRow, Some(BODY_TAB)),
        // The link Tab is on in a body is pressed (app/link_focus.rs).
        KeyBinding::new("enter", super::link_focus::OpenFocusedLink, Some(BODY_TAB)),
        KeyBinding::new("space", super::link_focus::OpenFocusedLink, Some(BODY_TAB)),
        KeyBinding::new("enter", OpenFocusedRow, Some(list)),
        KeyBinding::new("space", OpenFocusedRow, Some(list)),
    ]);
}

/// `transition-colors duration-120` (Tailwind's default curve).
const TINT: Tween = Tween { duration: Duration::from_millis(120), ease: EASE_TAILWIND };
/// The avatar's `transition-transform duration-150` (Tailwind's default ease) towards and
/// away from its `active:scale-95`.
const AVATAR_PRESS: Tween = Tween { duration: Duration::from_millis(150), ease: EASE_TAILWIND };
const AVATAR_PRESSED_SCALE: f32 = 0.95;

/// An avatar held down (`:active`, from the press until the button comes up wherever it is),
/// or shrunk and still easing back. Like a CSS transition it sets off at the frame after the
/// change ([`MultiState::avatar_scale`]).
#[derive(Clone, Copy, Debug)]
struct AvatarPress {
    held: bool,
    press: Transition,
}

/// An avatar turning into the check mark or back (`AnimatePresence mode="wait"`).
#[derive(Clone, Copy, Debug)]
struct Morph {
    checked: bool,
    at: Instant,
}

/// What the avatar draws: the check mark or the letter, its scale and opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AvatarFace {
    pub check: bool,
    pub scale: f32,
    pub opacity: f32,
}

impl AvatarFace {
    fn still(check: bool) -> Self {
        AvatarFace { check, scale: 1., opacity: 1. }
    }
}

/// How long the check mark takes to leave (scale 1 → 0.5, opacity 1 → 0, `SPRING_TACTILE`):
/// motion mounts the letter once both animations have finished, and it times a spring
/// animation by `calcGeneratorDuration`, the first 50 ms step at which the spring is at rest.
/// The opacity runs in WAAPI, for which motion traces the spring on a 0..100 scale
/// (`createGeneratorEasing`), so it rests by the coarse thresholds (0.5, 2/s); the scale
/// runs in JS on its own values, by the fine ones (0.005, 0.01/s). Both give 500 ms (the
/// exact rests are 451 and 459 ms; resting the opacity by the fine thresholds in 50 ms steps
/// would give 600). Reduce Motion leaves only the opacity, also 500 ms.
/// WebKit (ui-reference "motion-list", untick): the check mark until the frame at 515 ms,
/// the letter first drawn at 531 ms at opacity 0.40, so its fade began about 517 ms, a frame
/// after the exit ended, when React had mounted it.
fn check_exit(reduce: bool) -> Duration {
    static TIMES: OnceLock<[Duration; 2]> = OnceLock::new();
    let times = TIMES.get_or_init(|| {
        let start = Instant::now();
        // `fading`, so the durations don't depend on this Mac's Reduce Motion.
        let steps = |from: f32, to: f32| {
            let mut spring = Spring::at_rest(SPRING_TACTILE, from).fading();
            spring.retarget(to, start);
            (0..=400u64)
                .map(|n| Duration::from_millis(50 * n))
                .find(|d| spring.sample(start + *d).2)
                .unwrap_or(Duration::from_secs(20))
        };
        let opacity = steps(0., 100.);
        let scale = steps(1., 0.5);
        [opacity.max(scale), opacity]
    });
    times[reduce as usize]
}

/// `WAFT_MOTION_TRACE` (app/mail/controls.rs): a frame of the list's motion, printed as
/// `[motion] <what> <ms> <values>` with ms on `motion_clock`, for timing it against
/// ui-reference's "motion-list" demo (the `--demo motion-list` run, app/multiselect_e2e.rs).
pub(super) fn trace_frame(what: &str, values: std::fmt::Arguments) {
    if super::mail::controls::motion_trace() {
        println!("[motion] {what} {:.1} {values}", super::mail::controls::motion_clock());
    }
}

/// The avatar `since` after it was ticked (`checked`) or unticked. None once it has settled.
fn face(m: Morph, now: Instant, reduce: bool) -> Option<AvatarFace> {
    let t = now.saturating_duration_since(m.at);
    if m.checked {
        // The letter leaves (scale → 0.8, fading, TRANSITION_FAST), then the check mark comes
        // (scale 0.5 → 1 and opacity 0 → 1 on SPRING_TACTILE).
        if t < TRANSITION_FAST.duration {
            let p = EASE_APPLE.at(t.as_secs_f32() / TRANSITION_FAST.duration.as_secs_f32());
            let scale = if reduce { 0.8 } else { 1. - 0.2 * p };
            return Some(AvatarFace { check: false, scale, opacity: 1. - p });
        }
        let start = m.at + TRANSITION_FAST.duration;
        let mut scale = Spring::at_rest(SPRING_TACTILE, 0.5);
        let mut opacity = Spring::at_rest(SPRING_TACTILE, 0.).fading();
        scale.retarget(1., start);
        opacity.retarget(1., start);
        let (s, _, s_done) = if reduce { (1., 0., true) } else { scale.sample(now) };
        let (o, _, o_done) = opacity.sample(now);
        if s_done && o_done {
            return None;
        }
        Some(AvatarFace { check: true, scale: s, opacity: o.clamp(0., 1.) })
    } else {
        // The check mark leaves on its springs, then the letter comes (scale 0.8 → 1,
        // fading in, TRANSITION_FAST).
        let exit = check_exit(reduce);
        if t < exit {
            let mut scale = Spring::at_rest(SPRING_TACTILE, 1.);
            let mut opacity = Spring::at_rest(SPRING_TACTILE, 1.).fading();
            scale.retarget(0.5, m.at);
            opacity.retarget(0., m.at);
            let s = if reduce { 0.5 } else { scale.sample(now).0 };
            return Some(AvatarFace { check: true, scale: s, opacity: opacity.sample(now).0.clamp(0., 1.) });
        }
        let t = t - exit;
        if t >= TRANSITION_FAST.duration {
            return None;
        }
        let p = EASE_APPLE.at(t.as_secs_f32() / TRANSITION_FAST.duration.as_secs_f32());
        let scale = if reduce { 1. } else { 0.8 + 0.2 * p };
        Some(AvatarFace { check: false, scale, opacity: p })
    }
}

/// The list's selection, row focus and their motion.
#[derive(Default)]
pub(crate) struct MultiState {
    pub selection: Selection,
    /// The row with keyboard focus (`document.activeElement`), and whether it shows the ring.
    pub focus: Option<RowFocus>,
    /// Whether a focused row may draw its ring now: the window is active and its keys go to
    /// the window itself (set as each frame is drawn).
    pub ring_allowed: Cell<bool>,
    /// The sidebar `<summary>` with keyboard focus (always after Tab, so with its ring).
    pub summary: Option<String>,
    morphs: RefCell<HashMap<String, Morph>>,
    tints: RefCell<HashMap<String, Transition>>,
    presses: RefCell<HashMap<String, AvatarPress>>,
    /// The bar above the list (app/batch_bar.rs).
    pub bar: super::batch_bar::BarState,
}

impl MultiState {
    /// Whether the sidebar summary `key` draws its focus ring.
    pub fn summary_ring(&self, key: &str) -> bool {
        self.ring_allowed.get() && self.summary.as_deref() == Some(key)
    }

    /// The avatar of `id`, ticked or not, at `now`.
    pub fn face(&self, id: &str, checked: bool, now: Instant) -> AvatarFace {
        let mut morphs = self.morphs.borrow_mut();
        let Some(m) = morphs.get(id).copied() else { return AvatarFace::still(checked) };
        match face(m, now, reduced_motion()) {
            Some(f) => {
                trace_frame("face", format_args!("{} {:.3} {:.3}", if f.check { "check" } else { "letter" }, f.scale, f.opacity));
                f
            }
            None => {
                morphs.remove(id);
                AvatarFace::still(checked)
            }
        }
    }

    /// The accent tint of a ticked row (0 to 1), fading in and out over 120 ms.
    pub fn tint(&self, id: &str, checked: bool, now: Instant) -> f32 {
        let mut tints = self.tints.borrow_mut();
        let Some(tint) = tints.get(id).copied() else { return checked as u8 as f32 };
        let (value, done) = tint.sample(now);
        if done {
            tints.remove(id);
        }
        value
    }

    /// The avatar of `id` held down (`down`) or let go.
    pub fn press_avatar(&self, id: &str, down: bool) -> bool {
        let mut presses = self.presses.borrow_mut();
        match presses.get_mut(id) {
            Some(p) if p.held != down => p.held = down,
            None if down => {
                presses.insert(id.to_owned(), AvatarPress { held: true, press: Transition::at_rest(AVATAR_PRESS, 0.) });
            }
            _ => return false,
        }
        true
    }

    /// The scale of `id`'s avatar at `now` (`active:scale-95`), its transition set off at
    /// this frame when it was pressed or let go since the last.
    pub fn avatar_scale(&self, id: &str, now: Instant) -> f32 {
        let mut presses = self.presses.borrow_mut();
        let Some(p) = presses.get_mut(id) else { return 1. };
        p.press.retarget(if p.held { 1. } else { 0. }, now);
        let (press, done) = p.press.sample(now);
        if done && !p.held {
            presses.remove(id);
        }
        1. - (1. - AVATAR_PRESSED_SCALE) * press
    }

    /// Something of the selection still moving at `now` (for frames).
    pub fn moving(&self, now: Instant) -> bool {
        let reduce = reduced_motion();
        // A virtualized row may never be drawn again after this tick. Finish its
        // transitions here as well, so changing folders can't leave old avatars resident.
        let mut morphs = self.morphs.borrow_mut();
        let mut tints = self.tints.borrow_mut();
        morphs.retain(|_, m| face(*m, now, reduce).is_some());
        tints.retain(|_, t| !t.sample(now).1);
        let mut animating_press = false;
        self.presses.borrow_mut().retain(|_, p| {
            p.press.retarget(if p.held { 1. } else { 0. }, now);
            let done = p.press.sample(now).1;
            animating_press |= !done;
            !done || p.held
        });
        !morphs.is_empty() || !tints.is_empty() || animating_press || self.bar.moving(now)
    }

    /// Everything at rest where it is going (screenshots).
    pub fn settle_motion(&mut self) {
        self.morphs.borrow_mut().clear();
        self.tints.borrow_mut().clear();
        self.presses.borrow_mut().clear();
        self.bar.settle(self.selection.len());
    }

    /// The list only mounts rows in or near the viewport. Keep selection semantics
    /// for the entire mailbox but animate only those mounted rows.
    fn change<'a>(&mut self, rows: impl Iterator<Item = &'a str>, change: impl FnOnce(&mut Selection), now: Instant) {
        let before: Vec<_> = rows.map(|id| (id, self.selection.contains(id))).collect();
        change(&mut self.selection);
        let mut morphs = self.morphs.borrow_mut();
        let mut tints = self.tints.borrow_mut();
        for (id, was) in before {
            let checked = self.selection.contains(id);
            if checked == was {
                continue;
            }
            morphs.insert(id.to_owned(), Morph { checked, at: now });
            let tint = tints.entry(id.to_owned()).or_insert_with(|| Transition::at_rest(TINT, if checked { 0. } else { 1. }));
            tint.retarget(if checked { 1. } else { 0. }, now);
        }
        self.bar.follow(self.selection.len(), now);
    }
}

impl WaftApp {
    /// Range selection needs every listed id. A single click or Escape does not.
    pub(super) fn change_selection(&mut self, change: impl FnOnce(&mut Selection, &[String], Option<&str>)) {
        let list = self.visible_ids();
        let open = self.selected.clone();
        self.change_ticks(|s| change(s, &list, open.as_deref()));
    }

    fn change_ticks(&mut self, change: impl FnOnce(&mut Selection)) {
        let threads = &self.mailbox.threads;
        let rows = self.rows[self.drawn_row_range()].iter().filter_map(|row| match row {
            Row::Thread(ix) => threads.get(*ix).map(|t| t.id.as_str()),
            _ => None,
        });
        self.multi.change(rows, change, Instant::now());
    }

    /// `clearSelection`, and `mutateThreads` as it applies an action.
    pub(super) fn clear_selection(&mut self) {
        if !self.multi.selection.is_empty() {
            self.change_ticks(Selection::clear);
        } else {
            self.multi.selection.clear();
        }
    }

    /// `selectedIds: [], selectionCursor: null` (another folder or mailbox, a search hit).
    pub(super) fn drop_selection(&mut self) {
        self.change_ticks(Selection::drop_ids);
    }

    /// The selection, when there is one; else the open conversation (`targetIds`).
    pub(super) fn selection_or_open(&self) -> Vec<String> {
        if self.multi.selection.is_empty() {
            self.selected.iter().cloned().collect()
        } else {
            self.multi.selection.ids().to_vec()
        }
    }

    /// The ids a row's menu or drag act on: the selection when the row is part of it.
    pub(super) fn row_targets(&self, id: &str) -> Vec<String> {
        if self.multi.selection.contains(id) { self.multi.selection.ids().to_vec() } else { vec![id.to_owned()] }
    }

    /// The list is on screen: not behind the narrow reader, not in 逐封处理.
    pub(super) fn list_shown(&self) -> bool {
        !self.flow.active && !(self.narrow() && self.selected.is_some())
    }

    /// `inList`: the selection keys work (`viewMode === "inbox"`, the list on screen).
    fn in_list(&self) -> bool {
        self.list_shown() && self.folder != "todos"
    }

    /// A click on a row (`ThreadRow`'s `onClick`).
    pub(super) fn click_row(&mut self, id: &str, m: Modifiers, cx: &mut Context<Self>) {
        match row_click(m.shift, m.platform, m.control, cfg!(target_os = "macos")) {
            RowClick::Range => self.change_selection(|s, list, open| s.select_range(id, list, open)),
            RowClick::Toggle => self.change_ticks(|s| s.toggle(id)),
            RowClick::Open => {
                self.clear_selection();
                self.select_thread(id);
            }
        }
        cx.notify();
    }

    /// A click on a row's avatar.
    fn click_avatar(&mut self, id: &str, shift: bool, cx: &mut Context<Self>) {
        match avatar_click(shift) {
            RowClick::Range => self.change_selection(|s, list, open| s.select_range(id, list, open)),
            _ => self.change_ticks(|s| s.toggle(id)),
        }
        cx.notify();
    }

    /// A press in a row: it takes the keyboard focus, without the ring.
    pub(super) fn press_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.multi.focus = Some(RowFocus { id: id.to_owned(), visible: false });
        if !self.focus.is_focused(window) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The row of `id` scrolled into view, as `scrollToIndex(idx, { align: "auto" })`.
    fn reveal_row(&self, id: &str) {
        let row = self.rows.iter().position(|r| matches!(r, Row::Thread(i) if self.mailbox.threads.get(*i).is_some_and(|t| t.id == id)));
        if let Some(row) = row {
            self.list_state.scroll_to_reveal_item(row);
        }
    }

    /// The root's handlers for the selection keys and row focus.
    pub(super) fn with_multiselect_actions(d: Div, cx: &mut Context<Self>) -> Div {
        d.on_action(cx.listener(|app, _: &ClearSelection, _, cx| {
            if app.multi.selection.is_empty() {
                return cx.propagate();
            }
            app.clear_selection();
            cx.notify();
        }))
        .on_action(cx.listener(|app, _: &SelectAllRows, _, cx| {
            if !app.in_list() || app.mailbox.threads.is_empty() {
                return cx.propagate();
            }
            app.change_selection(|s, list, _| s.select_all(list));
            cx.notify();
        }))
        .on_action(cx.listener(|app, _: &ExtendSelectionDown, _, cx| app.extend_selection(1, cx)))
        .on_action(cx.listener(|app, _: &ExtendSelectionUp, _, cx| app.extend_selection(-1, cx)))
        .on_action(cx.listener(|app, _: &ToggleChecked, _, cx| {
            let Some(id) = app.selected.clone().filter(|_| app.in_list()) else { return cx.propagate() };
            app.change_ticks(|s| s.toggle(&id));
            cx.notify();
        }))
        .on_action(cx.listener(|app, _: &FocusNextRow, window, cx| app.tab_rows(true, window, cx)))
        .on_action(cx.listener(|app, _: &FocusPreviousRow, window, cx| app.tab_rows(false, window, cx)))
        .on_action(cx.listener(|app, _: &OpenFocusedRow, window, cx| {
            // Enter or Space on a sidebar `<summary>` opens or closes its `<details>`.
            if let Some(key) = app.multi.summary.clone().filter(|_| app.focus.is_focused(window)) {
                app.toggle_summary(&key);
                return cx.notify();
            }
            let focused = app.multi.focus.as_ref().map(|f| f.id.clone());
            match focused.filter(|_| app.list_shown() && app.focus.is_focused(window)) {
                // `selectThread(t.id)`, the selection kept.
                Some(id) => {
                    app.select_thread(&id);
                    cx.notify();
                }
                None => cx.propagate(),
            }
        }))
        // A key pressed while a row has focus shows its ring (`:focus-visible`), unless with
        // ⌘, Ctrl or Option.
        .capture_key_down(cx.listener(|app, e: &gpui::KeyDownEvent, window, cx| {
            let m = e.keystroke.modifiers;
            if m.platform || m.control || m.alt || !app.focus.is_focused(window) {
                return;
            }
            if let Some(focus) = app.multi.focus.as_mut().filter(|f| !f.visible) {
                focus.visible = true;
                cx.notify();
            }
        }))
        // A press anywhere takes the focus from the row (the row pressed takes it back).
        .capture_any_mouse_down(cx.listener(|app, _: &gpui::MouseDownEvent, _, cx| {
            if app.multi.focus.take().is_some_and(|f| f.visible) {
                cx.notify();
            }
        }))
    }

    /// Shift+↑ / ↓: the range grows from the keyboard while the list shows; otherwise it is
    /// ↑ / ↓ (the next or previous conversation), as the app's key handler falls through.
    fn extend_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.in_list() {
            self.change_selection(|s, list, open| s.extend(step, list, open));
            if let Some(cursor) = self.multi.selection.cursor().map(str::to_owned) {
                self.reveal_row(&cursor);
            }
            cx.notify();
        } else if !self.flow.active && self.folder != "todos" {
            self.step(step, cx);
        } else {
            cx.propagate();
        }
    }

    /// The stop with the keyboard focus: a mail body, or a row while the window's own focus
    /// is there; None when neither (nothing focused, as after Tab past the last stop).
    pub(super) fn tab_stop(&self, window: &Window) -> Option<TabStop> {
        let cards = self.reader.thread.as_ref().map_or(&[][..], |v| v.cards.as_slice());
        if let Some(ix) = cards.iter().position(|c| c.body.is_some() && c.focus.as_ref().is_some_and(|f| f.is_focused(window))) {
            let link = self.reader.link_focus.as_ref().filter(|l| l.message_id == cards[ix].msg.id);
            return Some(link.map_or(TabStop::Body(ix), |l| TabStop::Link(ix, l.index)));
        }
        if !self.focus.is_focused(window) {
            return None;
        }
        if let Some(key) = &self.multi.summary {
            return Some(TabStop::Summary(key.clone()));
        }
        let row = self.multi.focus.as_ref().filter(|_| self.list_shown());
        row.map(|f| TabStop::Row(f.id.clone()))
    }

    /// The stops in document order (see [`TabStop`]). Every focused row is scrolled into
    /// view, so its neighbours are already mounted (8 extra rows either side). Walking the
    /// list with Tab should not copy thousands of off-screen conversation ids at every step.
    pub(super) fn tab_stops(&self) -> Vec<TabStop> {
        let mut stops: Vec<TabStop> = self.label_summaries().into_iter().map(TabStop::Summary).collect();
        if self.list_shown() {
            let range = self.drawn_row_range();
            stops.extend(self.rows[range].iter().filter_map(|r| match r {
                Row::Thread(i) => self.mailbox.threads.get(*i).map(|t| TabStop::Row(t.id.clone())),
                _ => None,
            }));
        }
        // The reader with a conversation open: beside the list, or in its place in one column.
        if self.selected.is_some() {
            if let Some(view) = self.reader.thread.as_ref() {
                for (ix, _) in view.cards.iter().enumerate().filter(|(_, c)| c.body.is_some() && c.focus.is_some()) {
                    stops.push(TabStop::Body(ix));
                    stops.extend((0..self.body_links(ix).len()).map(|k| TabStop::Link(ix, k)));
                }
            }
        }
        stops
    }

    /// The rows (indices of `self.rows`) the virtualizer would have drawn: from the first in
    /// view to the last whose top is above the list's bottom, and 8 either side.
    pub(super) fn drawn_row_range(&self) -> std::ops::Range<usize> {
        let count = self.rows.len();
        let first = self.list_state.logical_scroll_top().item_ix.min(count.saturating_sub(1));
        let bottom = self.list_state.viewport_bounds().bottom();
        let mut last = first;
        while last + 1 < count && self.list_state.bounds_for_item(last + 1).is_some_and(|b| b.top() < bottom) {
            last += 1;
        }
        drawn_rows(first, last, count)
    }

    /// Tab / Shift+Tab: the focus to the next or previous stop (a row, with its ring, or a
    /// mail body), or out of the window's content past either end.
    fn tab_rows(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.flow.active {
            return cx.propagate();
        }
        let current = self.tab_stop(window);
        // Focus on nothing (a body that went with its conversation), or on a card no longer
        // showing its body, is as none: WebKit's focus went with the element.
        let cards = self.reader.thread.as_ref().map_or(&[][..], |v| v.cards.as_slice());
        let lost = window.focused(cx).map_or(true, |f| cards.iter().any(|c| c.focus.as_ref() == Some(&f)));
        if current.is_none() && !self.focus.is_focused(window) && !lost {
            return cx.propagate();
        }
        let stops = self.tab_stops();
        let next = next_stop(&stops, current.as_ref(), forward);
        self.clear_link_focus();
        if let Some(TabStop::Link(ix, k)) = next {
            self.multi.focus = None;
            self.multi.summary = None;
            return self.focus_link(ix, k, window, cx);
        }
        let cards = self.reader.thread.as_ref().map_or(&[][..], |v| v.cards.as_slice());
        self.multi.summary = None;
        if let Some(TabStop::Summary(key)) = &next {
            if !self.focus.is_focused(window) {
                window.focus(&self.focus, cx);
            }
            self.multi.focus = None;
            self.multi.summary = Some(key.clone());
            return cx.notify();
        }
        match next.and_then(|n| match n {
            TabStop::Body(ix) => cards.get(ix).and_then(|c| c.focus.clone()).map(Err),
            TabStop::Row(id) => Some(Ok(id)),
            TabStop::Summary(_) | TabStop::Link(..) => None,
        }) {
            Some(Ok(id)) => {
                if !self.focus.is_focused(window) {
                    window.focus(&self.focus, cx);
                }
                self.reveal_row(&id);
                self.multi.focus = Some(RowFocus { id, visible: true });
            }
            Some(Err(body)) => {
                self.multi.focus = None;
                window.focus(&body, cx);
            }
            None => {
                self.multi.focus = None;
                if !self.focus.is_focused(window) {
                    window.focus(&self.focus, cx);
                }
            }
        }
        cx.notify();
    }

    /// Where the window drew last: whether a focused row may show its ring now.
    pub(super) fn note_row_focus(&mut self, window: &Window) {
        // A row that left the list (archived, another folder) takes its focus with it, as do
        // the rows when the list leaves the window (the narrow reader or the flow in its place:
        // React unmounts MessageList and the focus goes with it).
        if let Some(focus) = &self.multi.focus {
            if !self.list_shown() || !self.mailbox.threads.iter().any(|t| t.id == focus.id) {
                self.multi.focus = None;
            }
        }
        // A summary that left the sidebar (its mailbox closed, the sidebar folded), or focus
        // that went elsewhere (a click, a body), takes the summary's focus with it.
        if let Some(key) = &self.multi.summary {
            if self.multi.focus.is_some() || !self.focus.is_focused(window) || !self.label_summaries().contains(key) {
                self.multi.summary = None;
            }
        }
        self.multi.ring_allowed.set(window.is_window_active() && self.focus.is_focused(window));
    }

    /// The card's background and shadows: open (`row-active`), ticked (the accent tint), or
    /// the hover wash; and the focus ring.
    pub(super) fn row_surface(&self, card: Stateful<Div>, th: &Thread, selected: bool, now: Instant) -> Stateful<Div> {
        let t = self.theme();
        let checked = self.multi.selection.contains(&th.id);
        let tint = self.multi.tint(&th.id, checked, now);
        let ring = self.multi.ring_allowed.get() && self.multi.focus.as_ref().is_some_and(|f| f.visible && f.id == th.id);
        let mut layers: Vec<Shadow> = if selected { t.row_active_shadow.to_vec() } else { Vec::new() };
        if ring {
            // `focus-visible:ring-2 ring-[var(--waftmail-accent)]/45`, over the row's shadow.
            layers.push(Shadow(0., 0., 0., 2., Theme::alpha(t.accent, 0.45), false));
        }
        // The hover wash eases in and out with the pointer (`transition-colors duration-120`,
        // app/list/row_hover.rs).
        let hover = self.row_hover(&th.id, now).wash;
        let wash = Rgba { a: t.wash.a * hover, ..t.wash };
        let card = if selected {
            card.bg(t.row_active_bg)
        } else if checked || tint > 0. {
            let soft = t.accent_soft;
            card.bg(Rgba { a: soft.a * tint, ..soft }).when(!checked && hover > 0., |d| d.bg(wash))
        } else {
            card.bg(wash)
        };
        if layers.is_empty() { card } else { card.shadow(shadows(&layers)) }
    }

    /// The row's avatar, a button that ticks it (`title="多选"`): the monogram, or the
    /// accent circle with a white check mark while ticked.
    pub(super) fn row_avatar(&self, th: &Thread, now: Instant, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme();
        let checked = self.multi.selection.contains(&th.id);
        let face = self.multi.face(&th.id, checked, now);
        // `active:scale-95`: GPUI can't scale a div, so the circle and what is in it are drawn
        // at the scale about the centre of the button's unchanged 28px box.
        let press = self.multi.avatar_scale(&th.id, now);
        let seed = if th.sender_email.is_empty() { th.sender_name.as_str() } else { th.sender_email.as_str() };
        let (tone_bg, tone_fg) = avatar_tone(seed, t.dark);
        let letter: String = th.sender_name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
        let id = th.id.clone();
        let content = if face.check {
            icon("check-w2_5", 14. * press, gpui::rgb(0xffffff))
                .with_transformation(Transformation::scale(size(face.scale, face.scale)))
                .opacity(face.opacity)
                .into_any_element()
        } else {
            div()
                .text_size(px(11.5 * face.scale * press))
                .line_height(px(17.25 * press))
                .opacity(face.opacity)
                .child(letter)
                .into_any_element()
        };
        let circle = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28. * press))
            .rounded(px(9999.))
            .bg(if checked { t.accent } else { tone_bg })
            .text_color(if checked { gpui::rgb(0xffffff) } else { tone_fg })
            .text_size(px(11.5 * press))
            .line_height(px(17.25 * press))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .shadow(shadows(&[Shadow(0., 0., 0., 0.5 * press, Rgba { r: 0., g: 0., b: 0., a: 0.06 }, true)]))
            .child(content);
        let held = |down: bool| {
            let id = th.id.clone();
            move |app: &mut WaftApp, _: &gpui::MouseUpEvent, _: &mut Window, cx: &mut Context<WaftApp>| {
                if app.multi.press_avatar(&id, down) {
                    cx.notify();
                }
            }
        };
        let pressed = th.id.clone();
        // Where the button is drawn: WebKit hit-tests it as the circle `rounded-full` makes
        // it, so its corners are the row's (a press there opens or drags the row).
        let drawn: std::rc::Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>> = Default::default();
        let (down_drawn, click_drawn) = (drawn.clone(), drawn.clone());
        div()
            .id(gpui::SharedString::from(format!("avatar-{}", th.id)))
            .mt(px(2.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .child(circle)
            .child(gpui::canvas(move |b, _, _| drawn.set(Some(b)), |_, _, _, _| {}).absolute().size_full())
            // A button: the row's press doesn't start a drag from it (`closest("button")`).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &gpui::MouseDownEvent, _, cx| {
                    if !on_circle(down_drawn.get(), e.position) {
                        return;
                    }
                    cx.stop_propagation();
                    if app.multi.press_avatar(&pressed, true) {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(held(false)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(held(false)))
            .on_click(cx.listener(move |app, e: &gpui::ClickEvent, window, cx| {
                if !on_circle(click_drawn.get(), e.position()) {
                    return;
                }
                cx.stop_propagation();
                // Let go here too: the bubble phase runs this before the `on_mouse_up` above
                // (GPUI walks the listeners backwards), and stopping it hides the release.
                app.multi.press_avatar(&id, false);
                app.press_row(&id, window, cx);
                app.click_avatar(&id, e.modifiers().shift, cx);
            }))
            // `title="多选"`: the system's tool tip (app/title_tip.rs).
            .map(|d| super::title_tip::title(d, self.lang.t("多选").into(), t))
    }
}

/// Whether `at` is on the avatar's 28px circle drawn in `drawn` (anywhere before it is drawn).
fn on_circle(drawn: Option<gpui::Bounds<gpui::Pixels>>, at: gpui::Point<gpui::Pixels>) -> bool {
    drawn.is_none_or(|b| {
        let (c, r) = (b.center(), f32::from(b.size.width.min(b.size.height)) / 2.);
        let (dx, dy) = (f32::from(at.x - c.x), f32::from(at.y - c.y));
        dx * dx + dy * dy <= r * r
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_a_large_mailbox_only_animates_mounted_rows_and_releases_them_offscreen() {
        let mut state = MultiState::default();
        let ids: Vec<_> = (0..10_000).map(|n| format!("mail-{n}")).collect();
        let now = Instant::now();
        let mounted = || ids[5_000..5_024].iter().map(String::as_str);
        state.change(mounted(), |s| s.select_all(&ids), now);
        assert_eq!(state.selection.len(), 10_000);
        assert_eq!(state.morphs.borrow().len(), 24);
        assert_eq!(state.tints.borrow().len(), 24);
        assert_eq!(state.face(&ids[0], true, now), AvatarFace::still(true));
        assert!(state.moving(now));
        assert!(!state.moving(now + Duration::from_secs(5)));
        assert!(state.morphs.borrow().is_empty());
        assert!(state.tints.borrow().is_empty());
    }

    #[test]
    fn the_avatars_corners_are_the_rows() {
        let b = gpui::Bounds::new(gpui::point(px(100.), px(50.)), size(px(28.), px(28.)));
        // The centre, and the edge midpoints, are the avatar's.
        assert!(on_circle(Some(b), gpui::point(px(114.), px(64.))));
        assert!(on_circle(Some(b), gpui::point(px(100.5), px(64.))));
        assert!(on_circle(Some(b), gpui::point(px(114.), px(77.5))));
        // The square's corners (14√2 ≈ 19.8px out) are not, nor 1px inside them.
        assert!(!on_circle(Some(b), gpui::point(px(100.), px(50.))));
        assert!(!on_circle(Some(b), gpui::point(px(127.), px(77.))));
        assert!(!on_circle(Some(b), gpui::point(px(102.), px(52.))));
        // 14px along the diagonal is just on it.
        assert!(on_circle(Some(b), gpui::point(px(114. + 9.8), px(64. + 9.8))));
        assert!(on_circle(None, gpui::point(px(0.), px(0.))));
    }

    fn at(m: Morph, ms: u64) -> Option<AvatarFace> {
        face(m, m.at + Duration::from_millis(ms), false)
    }

    #[test]
    fn ticking_the_letter_leaves_then_the_check_mark_springs_in() {
        let m = Morph { checked: true, at: Instant::now() };
        let f = at(m, 70).unwrap();
        assert!(!f.check && (f.opacity - (1. - EASE_APPLE.at(0.5))).abs() < 1e-4);
        assert!((f.scale - (1. - 0.2 * EASE_APPLE.at(0.5))).abs() < 1e-4);
        // At 140 ms the check mark starts from scale 0.5, transparent.
        let f = at(m, 140).unwrap();
        assert!(f.check && f.opacity == 0. && (f.scale - 0.5).abs() < 1e-4);
        // SPRING_TACTILE overshoots: the scale goes past 1, the opacity stops at 1.
        let f = at(m, 140 + 150).unwrap();
        assert!(f.scale > 1. && f.opacity == 1., "{f:?}");
        assert_eq!(at(m, 140 + 3000), None);
    }

    #[test]
    fn unticking_waits_for_the_check_marks_springs_before_the_letter() {
        let m = Morph { checked: false, at: Instant::now() };
        let exit = check_exit(false);
        // Motion's springs from 1 to 0.5 and 1 to 0 rest after about 0.45 s; motion times
        // them in 50 ms steps, so 0.5 s (the_letter_returns_when_motions_exit_of_the_check_mark_ends).
        assert!(exit > Duration::from_millis(400) && exit < Duration::from_millis(520), "{exit:?}");
        let f = at(m, 50).unwrap();
        assert!(f.check && f.opacity < 1. && f.scale < 1.);
        let f = face(m, m.at + exit - Duration::from_millis(1), false).unwrap();
        assert!(f.check);
        let f = face(m, m.at + exit, false).unwrap();
        assert_eq!(f, AvatarFace { check: false, scale: 0.8, opacity: 0. });
        assert_eq!(face(m, m.at + exit + TRANSITION_FAST.duration, false), None);
    }

    #[test]
    fn a_held_avatar_eases_to_95_percent_and_back_over_150ms() {
        let m = MultiState::default();
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let pressed = |v: f32| (v - 0.95).abs() < 1e-6;
        assert_eq!(m.avatar_scale("a", t0), 1.);
        assert!(m.press_avatar("a", true) && !m.press_avatar("a", true));
        // It sets off at the next frame drawn, as WebKit starts a transition at the next style
        // update.
        assert_eq!(m.avatar_scale("a", t0), 1.);
        assert!(m.moving(ms(1)));
        let half = 1. - 0.05 * EASE_TAILWIND.at(0.5);
        assert!((m.avatar_scale("a", ms(75)) - half).abs() < 1e-5);
        assert!(pressed(m.avatar_scale("a", ms(150))));
        // Held, it stays; nothing else moves.
        assert!(pressed(m.avatar_scale("a", ms(400))));
        assert!(!m.moving(ms(400)));
        assert_eq!(m.avatar_scale("b", ms(400)), 1.);
        // Let go (wherever the pointer is): back over the same 150 ms, then forgotten.
        assert!(m.press_avatar("a", false));
        assert!(m.moving(ms(400)));
        assert!(pressed(m.avatar_scale("a", ms(400))));
        assert!((m.avatar_scale("a", ms(475)) - (0.95 + 0.05 * EASE_TAILWIND.at(0.5))).abs() < 1e-5);
        assert_eq!(m.avatar_scale("a", ms(550)), 1.);
        assert!(m.presses.borrow().is_empty() && !m.moving(ms(551)));
        // Let go halfway in, it returns in the share of the time it had covered (a CSS
        // transition turned back).
        m.press_avatar("a", true);
        m.avatar_scale("a", ms(600));
        m.press_avatar("a", false);
        let back = m.avatar_scale("a", ms(675));
        assert!((back - half).abs() < 1e-5, "{back}");
        let covered = EASE_TAILWIND.at(0.5);
        let rest = AVATAR_PRESS.duration.mul_f32(covered);
        assert!(m.avatar_scale("a", ms(675) + rest - Duration::from_millis(1)) < 1.);
        assert_eq!(m.avatar_scale("a", ms(675) + rest), 1.);
        // Under Reduce Motion (index.css's 0.01 ms transitions) it jumps.
        crate::motion::with_reduced_motion(true, || {
            let m = MultiState::default();
            m.press_avatar("a", true);
            assert!(pressed(m.avatar_scale("a", t0)));
            m.press_avatar("a", false);
            assert_eq!(m.avatar_scale("a", t0), 1.);
        });
    }

    #[test]
    fn the_letter_returns_when_motions_exit_of_the_check_mark_ends() {
        // motion's 50 ms steps: the opacity on WAAPI's 0..100 scale, the scale on its own.
        assert_eq!(check_exit(false), Duration::from_millis(500));
        assert_eq!(check_exit(true), Duration::from_millis(500));
        // WebKit drew the check mark until 515 ms and the letter first at 531 ms, at opacity
        // 0.40. At 60 Hz the native letter first shows in the frame at 516.7 ms, within the
        // frame before WebKit's, at about that opacity.
        let m = Morph { checked: false, at: Instant::now() };
        let frames = (1..60u64).map(|n| Duration::from_micros(16_667 * n));
        let (first, f) = frames
            .map(|d| (d, face(m, m.at + d, false).unwrap()))
            .find(|(_, f)| !f.check && f.opacity >= 0.05)
            .unwrap();
        assert!(first > Duration::from_millis(500) && first <= Duration::from_millis(531), "{first:?}");
        assert!(f.opacity > 0.3 && f.opacity < 0.6, "{f:?}");
        let f = face(m, m.at + Duration::from_millis(499), false).unwrap();
        assert!(f.check, "{f:?}");
    }

    #[test]
    fn reduce_motion_keeps_the_scale_and_still_fades() {
        let m = Morph { checked: true, at: Instant::now() };
        let f = face(m, m.at + Duration::from_millis(70), true).unwrap();
        assert!(!f.check && f.scale == 0.8 && f.opacity > 0. && f.opacity < 1.);
        let f = face(m, m.at + Duration::from_millis(200), true).unwrap();
        assert!(f.check && f.scale == 1. && f.opacity > 0.);
        // The exit only waits for the opacity.
        assert!(check_exit(true) <= check_exit(false));
    }
}
