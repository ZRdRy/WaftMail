//! 自定义提醒时间 (`CustomSnoozeDialog.tsx`): a modal card over a 30% black backdrop with a
//! date and time field (the `datetime-local` input WebKit draws, `crate::datetime_field`) set
//! to an hour from now, 取消 and 设置提醒. The field has the focus when it opens (`autoFocus`),
//! on its first number. A time that isn't complete, doesn't exist or isn't in the future
//! shows 请选择将来的本地日期和时间。 under the field until the value changes; Escape cancels.
//! A click on the field opens WebKit's calendar under it (crate::datetime_popover).
//! Opened from the snooze popover's last choice and from the row menu's 稍后提醒 submenu.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::{Local, LocalResult, NaiveDateTime, TimeZone, Timelike};
use gpui::{
    canvas, div, prelude::*, px, Bounds, Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Window,
};

use super::{MenuAction, WaftApp};

// `--demo custom-snooze-calendar-e2e`, driven by tests/calendar_e2e.rs (macOS: AppKit's calendar).
#[cfg(target_os = "macos")]
mod calendar_e2e;
use crate::datetime_field::{an_hour_from, DateTimeField, Format};
use crate::model::ThreadAction;
use crate::theme::Shadow;

pub struct CustomSnoozeState {
    pub ids: Vec<String>,
    pub field: DateTimeField,
    /// 请选择将来的本地日期和时间。 is showing.
    pub error: bool,
    /// What has the focus: 0 the field, 1 取消, 2 设置提醒.
    pub focused: usize,
    /// The buttons' focus ring shows once the keyboard moved the focus (`:focus-visible`).
    pub keyboard: bool,
    pub focus: FocusHandle,
    /// The calendar under the field while it is open (crate::datetime_popover).
    pub calendar: Rc<RefCell<Option<crate::datetime_popover::Calendar>>>,
    /// The field's border box as last drawn, which the calendar hangs from.
    pub field_box: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// Tailwind `shadow-xl`.
const SHADOW_XL: [Shadow; 2] = [
    Shadow(0., 20., 25., -5., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
    Shadow(0., 8., 10., -6., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
];

/// WebKit's field: the first number starts 2px into the content box, and every separator
/// but a space has 1px on either side (measured at 14, 28 and 56px on macOS).
const FIELD_LEAD: f32 = 2.;
const SEPARATOR_PAD: f32 = 1.;
/// An empty field's grey: the text colour at this opacity (measured on red text).
const PLACEHOLDER_ALPHA: f32 = 0.34;

/// The local time of `ms`, to the minute.
fn local(ms: i64) -> NaiveDateTime {
    Local.timestamp_millis_opt(ms).single().map(|t| t.naive_local()).unwrap_or_default()
}

/// `min={localMinute(new Date())}`: now, to the minute.
fn minute(value: NaiveDateTime) -> NaiveDateTime {
    value.with_second(0).and_then(|v| v.with_nanosecond(0)).unwrap_or(value)
}

/// When a local date and time happens: the earlier of two in the hour the clocks go back
/// (as `new Date(value)` reads it); none in the hour they skip, which CustomSnoozeDialog
/// refuses because the date it gets back no longer reads as the value.
pub fn instant_of(value: NaiveDateTime) -> Option<i64> {
    match Local.from_local_datetime(&value) {
        LocalResult::Single(t) => Some(t.timestamp_millis()),
        LocalResult::Ambiguous(earlier, _) => Some(earlier.timestamp_millis()),
        LocalResult::None => None,
    }
}

/// The snooze time the dialog accepts: a complete, existing value later than `now_ms`.
pub fn accepted(value: Option<NaiveDateTime>, now_ms: i64) -> Option<i64> {
    instant_of(value?).filter(|&until| until > now_ms)
}

/// `font-variant-numeric: tabular-nums`, as WebKit sets on the field's numbers.
fn tabular() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

/// The shaped width of `text` in the field's font (14px system font, tabular figures).
fn tabular_width(window: &Window, text: &str) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut font = gpui::font(".SystemUIFont");
    font.features = tabular();
    let run = gpui::TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
        letter_spacing: Default::default(),
    };
    f32::from(window.text_system().shape_line(text.to_owned().into(), px(14.), &[run], None).width)
}

impl WaftApp {
    /// A number's width is that of its widest value (`adjustMinWidth`): its digits, or the
    /// longer of AM and PM.
    fn field_part_width(&self, field: &DateTimeField, part: usize, window: &Window) -> f32 {
        match field.format.parts.get(part) {
            Some(crate::datetime_field::Part::Field(crate::datetime_field::Kind::Period)) => {
                tabular_width(window, &field.format.am).max(tabular_width(window, &field.format.pm))
            }
            _ => {
                let (text, _) = field.display(part, NaiveDateTime::default());
                tabular_width(window, &"0".repeat(text.chars().count()))
            }
        }
    }
}

impl WaftApp {
    /// The clock the dialog reads: the sample mailbox's fixed one, or the real one.
    fn snooze_clock_ms(&self) -> i64 {
        if self.mailbox.core.is_some() {
            chrono::Utc::now().timestamp_millis()
        } else {
            self.now_ms()
        }
    }

    pub(super) fn open_custom_snooze(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let now = local(self.snooze_clock_ms());
        let state = CustomSnoozeState {
            ids,
            field: DateTimeField::new(Format::system(), an_hour_from(now)),
            error: false,
            focused: 0,
            keyboard: false,
            focus: cx.focus_handle(),
            calendar: Rc::default(),
            field_box: Rc::default(),
        };
        window.focus(&state.focus, cx);
        self.custom_snooze = Some(state);
        cx.notify();
    }

    /// A click on the field: WebKit's calendar opens under it, if it isn't open.
    fn open_snooze_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use futures::StreamExt;
        let min = minute(local(self.snooze_clock_ms()));
        let dark = self.theme().dark;
        let Some(state) = self.custom_snooze.as_ref() else { return };
        if state.calendar.borrow().is_some() {
            return;
        }
        let Some(field) = state.field_box.get() else { return };
        let Some((calendar, mut chosen)) = crate::datetime_popover::Calendar::open(window, field, state.field.value(), min, dark) else {
            return;
        };
        *state.calendar.borrow_mut() = Some(calendar);
        cx.spawn_in(window, async move |this, cx| {
            while let Some(value) = chosen.next().await {
                if this.update(cx, |app, cx| app.snooze_calendar_chose(value, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// `--demo custom-snooze-calendar`: the dialog, then a click on its field once it is laid out.
    pub(super) fn custom_snooze_calendar_demo(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.open_custom_snooze(ids, window, cx);
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |app, window, cx| app.open_snooze_calendar(window, cx));
            cx.notify();
        });
    }

    /// A day clicked in the calendar: the field takes the date with its time (`didChooseDate`);
    /// nothing (Chromium's 清除) empties it.
    fn snooze_calendar_chose(&mut self, value: Option<NaiveDateTime>, cx: &mut Context<Self>) {
        let Some(state) = self.custom_snooze.as_mut() else { return };
        let before = state.field.value();
        match value {
            Some(value) => {
                state.field.set_value(value);
                #[cfg(target_os = "macos")]
                if let Some(calendar) = state.calendar.borrow_mut().as_mut() {
                    calendar.accept_native_choice(value);
                }
            }
            None => state.field.clear(),
        }
        if state.field.value() != before {
            state.error = false;
        }
        cx.notify();
    }

    fn close_custom_snooze(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.custom_snooze.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn submit_custom_snooze(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.snooze_clock_ms();
        let Some(state) = self.custom_snooze.as_mut() else { return };
        match accepted(state.field.value(), now) {
            Some(until) => {
                let ids = std::mem::take(&mut state.ids);
                self.close_custom_snooze(window, cx);
                self.run_menu_action(MenuAction::Thread(ids, ThreadAction::Snooze(until)), window, cx);
            }
            None => {
                state.error = true;
                cx.notify();
            }
        }
    }

    fn custom_snooze_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.custom_snooze.as_mut() else { return };
        // The dialog keeps its keys (`onKeyDown={(event) => event.stopPropagation()}`).
        cx.stop_propagation();
        let key = event.keystroke.key.as_str();
        // The calendar drawn on Windows and Linux has the keyboard while it is open.
        if crate::datetime_popover::key(&state.calendar, key) {
            cx.notify();
            return;
        }
        let shift = event.keystroke.modifiers.shift;
        let plain = !event.keystroke.modifiers.platform && !event.keystroke.modifiers.control && !event.keystroke.modifiers.alt;
        if key == "escape" {
            self.close_custom_snooze(window, cx);
            return;
        }
        if key == "tab" {
            // Round the dialog: the field's numbers, 取消, 设置提醒.
            state.keyboard = true;
            match (state.focused, shift) {
                (0, false) => {
                    if !state.field.move_focus(true) {
                        state.focused = 1;
                    }
                }
                (0, true) => {
                    if !state.field.move_focus(false) {
                        state.focused = 2;
                    }
                }
                (1, false) => state.focused = 2,
                (1, true) => {
                    state.focused = 0;
                    state.field.focus_last();
                }
                (_, false) => {
                    state.focused = 0;
                    state.field.focus_first();
                }
                (_, true) => state.focused = 1,
            }
            cx.notify();
            return;
        }
        if state.focused != 0 {
            match key {
                "enter" | "space" if state.focused == 1 => self.close_custom_snooze(window, cx),
                "enter" | "space" => self.submit_custom_snooze(window, cx),
                _ => {}
            }
            return;
        }
        let before = state.field.value();
        let mut edited = true;
        match key {
            "enter" => {
                self.submit_custom_snooze(window, cx);
                return;
            }
            "up" => state.field.step(1),
            "down" => state.field.step(-1),
            "left" => {
                state.field.move_focus(false);
                edited = false;
            }
            "right" => {
                state.field.move_focus(true);
                edited = false;
            }
            "backspace" | "delete" => state.field.clear(),
            _ if plain => {
                let typed = event.keystroke.key_char.as_deref().unwrap_or(key);
                let mut chars = typed.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if c.is_ascii_digit() => state.field.type_digit(c.to_digit(10).unwrap_or(0), std::time::Instant::now()),
                    (Some(c), None) if c.is_alphabetic() => edited = state.field.type_letter(c),
                    _ => edited = false,
                }
            }
            _ => edited = false,
        }
        // Any change to the value clears the message (`onChange`), as WebKit fires `input`
        // whenever the value it reports changes.
        if edited && state.field.value() != before {
            state.error = false;
        }
        cx.notify();
    }

    pub(super) fn render_custom_snooze(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let state = self.custom_snooze.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let width = (f32::from(window.viewport_size().width) * 0.92).min(320.);
        let active = window.is_window_active();
        let now = local(self.snooze_clock_ms());
        let field_focused = state.focused == 0;
        // The focused number. WebKit on macOS (html.css, `PLATFORM(COCOA)`): the control accent
        // (#007aff, the default blue) behind white figures, in both themes, rounded 3px over the
        // field's 1px padding, the line's full 20px. Elsewhere the selected-text colours
        // (`highlight`, `highlighttext`) on the number alone: Chromium's (ui/native_theme's
        // text selection, #3390ff) on Windows, Adwaita's accent (#3584e4) under WebKitGTK,
        // white figures on both, in both themes. (Not compared with those systems' own.)
        let (highlight, highlight_text, highlight_box) = if cfg!(target_os = "macos") {
            (gpui::rgb(0x007aff), gpui::rgb(0xffffff), (0., 1., 20., 3.))
        } else if cfg!(windows) {
            (gpui::rgb(0x3390ff), gpui::rgb(0xffffff), (2., 0., 17., 0.))
        } else {
            (gpui::rgb(0x3584e4), gpui::rgb(0xffffff), (2., 0., 17., 0.))
        };
        let (highlight_top, highlight_pad, highlight_height, highlight_radius) = highlight_box;
        // Each part at WebKit's exact width: GPUI rounds a text element's width up to a whole
        // pixel, which would push every later number right.
        let parts: Vec<_> = (0..state.field.format.parts.len())
            .map(|ix| {
                let (text, placeholder) = state.field.display(ix, now);
                if state.field.is_field(ix) {
                    let lit = field_focused && active && state.field.focused == ix;
                    let mut color = t.ink;
                    if placeholder {
                        color.a *= PLACEHOLDER_ALPHA;
                    }
                    let width = self.field_part_width(&state.field, ix, window);
                    div()
                        .id(("snooze-field", ix))
                        .relative()
                        .flex_none()
                        .child(crate::compose::exact::exact_box(width, 20.))
                        .when(lit, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(highlight_top))
                                    .left(px(-highlight_pad))
                                    .rounded(px(highlight_radius))
                                    .bg(highlight)
                                    .child(crate::compose::exact::exact_box(width + 2. * highlight_pad, highlight_height)),
                            )
                        })
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .whitespace_nowrap()
                                .text_color(if lit { highlight_text } else { color })
                                .child(text),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |app, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                if let Some(state) = app.custom_snooze.as_mut() {
                                    state.focused = 0;
                                    state.keyboard = false;
                                    state.field.focus(ix);
                                    window.focus(&state.focus, cx);
                                    cx.notify();
                                }
                                app.open_snooze_calendar(window, cx);
                            }),
                        )
                        .into_any_element()
                } else {
                    let pad = if text.trim().is_empty() { 0. } else { SEPARATOR_PAD };
                    let width = tabular_width(window, &text) + 2. * pad;
                    // WebKit's field draws the time's colon raised to the figures' middle (the
                    // glyph SF has between digits, as `case` gives it; same width), and its
                    // slashes as they are.
                    let raised = text.contains(':');
                    div()
                        .relative()
                        .flex_none()
                        .child(crate::compose::exact::exact_box(width, 20.))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px(pad))
                                .whitespace_nowrap()
                                .text_color(t.ink)
                                .when(raised, |d| {
                                    d.font_features(gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1), ("case".into(), 1)])))
                                })
                                .child(text),
                        )
                        .into_any_element()
                }
            })
            .collect();
        // At their exact widths (px-3 around the label), so 取消 sits where WebKit puts it.
        let button = |ix: usize, label: String, primary: bool| {
            let ring = state.keyboard && state.focused == ix;
            let width = crate::compose::exact::text_width(window, &label, 14., FontWeight::NORMAL) + 24.;
            div()
                .id(if primary { "custom-snooze-accept" } else { "custom-snooze-cancel" })
                .relative()
                .flex_none()
                .rounded(px(8.))
                .when(primary, |d| d.bg(t.accent).text_color(gpui::white()))
                .when(!primary, |d| d.hover(|s| s.bg(t.wash)))
                .child(crate::compose::exact::exact_box(width, 32.))
                .child(div().absolute().top(px(6.)).left(px(12.)).whitespace_nowrap().child(label))
                .when(ring, |d| {
                    d.child(div().absolute().top_0().left_0().right_0().bottom_0().rounded(px(8.)).border_2().border_color(t.accent))
                })
                .on_click(cx.listener(move |app, _, window, cx| {
                    if primary {
                        app.submit_custom_snooze(window, cx);
                    } else {
                        app.close_custom_snooze(window, cx);
                    }
                }))
        };
        Some(
            gpui::deferred(
                div()
                    .id("custom-snooze-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::rgba(0x0000004d))
                    .occlude()
                    .key_context("CustomSnooze")
                    .track_focus(&state.focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.custom_snooze_key_down(e, window, cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .w(px(width))
                            .rounded(px(12.))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface_elevated)
                            .p(px(16.))
                            .text_color(t.ink)
                            .shadow(crate::theme::shadows(&SHADOW_XL))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(lang.t("自定义提醒时间")),
                            )
                            .child(
                                div()
                                    .id("custom-snooze-field")
                                    .mt(px(12.))
                                    .w_full()
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(t.border_strong)
                                    .bg(t.surface)
                                    .p(px(8.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .overflow_hidden()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|app, _: &MouseDownEvent, window, cx| {
                                            if let Some(state) = app.custom_snooze.as_mut() {
                                                if state.focused != 0 {
                                                    state.focused = 0;
                                                    state.field.focus_first();
                                                }
                                                state.keyboard = false;
                                                window.focus(&state.focus, cx);
                                                cx.notify();
                                            }
                                            app.open_snooze_calendar(window, cx);
                                        }),
                                    )
                                    // The calendar drawn on Windows and Linux (AppKit's is a window).
                                    .children(crate::datetime_popover::overlay(&state.calendar, field_focused, lang))
                                    // Where the calendar hangs from, and the calendar kept up with
                                    // the value (closed once the field has lost the focus).
                                    .child({
                                        let (calendar, field_box) = (state.calendar.clone(), state.field_box.clone());
                                        let (value, min, dark) = (state.field.value(), minute(now), t.dark);
                                        canvas(
                                            move |bounds, _, _| {
                                                field_box.set(Some(bounds));
                                                let mut open = calendar.borrow_mut();
                                                if !field_focused {
                                                    open.take();
                                                } else if let Some(open) = open.as_mut() {
                                                    open.update(bounds, value, min, dark);
                                                }
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .top(px(-1.))
                                        .left(px(-1.))
                                        .right(px(-1.))
                                        .bottom(px(-1.))
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .pl(px(FIELD_LEAD))
                                            .whitespace_nowrap()
                                            .font_features(tabular())
                                            .children(parts),
                                    ),
                            )
                            .when(state.error, |d| {
                                d.child(
                                    div()
                                        .mt(px(4.))
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .text_color(t.red)
                                        .child(lang.t("请选择将来的本地日期和时间。")),
                                )
                            })
                            .child(
                                div()
                                    .mt(px(16.))
                                    .flex()
                                    .justify_end()
                                    .gap(px(8.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .child(button(1, lang.t("取消"), false))
                                    .child(button(2, lang.t("设置提醒"), true)),
                            ),
                    ),
            )
            .with_priority(4),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn only_a_complete_future_time_is_accepted() {
        let now = instant_of(at("2026-12-10 09:30")).unwrap();
        assert_eq!(accepted(Some(at("2026-12-10 10:30")), now), Some(now + 3_600_000));
        assert_eq!(accepted(Some(at("2026-12-10 09:30")), now), None, "now is not in the future");
        assert_eq!(accepted(Some(at("2026-12-09 10:30")), now), None);
        assert_eq!(accepted(None, now), None, "an empty or impossible value");
    }

    #[test]
    fn local_times_read_back_to_the_minute() {
        let v = at("2027-03-05 21:05");
        let ms = instant_of(v).unwrap();
        assert_eq!(local(ms), v);
    }
}
