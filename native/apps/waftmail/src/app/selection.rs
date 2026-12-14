//! The list's multiple selection, as the React app keeps it: the store's `selectedIds`,
//! `selectionCursor` and its module-level `selectionAnchor` / `rangeBase`, changed by
//! `toggleSelection`, `selectRange`, `extendSelection`, `clearSelection` and
//! `selectAllVisible` (src/store/useWaftmailStore.ts); which click does what
//! (MessageList.tsx `ThreadRow`); the order menus and the palette take the selected rows in
//! (src/lib/threadSelection.ts); and where keyboard focus is among the rows.
//!
//! Nothing here draws: app/multiselect.rs and app/batch_bar.rs do.

use std::collections::HashSet;

/// `selectedIds` and what Shift ranges grow from.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Selection {
    /// `selectedIds`: picked by hand in the order they were picked, a range in list order.
    ids: Vec<String>,
    /// `selectionCursor`: the moving end of a Shift range (kept in view).
    cursor: Option<String>,
    /// `selectionAnchor`: where Shift ranges start (the last conversation picked by hand).
    anchor: Option<String>,
    /// `rangeBase`: what was selected before the current range, so a range can shrink again
    /// without dropping earlier picks.
    range_base: Vec<String>,
}

impl Selection {
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|x| x == id)
    }

    /// `toggleSelection`: ticked or unticked; it becomes the anchor of the next Shift range.
    pub fn toggle(&mut self, id: &str) {
        if self.contains(id) {
            self.ids.retain(|x| x != id);
        } else {
            self.ids.push(id.to_owned());
        }
        self.anchor = Some(id.to_owned());
        self.range_base = self.ids.clone();
        self.cursor = Some(id.to_owned());
    }

    /// `selectRange`: everything between the anchor and `id` (in `list`, the conversations
    /// listed) on top of what was selected before the range. Without a hand-picked start the
    /// range begins at the open conversation (`open`), else at `id`, and keeps whatever is
    /// selected.
    pub fn select_range(&mut self, id: &str, list: &[String], open: Option<&str>) {
        let Some(to) = list.iter().position(|x| x == id) else { return };
        let anchored = self.anchor.as_ref().is_some_and(|a| list.contains(a));
        if self.ids.is_empty() || !anchored {
            let start = open.filter(|o| list.iter().any(|x| x == o)).unwrap_or(id);
            self.anchor = Some(start.to_owned());
            self.range_base = self.ids.clone();
        }
        let anchor = self.anchor.as_deref().unwrap_or(id);
        let from = list.iter().position(|x| x == anchor).unwrap_or(to);
        let (lo, hi) = (from.min(to), from.max(to));
        let picked: HashSet<&str> =
            self.range_base.iter().map(String::as_str).chain(list[lo..=hi].iter().map(String::as_str)).collect();
        self.ids = list.iter().filter(|x| picked.contains(x.as_str())).cloned().collect();
        self.cursor = Some(id.to_owned());
    }

    /// `extendSelection` (Shift+↑ / ↓): the range's moving end one step on, from the cursor
    /// while something is selected, else from the open conversation, else the first one.
    pub fn extend(&mut self, step: isize, list: &[String], open: Option<&str>) {
        if list.is_empty() {
            return;
        }
        let valid = |id: Option<&str>| id.filter(|id| list.iter().any(|x| x == id)).map(str::to_owned);
        let cursor = match valid(self.cursor.as_deref()) {
            Some(c) if !self.ids.is_empty() => Some(c),
            _ => valid(open),
        };
        let Some(cursor) = cursor else {
            let first = list[0].clone();
            return self.select_range(&first, list, open);
        };
        let at = list.iter().position(|x| *x == cursor).unwrap_or(0) as isize;
        let next = (at + step).clamp(0, list.len() as isize - 1) as usize;
        let id = list[next].clone();
        self.select_range(&id, list, open);
    }

    /// `clearSelection`, and `mutateThreads` before it writes (`resetRange` with it).
    pub fn clear(&mut self) {
        *self = Selection::default();
    }

    /// What `selectFolder`, `selectAccount`, `setTriageFilter`, a search hit and switching to
    /// or from 待办事项 set: `selectedIds: [], selectionCursor: null`. The anchor stays, as
    /// the store's module variables do; with nothing selected the next range starts afresh.
    pub fn drop_ids(&mut self) {
        self.ids.clear();
        self.cursor = None;
    }

    /// `selectAllVisible` (⌘A): every conversation listed.
    pub fn select_all(&mut self, list: &[String]) {
        self.ids = list.to_vec();
        self.range_base = self.ids.clone();
    }

    /// `forgetAccounts`: what is still listed, in its order.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.ids.retain(|id| keep(id));
    }
}

/// What a click on a row does, by the keys held (`ThreadRow`'s `onClick`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowClick {
    /// Shift: `selectRange`.
    Range,
    /// ⌘ on the Mac, Ctrl elsewhere (or the Windows / Super key, which browsers report as
    /// `metaKey`): `toggleSelection`.
    Toggle,
    /// A plain click: the selection cleared, this one conversation opened (as in Mail and
    /// Finder, so a following E or ⌫ cannot reach mail ticked earlier).
    Open,
}

/// `e.shiftKey ? selectRange : e.metaKey || (e.ctrlKey && !IS_MAC) ? toggleSelection : open`.
/// GPUI's `platform` modifier is ⌘ on the Mac and the Windows / Super key elsewhere, which is
/// what browsers call `metaKey`. On the Mac a Control-click is a right click and never comes
/// here as a click.
pub(crate) fn row_click(shift: bool, platform: bool, control: bool, mac: bool) -> RowClick {
    if shift {
        RowClick::Range
    } else if platform || (control && !mac) {
        RowClick::Toggle
    } else {
        RowClick::Open
    }
}

/// The avatar button's click: Shift picks a range, anything else ticks or unticks the row.
pub(crate) fn avatar_click(shift: bool) -> RowClick {
    if shift { RowClick::Range } else { RowClick::Toggle }
}

/// `threadsInListOrder`: menus, confirmations and drags use the order of the visible list,
/// every row whose id is selected.
pub(crate) fn threads_in_list_order<'a, T>(threads: &'a [T], ids: &[String], id: impl Fn(&T) -> &str) -> Vec<&'a T> {
    if ids.len() == 1 {
        return threads.iter().filter(|t| id(t) == ids[0]).collect();
    }
    let selected: HashSet<&str> = ids.iter().map(String::as_str).collect();
    threads.iter().filter(|t| selected.contains(id(t))).collect()
}

/// `threadsInSelectionOrder`: palette commands use selection order, each id's first visible
/// row (an id given twice gives its row twice).
pub(crate) fn threads_in_selection_order<'a, T>(threads: &'a [T], ids: &[String], id: impl Fn(&T) -> &str) -> Vec<&'a T> {
    if ids.is_empty() {
        return Vec::new();
    }
    if ids.len() == 1 {
        return threads.iter().find(|t| id(t) == ids[0]).into_iter().collect();
    }
    let mut remaining: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut by_id: std::collections::HashMap<&str, &'a T> = std::collections::HashMap::new();
    for t in threads {
        if !remaining.remove(id(t)) {
            continue;
        }
        by_id.insert(id(t), t);
        if remaining.is_empty() {
            break;
        }
    }
    ids.iter().filter_map(|x| by_id.get(x.as_str()).copied()).collect()
}

/// Keyboard focus on a row, as WebKit keeps it for the rows' `tabIndex={0}` (with the Mac's
/// default keyboard settings, Tab stops on them and not on buttons): a press anywhere in a
/// row focuses it without the ring; Tab and Shift+Tab move it row by row with the ring; any
/// key pressed without ⌘ or Ctrl while a row has focus shows the ring (`:focus-visible`, as
/// WebKit sets it on a key press); a press outside the rows takes it away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowFocus {
    pub id: String,
    /// `:focus-visible`: the ring is drawn (while the window is active).
    pub visible: bool,
}

/// Where Tab (`forward`) or Shift+Tab takes the focus among the rows `list`: the next or
/// previous row, the first or last when no row has focus, and out of the rows (None) past
/// either end. (The window's Tab walks [`next_stop`] over the rows and the reader's bodies.)
#[cfg(test)]
pub(crate) fn tab_target(list: &[String], current: Option<&str>, forward: bool) -> Option<String> {
    next_stop(list, list.iter().find(|x| Some(x.as_str()) == current), forward)
}

/// Where Tab (`forward`) or Shift+Tab takes the focus among `stops`, in document order, as
/// WebKit's focus controller moves it: the next or previous stop; from none (or one no
/// longer there), the first or the last; past either end, out of the page (None: WebKit
/// clears the focus and hands it to the window), the next press starting again from the end.
pub(crate) fn next_stop<T: Clone + PartialEq>(stops: &[T], current: Option<&T>, forward: bool) -> Option<T> {
    let at = current.and_then(|c| stops.iter().position(|x| x == c));
    let next = match (at, forward) {
        (None, true) => 0,
        (None, false) => stops.len().checked_sub(1)?,
        (Some(i), true) => i + 1,
        (Some(i), false) => i.checked_sub(1)?,
    };
    stops.get(next).cloned()
}

/// MessageList's `overscan: 8`: the virtualizer draws the rows in view and 8 more on either
/// side, and only those are in the document (Tab reaches the list at one of them).
pub(crate) const OVERSCAN: usize = 8;

/// The rows the virtualizer has in the document when rows `first` to `last` are in view,
/// of `count`.
pub(crate) fn drawn_rows(first: usize, last: usize, count: usize) -> std::ops::Range<usize> {
    if count == 0 {
        return 0..0;
    }
    let last = last.max(first).min(count - 1);
    first.min(last).saturating_sub(OVERSCAN)..(last + OVERSCAN + 1).min(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Row {
        id: &'static str,
        account_id: &'static str,
        is_starred: bool,
    }

    fn strings(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    // tests/unit/threadSelection.test.mjs, case for case.
    const THREADS: [Row; 3] = [
        Row { id: "a", account_id: "work", is_starred: false },
        Row { id: "b", account_id: "personal", is_starred: true },
        Row { id: "a", account_id: "work", is_starred: true },
    ];
    const SELECTIONS: [&[&str]; 5] = [&[], &["missing"], &["a"], &["b", "missing", "a", "b"], &["a", "a"]];

    #[test]
    fn menu_drag_and_spam_confirmation_keep_every_matching_row_in_list_order() {
        for ids in SELECTIONS {
            let ids = strings(ids);
            let expected: Vec<&Row> = THREADS.iter().filter(|t| ids.iter().any(|i| i == t.id)).collect();
            assert_eq!(threads_in_list_order(&THREADS, &ids, |t| t.id), expected, "{ids:?}");
        }
    }

    #[test]
    fn palette_targets_retain_repeated_ids_in_selection_order_and_use_their_first_matching_row() {
        for ids in SELECTIONS {
            let ids = strings(ids);
            let expected: Vec<&Row> = ids.iter().filter_map(|i| THREADS.iter().find(|t| t.id == i)).collect();
            assert_eq!(threads_in_selection_order(&THREADS, &ids, |t| t.id), expected, "{ids:?}");
        }
    }

    #[test]
    fn the_first_matching_row_is_the_first_in_the_list() {
        // Two rows with one id (a conversation listed twice): the palette takes the first.
        let ids = strings(&["a"]);
        let picked = threads_in_selection_order(&THREADS, &ids, |t| t.id);
        assert_eq!(picked.len(), 1);
        assert!(!picked[0].is_starred && picked[0].account_id == "work");
        assert_eq!(threads_in_list_order(&THREADS, &ids, |t| t.id).len(), 2);
    }

    fn list() -> Vec<String> {
        strings(&["t1", "t2", "t3", "t4", "t5", "t6"])
    }

    #[test]
    fn a_click_with_modifiers_picks_ranges_and_toggles_as_on_each_platform() {
        // Mac: ⌘ toggles; Control-click is the context menu there and never a click.
        assert_eq!(row_click(false, true, false, true), RowClick::Toggle);
        assert_eq!(row_click(false, false, true, true), RowClick::Open);
        // Windows and Linux: Ctrl toggles, and so does the Windows / Super key (metaKey).
        assert_eq!(row_click(false, false, true, false), RowClick::Toggle);
        assert_eq!(row_click(false, true, false, false), RowClick::Toggle);
        // Shift wins over the others on both.
        for mac in [true, false] {
            assert_eq!(row_click(true, true, true, mac), RowClick::Range);
            assert_eq!(row_click(true, false, false, mac), RowClick::Range);
            assert_eq!(row_click(false, false, false, mac), RowClick::Open);
        }
        assert_eq!(avatar_click(false), RowClick::Toggle);
        assert_eq!(avatar_click(true), RowClick::Range);
    }

    #[test]
    fn toggling_adds_in_pick_order_removes_and_moves_the_anchor() {
        let mut s = Selection::default();
        s.toggle("t3");
        s.toggle("t1");
        assert_eq!(s.ids(), strings(&["t3", "t1"]));
        assert_eq!(s.cursor(), Some("t1"));
        s.toggle("t3");
        assert_eq!(s.ids(), strings(&["t1"]));
        assert_eq!(s.cursor(), Some("t3"));
        // The next range starts at the last row picked by hand (t3), on top of t1.
        s.select_range("t5", &list(), Some("t6"));
        assert_eq!(s.ids(), strings(&["t1", "t3", "t4", "t5"]));
        assert_eq!(s.cursor(), Some("t5"));
    }

    #[test]
    fn a_range_without_a_hand_picked_start_begins_at_the_open_conversation() {
        let mut s = Selection::default();
        s.select_range("t4", &list(), Some("t2"));
        assert_eq!(s.ids(), strings(&["t2", "t3", "t4"]));
        // Upwards, and the list's order whatever the direction.
        let mut s = Selection::default();
        s.select_range("t1", &list(), Some("t3"));
        assert_eq!(s.ids(), strings(&["t1", "t2", "t3"]));
        // Nothing open (or the open one not listed): the range is the row alone.
        let mut s = Selection::default();
        s.select_range("t5", &list(), Some("gone"));
        assert_eq!(s.ids(), strings(&["t5"]));
        // A row that isn't listed changes nothing.
        s.select_range("gone", &list(), None);
        assert_eq!(s.ids(), strings(&["t5"]));
    }

    #[test]
    fn a_range_shrinks_again_without_dropping_earlier_picks() {
        let mut s = Selection::default();
        s.toggle("t1");
        s.toggle("t3");
        s.select_range("t6", &list(), None);
        assert_eq!(s.ids(), strings(&["t1", "t3", "t4", "t5", "t6"]));
        s.select_range("t4", &list(), None);
        assert_eq!(s.ids(), strings(&["t1", "t3", "t4"]));
        // Past the anchor the other way: t1 was picked before the range and stays.
        s.select_range("t2", &list(), None);
        assert_eq!(s.ids(), strings(&["t1", "t2", "t3"]));
    }

    #[test]
    fn a_range_whose_anchor_left_the_list_starts_again() {
        let mut s = Selection::default();
        s.toggle("t2");
        s.toggle("t9");
        // t9 (the anchor) isn't listed any more: the range starts at the open conversation
        // and keeps what was selected, as far as it is listed.
        s.select_range("t4", &list(), Some("t3"));
        assert_eq!(s.ids(), strings(&["t2", "t3", "t4"]));
    }

    #[test]
    fn shift_arrows_grow_from_the_cursor_or_the_open_conversation() {
        let mut s = Selection::default();
        // Nothing selected: from the open conversation.
        s.extend(1, &list(), Some("t2"));
        assert_eq!(s.ids(), strings(&["t2", "t3"]));
        assert_eq!(s.cursor(), Some("t3"));
        s.extend(1, &list(), Some("t2"));
        assert_eq!(s.ids(), strings(&["t2", "t3", "t4"]));
        s.extend(-1, &list(), Some("t2"));
        s.extend(-1, &list(), Some("t2"));
        s.extend(-1, &list(), Some("t2"));
        assert_eq!(s.ids(), strings(&["t1", "t2"]));
        // Stops at the ends.
        s.extend(-1, &list(), Some("t2"));
        assert_eq!(s.ids(), strings(&["t1", "t2"]));
        // Nothing selected and nothing open: the first row.
        let mut s = Selection::default();
        s.extend(1, &list(), None);
        assert_eq!(s.ids(), strings(&["t1"]));
        // An empty list does nothing.
        s.extend(1, &[], None);
        assert_eq!(s.ids(), strings(&["t1"]));
    }

    #[test]
    fn select_all_clear_and_dropping_ids() {
        let mut s = Selection::default();
        s.toggle("t2");
        s.select_all(&list());
        assert_eq!(s.len(), 6);
        // ⌘A keeps the anchor: a Shift range afterwards starts from it, on top of everything.
        s.select_range("t1", &list(), None);
        assert_eq!(s.len(), 6);
        s.drop_ids();
        assert!(s.is_empty() && s.cursor().is_none());
        // With nothing selected the next range starts afresh from the open conversation.
        s.select_range("t3", &list(), Some("t5"));
        assert_eq!(s.ids(), strings(&["t3", "t4", "t5"]));
        s.retain(|id| id != "t4");
        assert_eq!(s.ids(), strings(&["t3", "t5"]));
        s.clear();
        assert_eq!(s, Selection::default());
    }

    #[test]
    fn tab_walks_the_rows_and_leaves_them_past_either_end() {
        let l = list();
        assert_eq!(tab_target(&l, None, true).as_deref(), Some("t1"));
        assert_eq!(tab_target(&l, None, false).as_deref(), Some("t6"));
        assert_eq!(tab_target(&l, Some("t2"), true).as_deref(), Some("t3"));
        assert_eq!(tab_target(&l, Some("t2"), false).as_deref(), Some("t1"));
        assert_eq!(tab_target(&l, Some("t6"), true), None);
        assert_eq!(tab_target(&l, Some("t1"), false), None);
        // A focused row that left the list: as if none had focus.
        assert_eq!(tab_target(&l, Some("gone"), true).as_deref(), Some("t1"));
        assert_eq!(tab_target(&[], None, true), None);
    }

    #[test]
    fn tab_stops_run_in_document_order_and_leave_the_page_past_either_end() {
        let stops = ["r1", "r2", "r3", "body"];
        assert_eq!(next_stop(&stops, None, true), Some("r1"));
        assert_eq!(next_stop(&stops, None, false), Some("body"));
        assert_eq!(next_stop(&stops, Some(&"r3"), true), Some("body"));
        assert_eq!(next_stop(&stops, Some(&"body"), false), Some("r3"));
        assert_eq!(next_stop(&stops, Some(&"body"), true), None);
        assert_eq!(next_stop(&stops, Some(&"r1"), false), None);
        assert_eq!(next_stop(&stops, Some(&"gone"), false), Some("body"));
        assert_eq!(next_stop::<&str>(&[], None, true), None);
    }

    #[test]
    fn the_virtualizer_draws_the_rows_in_view_and_8_either_side() {
        assert_eq!(drawn_rows(0, 9, 400), 0..18);
        assert_eq!(drawn_rows(30, 39, 400), 22..48);
        assert_eq!(drawn_rows(395, 399, 400), 387..400);
        assert_eq!(drawn_rows(0, 3, 4), 0..4);
        assert_eq!(drawn_rows(0, 0, 0), 0..0);
        // A last row past the end (the footer measured, the rows not yet) is held to it.
        assert_eq!(drawn_rows(2, 50, 10), 0..10);
    }
}
