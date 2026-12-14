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
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{actions, div, prelude::*, px, size, App, Context, Div, KeyBinding, Modifiers, MouseButton, Rgba, Stateful, Transformation, Window};

use super::selection::{avatar_click, row_click, tab_target, RowClick, RowFocus, Selection};
use super::{Row, WaftApp};
use crate::model::Thread;
use crate::motion::{reduced_motion, Spring, Transition, Tween, EASE_APPLE, EASE_TAILWIND, SPRING_TACTILE, TRANSITION_FAST};
use crate::theme::{avatar_tone, shadows, Shadow, Theme};
use crate::widgets::icon;

actions!(
    multiselect,
    [ClearSelection, SelectAllRows, ExtendSelectionDown, ExtendSelectionUp, ToggleChecked, FocusNextRow, FocusPreviousRow, OpenFocusedRow]
);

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
        KeyBinding::new("enter", OpenFocusedRow, Some(list)),
        KeyBinding::new("space", OpenFocusedRow, Some(list)),
    ]);
}

/// `transition-colors duration-120` (Tailwind's default curve).
const TINT: Tween = Tween { duration: Duration::from_millis(120), ease: EASE_TAILWIND };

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
    morphs: RefCell<HashMap<String, Morph>>,
    tints: RefCell<HashMap<String, Transition>>,
    /// The bar above the list (app/batch_bar.rs).
    pub bar: super::batch_bar::BarState,
}

impl MultiState {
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

    /// Something of the selection still moving at `now` (for frames).
    pub fn moving(&self, now: Instant) -> bool {
        let reduce = reduced_motion();
        self.morphs.borrow().values().any(|m| face(*m, now, reduce).is_some())
            || self.tints.borrow().values().any(|t| !t.sample(now).1)
            || self.bar.moving(now)
    }

    /// Everything at rest where it is going (screenshots).
    pub fn settle_motion(&mut self) {
        self.morphs.borrow_mut().clear();
        self.tints.borrow_mut().clear();
        self.bar.settle(self.selection.len());
    }

    /// After the selection changed from `before`: the avatars and tints of the rows ticked
    /// or unticked set off, and the bar comes or goes.
    fn changed(&mut self, before: &[String], now: Instant) {
        let was: HashSet<&str> = before.iter().map(String::as_str).collect();
        let is: HashSet<&str> = self.selection.ids().iter().map(String::as_str).collect();
        let mut morphs = self.morphs.borrow_mut();
        let mut tints = self.tints.borrow_mut();
        for (id, checked) in was.symmetric_difference(&is).map(|id| (*id, is.contains(id))) {
            morphs.insert(id.to_owned(), Morph { checked, at: now });
            let tint = tints.entry(id.to_owned()).or_insert_with(|| Transition::at_rest(TINT, if checked { 0. } else { 1. }));
            tint.retarget(if checked { 1. } else { 0. }, now);
        }
        drop((morphs, tints));
        self.bar.follow(self.selection.len(), now);
    }
}

impl WaftApp {
    /// Changes the selection with `change`, and sets off what follows from it.
    pub(super) fn change_selection(&mut self, change: impl FnOnce(&mut Selection, &[String], Option<&str>)) {
        let before = self.multi.selection.ids().to_vec();
        let list = self.visible_ids();
        let open = self.selected.clone();
        change(&mut self.multi.selection, &list, open.as_deref());
        if self.multi.selection.ids() != before.as_slice() {
            self.multi.changed(&before, Instant::now());
        }
    }

    /// `clearSelection`, and `mutateThreads` as it applies an action.
    pub(super) fn clear_selection(&mut self) {
        if !self.multi.selection.is_empty() {
            self.change_selection(|s, _, _| s.clear());
        } else {
            self.multi.selection.clear();
        }
    }

    /// `selectedIds: [], selectionCursor: null` (another folder or mailbox, a search hit).
    pub(super) fn drop_selection(&mut self) {
        self.change_selection(|s, _, _| s.drop_ids());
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
            RowClick::Toggle => self.change_selection(|s, _, _| s.toggle(id)),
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
            _ => self.change_selection(|s, _, _| s.toggle(id)),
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
            app.change_selection(|s, _, _| s.toggle(&id));
            cx.notify();
        }))
        .on_action(cx.listener(|app, _: &FocusNextRow, window, cx| app.tab_rows(true, window, cx)))
        .on_action(cx.listener(|app, _: &FocusPreviousRow, window, cx| app.tab_rows(false, window, cx)))
        .on_action(cx.listener(|app, _: &OpenFocusedRow, window, cx| {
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

    /// Tab / Shift+Tab: the focus to the next or previous row, with its ring.
    fn tab_rows(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.list_shown() || !self.focus.is_focused(window) {
            return cx.propagate();
        }
        let list = self.visible_ids();
        let current = self.multi.focus.as_ref().map(|f| f.id.clone());
        self.multi.focus = tab_target(&list, current.as_deref(), forward).map(|id| RowFocus { id, visible: true });
        if let Some(id) = self.multi.focus.as_ref().map(|f| f.id.clone()) {
            self.reveal_row(&id);
        }
        cx.notify();
    }

    /// Where the window drew last: whether a focused row may show its ring now.
    pub(super) fn note_row_focus(&mut self, window: &Window) {
        // A row that left the list (archived, another folder) takes its focus with it.
        if let Some(focus) = &self.multi.focus {
            if !self.mailbox.threads.iter().any(|t| t.id == focus.id) {
                self.multi.focus = None;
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
        let seed = if th.sender_email.is_empty() { th.sender_name.as_str() } else { th.sender_email.as_str() };
        let (tone_bg, tone_fg) = avatar_tone(seed, t.dark);
        let letter: String = th.sender_name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
        let id = th.id.clone();
        let content = if face.check {
            icon("check-w2_5", 14., gpui::rgb(0xffffff))
                .with_transformation(Transformation::scale(size(face.scale, face.scale)))
                .opacity(face.opacity)
                .into_any_element()
        } else {
            div()
                .text_size(px(11.5 * face.scale))
                .line_height(px(17.25))
                .opacity(face.opacity)
                .child(letter)
                .into_any_element()
        };
        div()
            .id(gpui::SharedString::from(format!("avatar-{}", th.id)))
            .mt(px(2.))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(9999.))
            .bg(if checked { t.accent } else { tone_bg })
            .text_color(if checked { gpui::rgb(0xffffff) } else { tone_fg })
            .text_size(px(11.5))
            .line_height(px(17.25))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .shadow(shadows(&[Shadow(0., 0., 0., 0.5, Rgba { r: 0., g: 0., b: 0., a: 0.06 }, true)]))
            .child(content)
            // A button: the row's press doesn't start a drag from it (`closest("button")`).
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |app, e: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                app.press_row(&id, window, cx);
                app.click_avatar(&id, e.modifiers().shift, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
