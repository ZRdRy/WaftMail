//! 移到: moving conversations to the Inbox, the archive or a folder (`moveThreads` in
//! useWaftmailStore.ts), with the toast's 撤销 that walks each one back (`undoMove`), the
//! recently used destinations (`rememberMoveTarget`), the reader's 移到 submenu
//! (ThreadReader.tsx) and the 移到文件夹 picker opened with V (MovePicker.tsx).
//!
//! The picker: a 380px card `16vh` from the top over a 25% black backdrop, a search box, the
//! destinations (the recently used ones first, under 最近使用 and 全部文件夹), ↑/↓ and Enter to
//! move, Escape or a click outside to close. The backdrop also blurs what is behind it by 4px
//! (`backdrop-blur-xs`).

use gpui::{div, prelude::*, px, Context, Entity, Focusable, FontWeight, MouseButton, ScrollHandle, Subscription, Window};
use waftmail_core::ThreadChange;

use super::menu::{Entry, Hint, Item};
use super::{toast, MenuAction, WaftApp, MONO};
use crate::compose::exact::{exact_box, text_width};
use crate::compose::input::{InputEvent, InputStyle, TextInput};
use crate::model::{Mailbox, ThreadAction};
use crate::move_targets::{self as mt, Destination, MoveCall, MoveOption, ReturnStep, Target};
use crate::theme::{parse_hex, shadows};
use crate::widgets::{icon, tabular_nums};

/// One conversation's way back after a move, for the toast's 撤销.
pub type Trip = (String, Vec<ReturnStep>);

/// What 移到 keeps: the open picker and the recently used destinations.
#[derive(Default)]
pub struct Moves {
    pub picker: Option<PickerState>,
    /// Destination keys, most recently used first (`recentMoveTargets`).
    pub recent: Vec<String>,
}

pub struct PickerState {
    ids: Vec<String>,
    pub(super) input: Entity<TextInput>,
    /// The highlighted row, among the rows shown.
    active: usize,
    /// The recent list as it was when the picker opened (`useState(recentMoveTargets)`).
    recent: Vec<String>,
    scroll: ScrollHandle,
    _events: Subscription,
}

const PICKER_W: f32 = 380.;

impl WaftApp {
    /// The conversations `ids` as `moveOptions` reads them (those still loaded).
    fn move_targets(&self, ids: &[String]) -> Vec<Target> {
        ids.iter().filter_map(|id| self.mailbox.thread(id)).map(Target::from).collect()
    }

    /// `moveOptions` for `ids`, leaving out the label or folder open in the sidebar
    /// (`activeFolderId`).
    fn move_options(&self, ids: &[String]) -> Vec<MoveOption> {
        mt::move_options(&self.move_targets(ids), &self.mailbox.folders, self.open_label(), &self.mailbox.accounts, self.lang)
    }

    /// The reader's 移到 submenu for the open conversation (`moveChoices`): every destination,
    /// the recently used first, then 查找文件夹… below a line.
    pub(super) fn reader_move_entries(&self, id: &str) -> Vec<Entry> {
        let t = self.theme();
        let ids = vec![id.to_owned()];
        let mut entries: Vec<Entry> = mt::by_recent_use(self.move_options(&ids), &self.moves.recent)
            .into_iter()
            .map(|option| {
                let tint = option.color.as_deref().and_then(parse_hex).unwrap_or(t.ink);
                Entry::Item(Item {
                    icon: Some((option.icon(), tint)),
                    label: option.name.clone(),
                    hint: option.mailbox.clone().map(Hint::Below),
                    danger: false,
                    action: MenuAction::Move(ids.clone(), option.destination),
                    submenu: None,
                })
            })
            .collect();
        if !entries.is_empty() {
            entries.push(Entry::Separator);
        }
        entries.push(Entry::item("search", t.ink, self.lang.t("查找文件夹…"), Some(Hint::Key("V".into())), MenuAction::OpenMovePicker(ids)));
        entries
    }

    /// Reads the recently used destinations saved by an earlier run.
    pub(super) fn load_recent_moves(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else { return };
        let read = cx.background_spawn(async move { core.ui_value(mt::RECENT_KEY).ok().flatten() });
        cx.spawn(async move |this, cx| {
            let saved = mt::parse_recent(read.await.as_deref());
            let _ = this.update(cx, |app, cx| {
                // A move made before the saved list arrived stays first; the saved ones follow.
                let merged = mt::merge_recent(&app.moves.recent, &saved);
                let changed = !app.moves.recent.is_empty() && merged != app.moves.recent;
                app.moves.recent = merged;
                if changed {
                    app.save_recent_moves(cx);
                }
            });
        })
        .detach();
    }

    /// `rememberMoveTarget`: first in the list from now on, and saved in the background.
    fn remember_move(&mut self, destination: &Destination, cx: &mut Context<Self>) {
        self.moves.recent = mt::remember(destination, &self.moves.recent);
        self.save_recent_moves(cx);
    }

    fn save_recent_moves(&mut self, cx: &mut Context<Self>) {
        // In order, through the app's write connection (Core::save_ui_value): two moves in a
        // row can no longer land in the wrong order, or race the move itself.
        if let Some(core) = &self.mailbox.core {
            let json = serde_json::to_string(&self.moves.recent).unwrap_or_else(|_| "[]".into());
            core.save_ui_value(mt::RECENT_KEY, &json);
        }
    }

    /// One silent change (`mutateThreads(..., { silent: true })`) to `ids`: written, taken
    /// out of the list at once when `removing` (the open one giving way to the next), then the
    /// list read again (app/list.rs). False, with the error's toast, when it failed and
    /// nothing changed.
    fn change_quietly(
        &mut self,
        ids: &[String],
        removing: bool,
        change: impl FnOnce(&mut Mailbox, &'static str) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        // `mutateThreads` clears the ticked conversations (app/multiselect.rs).
        self.clear_selection();
        let before = self.visible_ids();
        let current = self.selected.clone();
        if let Err(e) = change(&mut self.mailbox, self.folder) {
            let title = self.lang.tf("操作未完成：{0}", &[&e]);
            self.toast(toast::ToastKind::Error, title, None, cx);
            return false;
        }
        self.list_changed(ids, removing, &before, current, cx);
        cx.notify();
        true
    }

    pub(super) fn can_queue_move(&self) -> bool {
        self.mailbox.core.as_ref().is_some_and(|core| core.mail_started())
    }

    pub(super) fn queue_move(&mut self, ids: &[String], change: ThreadChange, removing: bool, cx: &mut Context<Self>) -> Option<String> {
        let core = self.mailbox.core.clone()?;
        let mut token = None;
        self.change_quietly(ids, removing, |_, folder| {
            token = Some(core.move_with_undo(ids, change, folder == "spam").map_err(|e| e.to_string())?);
            Ok(())
        }, cx);
        token
    }

    pub(super) fn cancel_moves(&mut self, tokens: Vec<String>, cx: &mut Context<Self>) {
        let Some(core) = &self.mailbox.core else { return };
        let error = match core.undo_moves(tokens) {
            Ok(true) => None,
            Ok(false) => Some(self.lang.t("邮件位置已变化或撤销时间已过，请刷新邮箱。")),
            Err(e) => Some(self.lang.tf("操作未完成：{0}", &[e.message()])),
        };
        if let Some(title) = error {
            self.toast(toast::ToastKind::Error, title, None, cx);
        }
        self.refresh_all(None, cx);
        cx.notify();
    }

    /// `moveThreads`: one call per target folder (or one unarchive / archive) for what isn't
    /// there yet; 已在「X」中 when nothing would move, else 已移到「X」 with 撤销. Returns the
    /// ways back of what moved.
    pub(super) fn move_threads(&mut self, ids: Vec<String>, destination: Destination, cx: &mut Context<Self>) -> Option<Vec<Trip>> {
        let targets = self.move_targets(&ids);
        let name = destination.name(self.lang);
        let calls = mt::move_calls(&targets, &destination);
        if calls.is_empty() {
            let title = self.lang.tf("已在「{0}」中", &[&name]);
            self.toast(toast::ToastKind::Normal, title, None, cx);
            return None;
        }
        let mut moved = Vec::new();
        let mut tokens = Vec::new();
        for call in calls {
            let ids = call.ids().to_vec();
            if self.can_queue_move() {
                let change = match &call {
                    MoveCall::Folder(_, folder_id) => Some((ThreadChange::Move { folder_id: folder_id.clone() }, true)),
                    MoveCall::Archive(_) => Some((ThreadChange::Archive, self.removes_from_list(ThreadAction::Archive))),
                    MoveCall::Inbox(_) => None,
                };
                if let Some((change, removing)) = change {
                    if let Some(token) = self.queue_move(&ids, change, removing, cx) {
                        tokens.push(token);
                        moved.extend(ids);
                    }
                    continue;
                }
            }
            let changed = match call {
                MoveCall::Folder(ids, folder) => self.change_quietly(&ids, true, |m, f| m.move_threads(&ids, &folder, f), cx),
                MoveCall::Inbox(ids) => {
                    let removing = self.removes_from_list(ThreadAction::MoveToInbox);
                    self.change_quietly(&ids, removing, |m, f| m.apply(&ids, ThreadAction::MoveToInbox, f), cx)
                }
                MoveCall::Archive(ids) => {
                    let removing = self.removes_from_list(ThreadAction::Archive);
                    self.change_quietly(&ids, removing, |m, f| m.apply(&ids, ThreadAction::Archive, f), cx)
                }
            };
            if changed {
                moved.extend(ids);
            }
        }
        if moved.is_empty() {
            return None;
        }
        let trips: Vec<Trip> = targets.iter().filter(|t| moved.contains(&t.id)).map(|t| (t.id.clone(), mt::return_trip(t))).collect();
        self.remember_move(&destination, cx);
        let title = self.lang.tf("已移到「{0}」", &[&name]);
        let action = if tokens.is_empty() { MenuAction::UndoMove(trips.clone()) } else { MenuAction::CancelMoves(tokens) };
        let undo = Some((self.lang.t("撤销"), action));
        self.toast(toast::ToastKind::Success, title, undo, cx);
        Some(trips)
    }

    /// `undoMove`: each group of conversations with the same way back, step by step, silently.
    pub(super) fn undo_move(&mut self, trips: Vec<Trip>, cx: &mut Context<Self>) {
        for (ids, steps) in mt::group_trips(&trips) {
            for step in steps {
                let action = match step {
                    ReturnStep::Move(folder) => {
                        self.change_quietly(&ids, true, |m, f| m.move_threads(&ids, &folder, f), cx);
                        continue;
                    }
                    ReturnStep::Trash => ThreadAction::Trash,
                    ReturnStep::Spam => ThreadAction::Spam,
                    ReturnStep::Unarchive => ThreadAction::Unarchive,
                    ReturnStep::Snooze(until) => ThreadAction::Snooze(until),
                    ReturnStep::Archive => ThreadAction::Archive,
                };
                let removing = self.removes_from_list(action);
                self.change_quietly(&ids, removing, |m, f| m.apply(&ids, action, f), cx);
            }
        }
    }

    /// `openMovePicker`: the picker for `ids`, its search box focused.
    pub(super) fn open_move_picker(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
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
        let placeholder = self.lang.t("移到文件夹…");
        let input = cx.new(|cx| TextInput::new(placeholder, style, window, cx));
        let events = cx.subscribe_in(&input, window, |app, _, event: &InputEvent, window, cx| app.move_picker_event(event, window, cx));
        window.focus(&input.read(cx).focus_handle(cx), cx);
        self.moves.picker = Some(PickerState {
            ids,
            input,
            active: 0,
            recent: self.moves.recent.clone(),
            scroll: ScrollHandle::new(),
            _events: events,
        });
        cx.notify();
    }

    /// `closeMovePicker`: the focus goes back to the window.
    pub(super) fn close_move_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.moves.picker.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// The options and the two lists the picker shows now.
    pub(super) fn picker_rows(&self, picker: &PickerState, cx: &gpui::App) -> (Vec<MoveOption>, Vec<usize>, Vec<usize>) {
        let options = self.move_options(&picker.ids);
        let query = picker.input.read(cx).text().to_owned();
        let (recent, others) = mt::picker_rows(&options, &query, &picker.recent);
        (options, recent, others)
    }

    fn choose_move(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.moves.picker.as_ref() else { return };
        let (options, recent, others) = self.picker_rows(picker, cx);
        let rows: Vec<usize> = recent.into_iter().chain(others).collect();
        let Some(&index) = rows.get(row.unwrap_or(picker.active.min(rows.len().saturating_sub(1)))) else { return };
        let ids = picker.ids.clone();
        self.close_move_picker(window, cx);
        self.move_threads(ids, options[index].destination.clone(), cx);
    }

    fn move_picker_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.moves.picker.as_ref() else { return };
        match event {
            InputEvent::Changed => {
                if let Some(p) = self.moves.picker.as_mut() {
                    p.active = 0;
                }
                cx.notify();
            }
            InputEvent::Up | InputEvent::Down => {
                let (_, recent, others) = self.picker_rows(picker, cx);
                let n = recent.len() + others.len();
                if n == 0 {
                    return;
                }
                let current = picker.active.min(n - 1);
                let next = if *event == InputEvent::Down { (current + 1) % n } else { (current + n - 1) % n };
                // `scrollIntoView({ block: "nearest" })`: headings are children of the list too.
                let child = next + usize::from(!recent.is_empty()) + usize::from(!recent.is_empty() && !others.is_empty() && next >= recent.len());
                picker.scroll.scroll_to_item(child);
                if let Some(p) = self.moves.picker.as_mut() {
                    p.active = next;
                }
                cx.notify();
            }
            InputEvent::Enter => self.choose_move(None, window, cx),
            InputEvent::Escape => self.close_move_picker(window, cx),
            _ => {}
        }
    }

    pub(super) fn render_move_picker(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let picker = self.moves.picker.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let (options, recent, others) = self.picker_rows(picker, cx);
        let count = recent.len() + others.len();
        let current = picker.active.min(count.saturating_sub(1));
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        // `pt-[16vh]`, in WebKit's 1/64px layout units; measured, as GPUI rounds stated lengths.
        let top = (0.16 * vh * 64.).floor() / 64.;
        let width = PICKER_W.min(vw - 32.);

        let heading = |text: String| {
            div()
                .px(px(10.))
                .pt(px(6.))
                .pb(px(4.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .font_weight(FontWeight::SEMIBOLD)
                .letter_spacing(px(0.525))
                .text_color(t.ink_3)
                .child(text.to_uppercase())
                .into_any_element()
        };
        let row = |shown: usize, option: &MoveOption, cx: &mut Context<Self>| {
            let lit = shown == current;
            let tint = option.color.as_deref().and_then(parse_hex).unwrap_or(t.ink_3);
            div()
                .id(("move-row", shown))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(10.))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .text_color(t.ink)
                .when(lit, |d| d.bg(t.accent_soft))
                .child(icon(option.icon(), 14., tint))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().child(option.name.clone()))
                        .children(option.mailbox.clone().map(|m| {
                            div().truncate().text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_3).child(m)
                        })),
                )
                .when(lit, |d| d.child(div().text_size(px(12.)).line_height(px(18.)).font_family(MONO).text_color(t.ink_3).child("↵")))
                .on_mouse_move(cx.listener(move |app, _, _, cx| {
                    if let Some(p) = app.moves.picker.as_mut() {
                        if p.active != shown {
                            p.active = shown;
                            cx.notify();
                        }
                    }
                }))
                .on_click(cx.listener(move |app, _, window, cx| app.choose_move(Some(shown), window, cx)))
                .into_any_element()
        };
        let mut list: Vec<gpui::AnyElement> = Vec::new();
        if count == 0 {
            list.push(
                div()
                    .py(px(24.))
                    .flex()
                    .justify_center()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .text_color(t.ink_3)
                    .child(lang.t("没有匹配的文件夹"))
                    .into_any_element(),
            );
        } else {
            if !recent.is_empty() {
                list.push(heading(lang.t("最近使用")));
            }
            for (shown, &ix) in recent.iter().enumerate() {
                list.push(row(shown, &options[ix], cx));
            }
            if !recent.is_empty() && !others.is_empty() {
                list.push(heading(lang.t("全部文件夹")));
            }
            for (n, &ix) in others.iter().enumerate() {
                list.push(row(recent.len() + n, &options[ix], cx));
            }
        }

        let header = div()
            .h(px(44.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(14.))
            .border_b_1()
            .border_color(t.border)
            .child(icon("folder-input", 16., t.ink_3))
            .child(div().flex_1().min_w_0().child(picker.input.clone()))
            .when(picker.ids.len() > 1, |d| {
                d.child(
                    div()
                        .flex_none()
                        .rounded(px(9999.))
                        .bg(t.accent_soft)
                        .px(px(8.))
                        .py(px(2.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .font_weight(FontWeight::MEDIUM)
                        .font_features(tabular_nums())
                        .text_color(t.accent_text)
                        .child(lang.tf("{0} 个会话", &[&picker.ids.len().to_string()])),
                )
            });
        let footer = div()
            .h(px(32.))
            .flex_none()
            .px(px(14.))
            .border_t_1()
            .border_color(t.border_subtle)
            .flex()
            .items_center()
            .justify_end()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(t.ink_3)
            .child({
                // At its exact width, so the right-aligned line starts where WebKit's does
                // (GPUI rounds a text element's width up to a whole pixel).
                let keys = lang.t("↑↓ 选择 · ↵ 移动 · ESC 关闭");
                let width = text_width(window, &keys, 12., FontWeight::NORMAL);
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(div().w(px(0.)).whitespace_nowrap().child(keys))
                    .child(exact_box(width, 0.))
            });
        let panel = div()
            .id("move-picker")
            .occlude()
            .w(px(width))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .shadow(shadows(&t.modal_shadow))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(
                div()
                    .id("move-picker-list")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .track_scroll(&picker.scroll)
                    .p(px(6.))
                    .children(list),
            )
            .child(footer);
        Some(
            gpui::deferred(
                div()
                    .id("move-picker-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(16.))
                    .bg(gpui::rgba(0x00000040))
                    .backdrop_blur(px(4.))
                    .occlude()
                    .key_context("MovePicker")
                    // A press on the backdrop closes the picker.
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _, window, cx| app.close_move_picker(window, cx)))
                    .child(exact_box(0., top))
                    .child(panel),
            )
            .with_priority(4),
        )
    }

    /// `--demo move-picker…`: V on the open conversation, then a search typed into the box;
    /// `move-picker-multi`: V with the second to fourth conversations ticked.
    pub(super) fn move_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo == "move-picker-multi" {
            self.multiselect_shot_demo("multiselect", cx);
        }
        let ids = self.targets();
        if demo.ends_with("-recent") {
            // As after one move there.
            self.moves.recent = vec!["acct-personal:账单".into()];
        }
        if let Some(query) = demo.strip_prefix("move-e2e:") {
            return self.move_end_to_end(query.to_owned(), window, cx);
        }
        self.open_move_picker(ids, window, cx);
        let query = match demo {
            "move-picker-query" => "a",
            "move-picker-empty" => "zz",
            _ => return,
        };
        if let Some(picker) = self.moves.picker.as_ref() {
            picker.input.update(cx, |input, cx| input.set_text(query, cx));
        }
    }

    /// `--demo move-e2e:<search>` (with `--data-dir`, for checking the database): V, the
    /// search typed, Enter; three seconds later, while the toast still shows (4 s), its 撤销 is
    /// pressed. Each step is printed. `move-e2e:menu:<name>` picks the reader's 更多操作 › 移到
    /// entry of that name instead, running its action as a click does.
    fn move_end_to_end(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.targets();
        if let Some(name) = query.strip_prefix("menu:") {
            let Some(id) = ids.first() else { return };
            let entries = self.reader_move_entries(id);
            let labels: Vec<&str> = entries.iter().filter_map(|e| match e { Entry::Item(i) => Some(i.label.as_str()), _ => None }).collect();
            eprintln!("[move-e2e] 移到 submenu for {ids:?}: {labels:?}");
            let action = entries.into_iter().find_map(|e| match e {
                Entry::Item(i) if i.label == name => Some(i.action),
                _ => None,
            });
            if let Some(action) = action {
                self.run_menu_action(action, window, cx);
            }
        } else {
            eprintln!("[move-e2e] picker for {ids:?}");
            self.open_move_picker(ids, window, cx);
            if let Some(picker) = self.moves.picker.as_ref() {
                picker.input.update(cx, |input, cx| input.set_text(&query, cx));
            }
            if let Some(picker) = self.moves.picker.as_ref() {
                let (options, recent, others) = self.picker_rows(picker, cx);
                let rows: Vec<String> = recent.iter().chain(&others).map(|&i| options[i].name.clone()).collect();
                eprintln!("[move-e2e] rows for {query:?}: {rows:?}");
            }
            self.choose_move(None, window, cx);
        }
        eprintln!("[move-e2e] moved; recent {:?}; selected {:?}", self.moves.recent, self.selected);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let pressed = app.press_newest_toast_action(window, cx);
                eprintln!("[move-e2e] pressed {pressed:?}");
            });
        })
        .detach();
    }
}
