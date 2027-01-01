//! The order of the mailboxes: a row dragged in the account popover or in Settings › 账号, or moved
//! by one with 上移 and 下移 from its right-click menu. The rows it passes make room for it, and
//! every list of mailboxes has the new order at once. The database keeps it (`account_order.rs`),
//! where the phones read it too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    canvas, deferred, div, point, prelude::*, px, AnyElement, Context, CursorStyle, DispatchPhase, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba, ScrollHandle, Window,
};
use waftmail_core::DataChange;

use super::mail::probe::probe;
use super::mail::AccountDetails;
use super::menu::Entry;
use super::settings::values::Page;
use super::sidebar::{mailbox_groups, shadow_md, DRAG_THRESHOLD};
use super::toast::ToastKind;
use super::{MenuAction, WaftApp};
use crate::model::Account;
use crate::motion::{Spring, Transition, Tween, EASE_TAILWIND, SPRING_SNAPPY};
use crate::theme::{shadows, Shadow};

/// How a dragged row's shadow comes and goes.
const LIFT: Tween = Tween { duration: Duration::from_millis(150), ease: EASE_TAILWIND };
/// A row held this close to the end of what shows of its list scrolls it, faster the closer it is.
const EDGE: f32 = 36.;
const EDGE_SPEED: f32 = 640.;

/// The lists whose rows move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum OrderList {
    /// The account popover, where a mailbox moves within its group.
    Popover,
    /// Settings › 账号, one list of them all.
    Settings,
}

impl OrderList {
    /// Of the layer the list is drawn in, so that a dragged row is over the other rows.
    fn priority(self) -> usize {
        match self {
            OrderList::Popover => 3,
            OrderList::Settings => 2,
        }
    }
}

type RowKey = (OrderList, String);

/// Where a row belongs: its top in the list's content, and its height.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    top: f32,
    height: f32,
}

impl Slot {
    fn middle(self) -> f32 {
        self.top + self.height / 2.
    }

    fn bottom(self) -> f32 {
        self.top + self.height
    }
}

/// A row under a press: dragged once the pointer has moved far enough.
struct RowDrag {
    list: OrderList,
    id: String,
    from: Point<Pixels>,
    at: Point<Pixels>,
    /// How far below the row's top it is held.
    grab: f32,
    active: bool,
}

/// A row on its way to another place.
struct Move {
    /// The mailboxes it moves among, as they stand, and where they belong.
    ids: Vec<String>,
    slots: Vec<Slot>,
    from: usize,
    to: usize,
    /// How far from its own slot it is now.
    offset: f32,
}

/// The orders being written: one at a time, and only the newest.
#[derive(Default)]
struct Writes {
    newest: AtomicU64,
    writing: Mutex<()>,
}

#[derive(Default)]
pub(crate) struct MailboxOrder {
    drag: Option<RowDrag>,
    /// How far from its slot the dragged row is.
    offset: f32,
    /// Every row's slot as last laid out.
    slots: Rc<RefCell<HashMap<RowKey, Slot>>>,
    /// How far from its slot each other row is, making room or coming to rest.
    shifts: HashMap<RowKey, Spring>,
    /// The row drawn over the others, and how much of its shadow shows.
    lifted: Option<(RowKey, Transition)>,
    /// When the list last scrolled under a row held at its edge.
    scrolled: Option<Instant>,
    /// The order being kept. What is read meanwhile may still be in the old one.
    keeping: Option<Vec<String>>,
    writes: Arc<Writes>,
}

/// Where the row at `from` lands when let go `offset` from its slot: behind every row it covers
/// more than half of.
fn landing(slots: &[Slot], from: usize, offset: f32) -> usize {
    let row = slots[from];
    if offset > 0. {
        from + slots[from + 1..].iter().take_while(|next| row.bottom() + offset > next.middle()).count()
    } else {
        from - slots[..from].iter().rev().take_while(|next| row.top + offset < next.middle()).count()
    }
}

/// How far the row at `ix` goes to make room for one that moves from `from` to `to`.
fn room(slots: &[Slot], from: usize, to: usize, ix: usize) -> f32 {
    let gap = if let [first, second, ..] = slots { second.top - first.bottom() } else { 0. };
    let step = slots[from].height + gap;
    if from < ix && ix <= to {
        -step
    } else if to <= ix && ix < from {
        step
    } else {
        0.
    }
}

/// How far the moved row itself goes.
fn travel(slots: &[Slot], from: usize, to: usize) -> f32 {
    if to > from {
        slots[to].bottom() - slots[from].bottom()
    } else {
        slots[to].top - slots[from].top
    }
}

/// How fast a list scrolls (in pixels a second, down above 0) with the pointer at `at`, when it
/// shows from `top` to `bottom`.
fn edge_speed(at: f32, top: f32, bottom: f32) -> f32 {
    let over = |by: f32| (by / EDGE).clamp(0., 1.) * EDGE_SPEED;
    over(at - (bottom - EDGE)) - over(top + EDGE - at)
}

/// `all`, with those in `part` in its order, in the places they had among them: the others stay.
fn with_part(all: &[String], part: &[String]) -> Vec<String> {
    let mut next = part.iter().filter(|id| all.contains(id));
    all.iter().map(|id| if part.contains(id) { next.next().unwrap_or(id) } else { id }.clone()).collect()
}

/// `items` in the order of `ids`, those it doesn't name behind the others.
fn in_order<T>(mut items: Vec<T>, ids: &[String], id: impl Fn(&T) -> &str) -> Vec<T> {
    items.sort_by_key(|item| ids.iter().position(|next| next == id(item)).unwrap_or(usize::MAX));
    items
}

impl MailboxOrder {
    fn slot(&self, list: OrderList, id: &str) -> Option<Slot> {
        self.slots.borrow().get(&(list, id.to_owned())).copied()
    }

    /// Notes where a row belongs as it is laid out, whatever the list has scrolled.
    fn note_slot(&self, list: OrderList, id: &str, scroll: ScrollHandle) -> impl IntoElement {
        let (slots, key) = (self.slots.clone(), (list, id.to_owned()));
        canvas(
            move |bounds, _, _| {
                let slot = Slot { top: f32::from(bounds.top() - scroll.offset().y), height: f32::from(bounds.size.height) };
                slots.borrow_mut().insert(key, slot);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn dragging(&self) -> Option<&RowDrag> {
        self.drag.as_ref().filter(|drag| drag.active)
    }

    /// How far from its slot a row is drawn.
    pub(super) fn shift(&self, list: OrderList, id: &str) -> f32 {
        if self.dragging().is_some_and(|drag| drag.list == list && drag.id == id) {
            return self.offset;
        }
        self.shifts.get(&(list, id.to_owned())).map_or(0., |spring| spring.sample(Instant::now()).0)
    }

    /// For the row drawn over the others, how much of its shadow shows.
    pub(super) fn lift(&self, list: OrderList, id: &str) -> Option<f32> {
        let ((of, row), lift) = self.lifted.as_ref()?;
        (*of == list && row == id).then(|| lift.sample(Instant::now()).0)
    }

    fn spring(&mut self, list: OrderList, id: &str) -> &mut Spring {
        self.shifts.entry((list, id.to_owned())).or_insert_with(|| Spring::at_rest(SPRING_SNAPPY, 0.))
    }

    /// The rows are laid out as `moved` leaves them from the next frame on: each sets off from
    /// where it is now to its new slot.
    fn settle(&mut self, list: OrderList, moved: &Move, now: Instant) {
        let Move { ids, slots, from, to, offset } = moved;
        for (ix, id) in ids.iter().enumerate() {
            let spring = self.spring(list, id);
            if ix == *from {
                *spring = Spring::at_rest(SPRING_SNAPPY, offset - travel(slots, *from, *to));
            } else {
                spring.rebase(-room(slots, *from, *to, ix));
            }
            spring.retarget(0., now);
        }
        if let Some((_, lift)) = &mut self.lifted {
            lift.retarget(0., now);
        }
    }

    /// Lets go of the rows that are at rest. True while one still moves.
    fn moving(&mut self, now: Instant) -> bool {
        self.shifts.retain(|_, spring| spring.target() != 0. || !spring.sample(now).2);
        let moving = self.shifts.values().any(|spring| !spring.sample(now).2);
        let lifting = self.lifted.as_ref().is_some_and(|(_, lift)| !lift.sample(now).1);
        if !moving && !lifting && self.dragging().is_none() {
            self.lifted = None;
        }
        moving || lifting
    }

    fn let_go(&mut self) {
        self.drag = None;
        self.shifts.clear();
        self.lifted = None;
    }

    /// The mailboxes as read, in the order being kept if the database doesn't have it yet.
    pub(super) fn as_kept(&self, accounts: Vec<Account>) -> Vec<Account> {
        match &self.keeping {
            Some(ids) => in_order(accounts, ids, |account| &account.id),
            None => accounts,
        }
    }
}

impl WaftApp {
    /// The mailboxes `id` moves among in `list`, as they stand.
    fn order_among(&self, list: OrderList, id: &str) -> Vec<String> {
        match list {
            OrderList::Settings => self.mail.details.iter().map(|account| account.id.clone()).collect(),
            OrderList::Popover => mailbox_groups(&self.mailbox.accounts)
                .into_iter()
                .find(|(_, members)| members.iter().any(|account| account.id == id))
                .map(|(_, members)| members.into_iter().map(|account| account.id.clone()).collect())
                .unwrap_or_default(),
        }
    }

    fn order_scroll(&self, list: OrderList) -> &ScrollHandle {
        match list {
            OrderList::Popover => &self.sidebar.menu_scroll,
            OrderList::Settings => &self.settings.scroll,
        }
    }

    fn order_shown(&self, list: OrderList) -> bool {
        match list {
            OrderList::Popover => self.sidebar.account_menu_open(),
            OrderList::Settings => self.settings.open && self.settings.page == Page::Accounts,
        }
    }

    /// The rows `id` moves among, before it moves. None for one that isn't there or wasn't drawn.
    fn order_move(&self, list: OrderList, id: &str) -> Option<Move> {
        let ids = self.order_among(list, id);
        let from = ids.iter().position(|other| other == id)?;
        let slots = ids.iter().map(|id| self.order.slot(list, id)).collect::<Option<Vec<_>>>()?;
        Some(Move { ids, slots, from, to: from, offset: 0. })
    }

    /// The dragged row where the pointer has it: within its list, and within what shows of it.
    fn order_drag(&self) -> Option<Move> {
        let drag = self.order.dragging()?;
        let mut moved = self.order_move(drag.list, &drag.id)?;
        let (slots, row) = (&moved.slots, moved.slots[moved.from]);
        let scroll = self.order_scroll(drag.list);
        let (view, scrolled) = (scroll.bounds(), f32::from(scroll.offset().y));
        let lowest = slots[slots.len() - 1].bottom().min(f32::from(view.bottom()) - scrolled) - row.height;
        let highest = slots[0].top.max(f32::from(view.top()) - scrolled).min(lowest);
        let top = (f32::from(drag.at.y) - drag.grab - scrolled).clamp(highest, lowest);
        moved.offset = top - row.top;
        moved.to = landing(slots, moved.from, moved.offset);
        Some(moved)
    }

    /// A press on a mailbox's row, which may become a drag.
    pub(super) fn press_mailbox(&mut self, list: OrderList, id: &str, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let m = event.modifiers;
        if m.shift || m.platform || m.control || m.alt || self.order_among(list, id).len() < 2 {
            return;
        }
        let Some(slot) = self.order.slot(list, id) else { return };
        let top = slot.top + f32::from(self.order_scroll(list).offset().y) + self.order.shift(list, id);
        let grab = f32::from(event.position.y) - top;
        self.order.drag = Some(RowDrag { list, id: id.to_owned(), from: event.position, at: event.position, grab, active: false });
        cx.notify();
    }

    fn mailbox_drag_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.order.drag.as_mut() else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            // The button came up where the window didn't see it.
            if !self.cancel_mailbox_drag(cx) {
                self.order.drag = None;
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
            let key = (drag.list, drag.id.clone());
            self.order.shifts.remove(&key);
            let mut lift = Transition::at_rest(LIFT, 0.);
            lift.retarget(1., Instant::now());
            self.order.lifted = Some((key, lift));
        }
        cx.notify();
    }

    fn mailbox_drag_released(&mut self, cx: &mut Context<Self>) {
        let moved = self.order_drag();
        self.end_mailbox_drag(moved, cx);
    }

    /// Escape during a drag: the row goes back to where it was.
    pub(super) fn cancel_mailbox_drag(&mut self, cx: &mut Context<Self>) -> bool {
        if self.order.dragging().is_none() {
            return false;
        }
        let moved = self.order_drag().map(|moved| Move { to: moved.from, ..moved });
        self.end_mailbox_drag(moved, cx);
        true
    }

    fn end_mailbox_drag(&mut self, moved: Option<Move>, cx: &mut Context<Self>) {
        let Some(drag) = self.order.drag.take() else { return };
        cx.notify();
        if !drag.active {
            return;
        }
        self.note_drag_ended();
        match moved {
            Some(moved) => self.put_mailbox(drag.list, moved, cx),
            None => self.order.let_go(),
        }
    }

    /// 上移 and 下移: a mailbox changes places with the one above or below it.
    pub(super) fn step_mailbox(&mut self, list: OrderList, id: &str, down: bool, cx: &mut Context<Self>) {
        let ids = self.order_among(list, id);
        let Some(from) = ids.iter().position(|other| other == id) else { return };
        let to = if down { from + 1 } else { from.wrapping_sub(1) };
        if to >= ids.len() {
            return;
        }
        match self.order_move(list, id) {
            Some(moved) => {
                self.order.lifted = Some(((list, id.to_owned()), Transition::at_rest(LIFT, 0.)));
                self.put_mailbox(list, Move { to, ..moved }, cx);
            }
            None => {
                let mut ids = ids;
                ids.swap(from, to);
                self.arrange_mailboxes(&ids, cx);
            }
        }
    }

    fn put_mailbox(&mut self, list: OrderList, moved: Move, cx: &mut Context<Self>) {
        self.order.settle(list, &moved, Instant::now());
        cx.notify();
        let Move { mut ids, from, to, .. } = moved;
        if from != to {
            let id = ids.remove(from);
            ids.insert(to, id);
            self.arrange_mailboxes(&ids, cx);
        }
    }

    /// Every list has the mailboxes in `part` in this order at once, and the database keeps it.
    /// When it can't, the lists go back to the order it has.
    fn arrange_mailboxes(&mut self, part: &[String], cx: &mut Context<Self>) {
        let now: Vec<String> = self.mailbox.accounts.iter().map(|account| account.id.clone()).collect();
        let ids = with_part(&now, part);
        if ids == now {
            return;
        }
        self.mailbox.accounts = in_order(std::mem::take(&mut self.mailbox.accounts), &ids, |account| &account.id);
        let details = std::mem::take(&mut self.mail.details);
        self.mail.details = self.in_mailbox_order(details);
        Self::forget_compose_accounts(cx);
        cx.notify();
        let Some(core) = self.mailbox.core.clone() else { return };
        self.order.keeping = Some(ids.clone());
        let writes = self.order.writes.clone();
        let number = writes.newest.fetch_add(1, Ordering::SeqCst) + 1;
        let write = super::saves::guarded(cx.background_spawn(async move {
            let _writing = writes.writing.lock().unwrap_or_else(|e| e.into_inner());
            if writes.newest.load(Ordering::SeqCst) != number {
                return Ok(());
            }
            core.reorder_accounts(&ids).map_err(|e| e.message().to_owned())
        }));
        cx.spawn(async move |this, cx| {
            let kept = write.await;
            let _ = this.update(cx, |app, cx| app.mailbox_order_kept(number, kept, cx));
        })
        .detach();
    }

    fn mailbox_order_kept(&mut self, number: u64, kept: Result<(), String>, cx: &mut Context<Self>) {
        if let Err(e) = kept {
            eprintln!("[waftmail-native] the order of the mailboxes was not kept: {e}");
            let text = self.lang.t("无法保存设置，请稍后重试");
            self.toast(ToastKind::Error, text, None, cx);
        }
        if self.order.writes.newest.load(Ordering::SeqCst) != number {
            return;
        }
        self.order.keeping = None;
        Self::forget_compose_accounts(cx);
        let Some(account) = self.mailbox.accounts.first() else { return };
        let change = DataChange { account_id: account.id.clone(), account_changed: true, folders_changed: false, thread_ids: Some(Vec::new()) };
        self.refresh_all(Some(&[change]), cx);
    }

    /// What the account page and the strip show of each mailbox, in the order of the window's lists.
    pub(super) fn in_mailbox_order(&self, details: Vec<AccountDetails>) -> Vec<AccountDetails> {
        let ids: Vec<String> = self.mailbox.accounts.iter().map(|account| account.id.clone()).collect();
        in_order(details, &ids, |account| &account.id)
    }

    /// A mailbox's right-click menu: 上移 and 下移, as far as it can go.
    pub(super) fn open_mailbox_menu(&mut self, list: OrderList, id: &str, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.order_among(list, id);
        let Some(ix) = ids.iter().position(|other| other == id) else { return };
        let (ink, lang) = (self.theme().ink_2, self.lang);
        let step = |down| MenuAction::MoveMailbox(list, id.to_owned(), down);
        let mut entries = Vec::new();
        if ix > 0 {
            entries.push(Entry::item("arrow-up", ink, lang.t("上移"), None, step(false)));
        }
        if ix + 1 < ids.len() {
            entries.push(Entry::item("arrow-down", ink, lang.t("下移"), None, step(true)));
        }
        if !entries.is_empty() {
            self.open_context_menu(at, entries, window, cx);
        }
    }

    /// Before each frame: a list scrolls while a row is held at its edge, and the rows the dragged
    /// one has passed set off to make room for it.
    pub(super) fn follow_mailbox_drag(&mut self, window: &mut Window) {
        let now = Instant::now();
        if let Some((list, at)) = self.order.dragging().map(|drag| (drag.list, drag.at)) {
            let scroll = self.order_scroll(list).clone();
            let (view, max, y) = (scroll.bounds(), f32::from(scroll.max_offset().y), f32::from(scroll.offset().y));
            let speed = edge_speed(f32::from(at.y), f32::from(view.top()), f32::from(view.bottom()));
            let to = if speed > 0. { -max } else { 0. };
            if speed != 0. && y != to {
                let since = now.saturating_duration_since(self.order.scrolled.unwrap_or(now)).min(Duration::from_millis(50));
                scroll.set_offset(point(scroll.offset().x, px((y - speed * since.as_secs_f32()).clamp(-max, 0.))));
                self.order.scrolled = Some(now);
                window.request_animation_frame();
            } else {
                self.order.scrolled = None;
            }
            match self.order_drag().filter(|_| self.order_shown(list)) {
                Some(moved) => {
                    self.order.offset = moved.offset;
                    for (ix, id) in moved.ids.iter().enumerate().filter(|(ix, _)| *ix != moved.from) {
                        self.order.spring(list, id).retarget(room(&moved.slots, moved.from, moved.to, ix), now);
                    }
                }
                None => self.order.let_go(),
            }
        }
        if self.order.moving(now) {
            window.request_animation_frame();
        }
    }

    /// While a press may become a drag: what follows the pointer anywhere in the window.
    pub(super) fn mailbox_drag_listeners(&self) -> Option<AnyElement> {
        let active = self.order.drag.as_ref()?.active;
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
                            let _ = moved.update(cx, |app, cx| app.mailbox_drag_moved(e, cx));
                        }
                    });
                    let released = me.clone();
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                            let _ = released.update(cx, |app, cx| app.mailbox_drag_released(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_0()
            .into_any_element(),
        )
    }

    pub(super) fn dragging_mailbox(&self) -> bool {
        self.order.dragging().is_some()
    }

    /// For the e2e: no order is being kept, and every row is in its slot.
    pub(super) fn mailboxes_at_rest(&self) -> bool {
        self.order.keeping.is_none() && self.order.drag.is_none() && self.order.shifts.is_empty()
    }

    /// A mailbox's row in its slot: beside it while it makes room for another, and over the others
    /// on `surface` while it is the one that moves.
    pub(super) fn movable_mailbox(&self, list: OrderList, id: &str, surface: Rgba, radius: f32, row: AnyElement) -> AnyElement {
        let moved = div().relative().top(px(self.order.shift(list, id))).children(probe(format!("mailbox-row-{id}")));
        let moved = match self.order.lift(list, id) {
            Some(lift) => {
                let shadow = shadow_md(self.theme()).map(|Shadow(x, y, blur, spread, color, inset)| {
                    Shadow(x, y, blur, spread, Rgba { a: color.a * lift, ..color }, inset)
                });
                let moved = moved.rounded(px(radius)).bg(surface).shadow(shadows(&shadow)).child(row);
                deferred(moved).with_priority(list.priority()).into_any_element()
            }
            None => moved.child(row).into_any_element(),
        };
        div().relative().child(self.order.note_slot(list, id, self.order_scroll(list).clone())).child(moved).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rows of these heights, a pixel apart, from 100 down.
    fn rows(heights: &[f32]) -> Vec<Slot> {
        let mut top = 100.;
        heights
            .iter()
            .map(|&height| {
                let slot = Slot { top, height };
                top += height + 1.;
                slot
            })
            .collect()
    }

    fn ids(names: &str) -> Vec<String> {
        names.chars().map(String::from).collect()
    }

    #[test]
    fn a_row_lands_behind_those_it_covers_more_than_half_of() {
        let slots = rows(&[40., 40., 40., 40.]);
        for (from, offset, to) in [(0, 0., 0), (0, 20., 0), (0, 22., 1), (0, 61., 1), (0, 63., 2), (0, 500., 3), (3, -20., 3), (3, -22., 2), (3, -500., 0), (1, -22., 0), (1, 22., 2)] {
            assert_eq!(landing(&slots, from, offset), to, "row {from} let go {offset} from its slot");
        }
        // One whose form is open passes a short row as soon as it covers half of that one.
        let slots = rows(&[300., 40., 40.]);
        assert_eq!(landing(&slots, 0, 20.), 0);
        assert_eq!(landing(&slots, 0, 22.), 1);
        assert_eq!(landing(&slots, 2, -22.), 1);
        assert_eq!(landing(&slots, 2, -100.), 1, "not yet half of the tall one");
        assert_eq!(landing(&slots, 2, -193.), 0);
    }

    /// The rows end where the list lays them out in the new order, so none of them jumps then.
    #[test]
    fn the_rows_make_just_the_room_the_new_order_needs() {
        for heights in [vec![40., 40., 40., 40.], vec![300., 40., 52., 40.]] {
            let slots = rows(&heights);
            for from in 0..slots.len() {
                for to in 0..slots.len() {
                    let mut order: Vec<usize> = (0..slots.len()).collect();
                    let row = order.remove(from);
                    order.insert(to, row);
                    let laid_out = rows(&order.iter().map(|&ix| heights[ix]).collect::<Vec<_>>());
                    for (at, &ix) in order.iter().enumerate() {
                        let moves = if ix == from { travel(&slots, from, to) } else { room(&slots, from, to, ix) };
                        assert_eq!(slots[ix].top + moves, laid_out[at].top, "row {ix} of {heights:?} when {from} goes to {to}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_group_changes_its_order_without_moving_the_others() {
        // b and d are a group of their own.
        assert_eq!(with_part(&ids("abcde"), &ids("db")), ids("adcbe"));
        assert_eq!(with_part(&ids("abcde"), &ids("eca")), ids("ebcda"));
        assert_eq!(with_part(&ids("abc"), &ids("cba")), ids("cba"));
        // One that was removed meanwhile takes no place.
        assert_eq!(with_part(&ids("abc"), &ids("cxb")), ids("acb"));
    }

    #[test]
    fn a_list_read_before_the_order_is_kept_shows_it_all_the_same() {
        let account = |id: String| Account {
            id,
            email: String::new(),
            display_name: String::new(),
            provider: "gmail".into(),
            color: String::new(),
            unread: 0,
            gmail_labels: true,
            alias: String::new(),
            auth_method: "oauth".into(),
            group: String::new(),
            needs_reauth: false,
            pop3: false,
        };
        let read = |order: &MailboxOrder, names: &str| -> String {
            order.as_kept(ids(names).into_iter().map(account).collect()).into_iter().map(|a| a.id).collect()
        };
        let mut order = MailboxOrder { keeping: Some(ids("cab")), ..MailboxOrder::default() };
        assert_eq!(read(&order, "abc"), "cab");
        assert_eq!(read(&order, "abxc"), "cabx", "one added meanwhile is the last");
        assert_eq!(read(&order, "ab"), "ab", "one removed meanwhile is gone");
        order.keeping = None;
        assert_eq!(read(&order, "bac"), "bac", "the database has it: another device's order counts");
    }

    #[test]
    fn a_list_scrolls_only_while_a_row_is_held_at_its_edge() {
        assert_eq!(edge_speed(300., 100., 500.), 0.);
        assert_eq!(edge_speed(137., 100., 500.), 0.);
        assert!(edge_speed(120., 100., 500.) < 0. && edge_speed(480., 100., 500.) > 0.);
        assert!(edge_speed(495., 100., 500.) > edge_speed(470., 100., 500.), "faster closer to the edge");
        assert_eq!(edge_speed(900., 100., 500.), EDGE_SPEED, "below the window");
        assert_eq!(edge_speed(-50., 100., 500.), -EDGE_SPEED, "above it");
    }

    /// From the frame it is let go in, every row is seen where it was and then goes to its slot.
    #[test]
    fn letting_go_moves_no_row_at_once() {
        let slots = rows(&[40., 40., 40.]);
        let start = Instant::now();
        let mut order = MailboxOrder::default();
        // The first row dragged over the second, which is on its way up.
        order.spring(OrderList::Popover, "b").retarget(room(&slots, 0, 1, 1), start);
        let now = start + Duration::from_millis(40);
        let seen = |order: &MailboxOrder, id: &str, now| order.shifts[&(OrderList::Popover, id.to_owned())].sample(now).0;
        let on_its_way = seen(&order, "b", now);
        assert!(on_its_way < -1. && on_its_way > -40., "{on_its_way}");
        order.settle(OrderList::Popover, &Move { ids: ids("abc"), slots, from: 0, to: 1, offset: 30. }, now);
        // Their slots are 41px further down and up from here on.
        assert!((seen(&order, "a", now) + 41. - 30.).abs() < 0.01);
        assert!((seen(&order, "b", now) - 41. - on_its_way).abs() < 0.01);
        assert_eq!(seen(&order, "c", now), 0.);
        assert!(order.moving(now));
        let later = now + Duration::from_secs(2);
        assert!(!order.moving(later) && order.shifts.is_empty(), "all at rest in their slots");
    }
}
