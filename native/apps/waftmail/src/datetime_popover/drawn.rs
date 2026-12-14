//! The calendar a `datetime-local` field opens where the desktop app's WebView draws its own
//! (crate::datetime_popover is AppKit's NSDatePicker on macOS), drawn here in GPUI as that
//! WebView draws it:
//!
//! - **Windows** (WebView2, Chromium): Blink's page popup for `datetime-local`
//!   (third_party/blink/renderer/core/html/forms/resources: calendar_picker.css/.js,
//!   time_picker.css/.js, datetimelocal_picker.js), at its sizes and colours: the month title,
//!   ↑ and ↓ for the months, the weekday labels, six rows of 28px days, 清除 and 今天 under
//!   them, and the hour and minute columns on the right, light and dark
//!   (`prefers-color-scheme: dark`). It takes the keyboard while it is open: the arrows move
//!   the chosen day (a week up and down), Page Up and Page Down the month, Enter closes it,
//!   Escape puts the value back (or closes it when nothing changed). Every choice goes into
//!   the field at once (`pagePopupController.setValue`); days before the minimum are greyed
//!   and can't be chosen, and ↑ stops at the minimum's month.
//! - **Linux** (WebKitGTK, WebDateTimePickerGtk.cpp): a GtkCalendar in a GtkPopover under the
//!   field, in Adwaita's look (libadwaita _calendar.scss, _popovers.scss): month and year
//!   each with ‹ and ›, the weekday names, the days with today underlined and the chosen one
//!   on the accent colour. WebKitGTK gives it no limits. A day clicked goes into the field
//!   with its time (`didChooseDate`); the arrows move the keyboard focus and Enter or Space
//!   chooses; Escape closes it.
//!
//! Not drawn: Chromium's month list behind the title (the title does nothing) and its time
//! columns' endless looping (they hold three rounds of the hours and minutes, started at the
//! middle one).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use futures::channel::mpsc::UnboundedSender;
use gpui::prelude::*;
use gpui::{anchored, canvas, deferred, div, point, px, AnyElement, Div, FontWeight, MouseButton, Rgba, ScrollHandle, Window};

use crate::i18n::Lang;
use crate::theme::{shadows, Shadow};

/// Whose calendar is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// WebView2's (Blink's page popup).
    Chromium,
    /// WebKitGTK's (GtkCalendar).
    Gtk,
}

impl Style {
    /// This system's WebView's.
    pub fn native() -> Style {
        if cfg!(windows) {
            Style::Chromium
        } else {
            Style::Gtk
        }
    }
}

thread_local! {
    /// `--demo custom-snooze-calendar-chromium` / `-gtk`: the drawn calendar on this Mac too.
    static FORCED: Cell<Option<Style>> = const { Cell::new(None) };
}

pub fn force(style: Style) {
    FORCED.with(|f| f.set(Some(style)));
}

pub fn forced() -> Option<Style> {
    FORCED.with(Cell::get)
}

/// The first day of a week in the language's usual region (CLDR `firstDay`): Monday in France
/// and Spain, Sunday in the United States, China, Taiwan and Japan. 0 is Sunday.
pub fn first_weekday(lang: Lang) -> u32 {
    match lang {
        Lang::Fr | Lang::Es => 1,
        _ => 0,
    }
}

fn first_of(day: NaiveDate) -> NaiveDate {
    day.with_day(1).unwrap_or(day)
}

/// `month` moved by `delta` months, on its first day.
fn add_months(month: NaiveDate, delta: i32) -> NaiveDate {
    let index = month.year() * 12 + month.month0() as i32 + delta;
    NaiveDate::from_ymd_opt(index.div_euclid(12), index.rem_euclid(12) as u32 + 1, 1).unwrap_or(month)
}

/// `day`'s day of the month in `month`, or the month's last day.
fn same_day_in(month: NaiveDate, day: u32) -> NaiveDate {
    (0..4).find_map(|back| month.with_day(day.saturating_sub(back).max(1))).unwrap_or(month)
}

/// The 42 days shown for `month`, from the week holding its first day.
pub fn grid(month: NaiveDate, first_weekday: u32) -> Vec<NaiveDate> {
    let first = first_of(month);
    let back = (first.weekday().num_days_from_sunday() + 7 - first_weekday) % 7;
    let start = first - Duration::days(back as i64);
    (0..42).map(|i| start + Duration::days(i)).collect()
}

/// The open calendar's state.
pub struct Picker {
    pub style: Style,
    /// The month shown, on its first day.
    pub month: NaiveDate,
    /// The chosen day (Chromium: none when no day can be chosen).
    pub selected: Option<NaiveDate>,
    /// The time the field's value has (Chromium's hour and minute columns).
    pub time: NaiveTime,
    /// GtkCalendar's keyboard focus, and whether the keyboard has moved it (its focus ring).
    pub focus: NaiveDate,
    pub keyboard: bool,
    /// The field's value when it opened, for Escape.
    initial: Option<NaiveDateTime>,
    /// Nothing before it can be chosen (Chromium); its date is today.
    pub min: NaiveDateTime,
    pub dark: bool,
    /// Closed from inside (Enter, Escape, 清除, a click elsewhere).
    pub closed: bool,
    sender: UnboundedSender<Option<NaiveDateTime>>,
    hours: ScrollHandle,
    minutes: ScrollHandle,
    scrolled: bool,
}

impl Picker {
    pub fn new(style: Style, value: Option<NaiveDateTime>, min: NaiveDateTime, dark: bool, sender: UnboundedSender<Option<NaiveDateTime>>) -> Picker {
        let today = min.date();
        // With no value, Chromium starts on today when it can be chosen; GtkCalendar always does.
        let selected = value.map(|v| v.date()).or(Some(today));
        let shown = selected.unwrap_or(today);
        Picker {
            style,
            month: first_of(shown),
            selected,
            time: value.map_or(min.time(), |v| v.time()),
            focus: shown,
            keyboard: false,
            initial: value,
            min,
            dark,
            closed: false,
            sender,
            hours: ScrollHandle::new(),
            minutes: ScrollHandle::new(),
            scrolled: false,
        }
    }

    pub fn today(&self) -> NaiveDate {
        self.min.date()
    }

    /// The day can be chosen: on or after the minimum's day (Chromium); any day (GtkCalendar,
    /// which WebKitGTK gives no limits).
    pub fn enabled(&self, day: NaiveDate) -> bool {
        self.style == Style::Gtk || day >= self.min.date()
    }

    /// The value the calendar shows: the chosen day at the field's time.
    pub fn value(&self) -> Option<NaiveDateTime> {
        self.selected.map(|d| d.and_time(self.time))
    }

    fn push(&self) {
        if let Some(value) = self.value() {
            let _ = self.sender.unbounded_send(Some(value));
        }
    }

    /// The field's value changed, or the limit or the appearance did (`updatePicker`).
    pub fn update(&mut self, value: Option<NaiveDateTime>, min: NaiveDateTime, dark: bool) {
        self.min = min;
        self.dark = dark;
        if let Some(value) = value.filter(|v| Some(*v) != self.value()) {
            self.selected = Some(value.date());
            self.time = value.time();
            self.month = first_of(value.date());
            self.focus = value.date();
        }
    }

    /// A click on a day (`selectRangeContainingDay`, GtkCalendar's `day-selected`): it is
    /// chosen and its month shown.
    pub fn choose(&mut self, day: NaiveDate) {
        if !self.enabled(day) {
            return;
        }
        self.selected = Some(day);
        self.focus = day;
        self.month = first_of(day);
        self.push();
    }

    /// Whether the month before can be shown (Chromium: not before the minimum's).
    pub fn can_go_back(&self) -> bool {
        self.style == Style::Gtk || self.month > first_of(self.min.date())
    }

    /// ↑/↓ (Chromium), ‹/› (GtkCalendar's month, 12 for its year): the month moves and the
    /// chosen day with it, to the same day of the month or the nearest that can be chosen
    /// (`ensureSelectionIsWithinCurrentMonth`).
    pub fn shift_month(&mut self, delta: i32) {
        if delta < 0 && !self.can_go_back() {
            return;
        }
        self.month = add_months(self.month, delta);
        let day = self.selected.unwrap_or(self.focus).day();
        let mut moved = same_day_in(self.month, day);
        if !self.enabled(moved) {
            moved = self.min.date();
        }
        self.selected = Some(moved);
        self.focus = moved;
        self.push();
    }

    /// 今天 (Chromium): today chosen, at the field's time.
    pub fn choose_today(&mut self) {
        let today = self.today();
        self.choose(today);
    }

    /// A time cell (Chromium): the chosen day at that hour or minute.
    fn choose_time(&mut self, hour: Option<u32>, minute: Option<u32>) {
        let time = NaiveTime::from_hms_opt(hour.unwrap_or(self.time.hour()), minute.unwrap_or(self.time.minute()), 0);
        if let Some(time) = time {
            self.time = time;
            self.push();
        }
    }

    /// 清除: the field emptied and the calendar closed (`setValueAndClosePopup(0, '')`).
    fn clear(&mut self) {
        let _ = self.sender.unbounded_send(None);
        self.closed = true;
    }

    /// A key while the calendar is open (it has the keyboard).
    pub fn key(&mut self, key: &str) {
        match self.style {
            Style::Chromium => self.chromium_key(key),
            Style::Gtk => self.gtk_key(key),
        }
    }

    /// DateTimeLocalPicker's `onKeyDown_` and CalendarPicker's `onCalendarTableKeyDown`.
    fn chromium_key(&mut self, key: &str) {
        let Some(selected) = self.selected else {
            if key == "escape" {
                self.closed = true;
            }
            return;
        };
        let step = |days: i64| {
            let target = selected + Duration::days(days);
            // The nearest that can be chosen, looking the way it moved: backwards there is
            // none before the minimum.
            if self.enabled(target) {
                Some(target)
            } else if days > 0 {
                Some(self.min.date())
            } else {
                None
            }
        };
        let moved = match key {
            "left" => step(-1),
            "right" => step(1),
            "up" => step(-7),
            "down" => step(7),
            "pageup" => {
                if self.can_go_back() {
                    self.shift_month(-1);
                }
                return;
            }
            "pagedown" => {
                self.shift_month(1);
                return;
            }
            "enter" => {
                self.push();
                self.closed = true;
                return;
            }
            "escape" => {
                if self.value() == self.initial {
                    self.closed = true;
                } else {
                    // Back to the value it opened with; it stays open.
                    if let Some(initial) = self.initial {
                        self.selected = Some(initial.date());
                        self.time = initial.time();
                        self.month = first_of(initial.date());
                    }
                    let _ = self.sender.unbounded_send(self.initial);
                }
                return;
            }
            _ => return,
        };
        if let Some(day) = moved {
            self.choose(day);
        }
    }

    /// GtkCalendar's keys: the arrows move the focus, Enter and Space choose it; GtkPopover's
    /// Escape closes.
    fn gtk_key(&mut self, key: &str) {
        let days = match key {
            "left" => -1,
            "right" => 1,
            "up" => -7,
            "down" => 7,
            "enter" | "space" => {
                let focus = self.focus;
                self.choose(focus);
                return;
            }
            "escape" => {
                self.closed = true;
                return;
            }
            _ => return,
        };
        self.keyboard = true;
        self.focus += Duration::days(days);
        self.month = first_of(self.focus);
    }
}

fn hex(v: u32, a: f32) -> Rgba {
    Rgba { r: ((v >> 16) & 0xff) as f32 / 255., g: ((v >> 8) & 0xff) as f32 / 255., b: (v & 0xff) as f32 / 255., a }
}

/// The calendar under the field (`anchor`: its border box in the window).
pub fn view(picker: &Rc<RefCell<Picker>>, anchor: [f32; 4], lang: Lang) -> AnyElement {
    let style = picker.borrow().style;
    let [x, y, w, h] = anchor;
    let (panel, left) = match style {
        Style::Chromium => (chromium(picker, lang), x),
        Style::Gtk => (gtk(picker, lang), x + w / 2. - GTK_WIDTH / 2.),
    };
    let close = picker.clone();
    deferred(
        anchored().position(point(px(left), px(y + h))).snap_to_window_with_margin(px(4.)).child(
            panel
                .id("datetime-calendar")
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                // A press anywhere else closes it (the popup loses the focus).
                .on_mouse_down_out(move |_, window, _| {
                    close.borrow_mut().closed = true;
                    window.refresh();
                }),
        ),
    )
    .with_priority(5)
    .into_any_element()
}

/// Calls `f` on the picker and draws again.
fn act(picker: &Rc<RefCell<Picker>>, f: impl Fn(&mut Picker) + 'static) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    let picker = picker.clone();
    move |_, window, _| {
        f(&mut picker.borrow_mut());
        window.refresh();
    }
}

// ---- Chromium (WebView2) ----

/// Blink's sizes: `DayCell` 28×28, `CalendarPicker.Padding` 10, `CalendarHeaderView` 24 high
/// and 10 below, `CalendarTableHeaderView` 29, six `VisibleRows`, `TodayButtonHeight` 28;
/// `DateTimeLocalPicker.Height` 280; two `TimePicker.ColumnWidth` 56 columns of 52px cells.
const CHROMIUM_CALENDAR_WIDTH: f32 = 217.;
const CHROMIUM_WIDTH: f32 = 334.;
const CHROMIUM_HEIGHT: f32 = 280.;

struct ChromiumColors {
    bg: Rgba,
    border: Rgba,
    divider: Rgba,
    text: Rgba,
    other_month: Rgba,
    disabled: Rgba,
    today_border: Rgba,
    selected_bg: Rgba,
    selected_text: Rgba,
    selected_border: Rgba,
    hover_bg: Rgba,
    hover_text: Option<Rgba>,
    hover_border: Rgba,
    link: Rgba,
    /// `.calendar-table-view:focus .day-cell.selected`'s outline: width and colour.
    focus: (f32, Rgba),
}

impl ChromiumColors {
    fn new(dark: bool) -> ChromiumColors {
        if dark {
            ChromiumColors {
                bg: hex(0x3b3b3b, 1.),
                border: hex(0x858585, 1.),
                divider: hex(0x858585, 1.),
                text: hex(0xffffff, 1.),
                other_month: hex(0xffffff, 1.),
                disabled: hex(0xffffff, 0.3),
                today_border: hex(0x767676, 1.),
                selected_bg: hex(0x99c8ff, 1.),
                selected_text: hex(0x3b3b3b, 1.),
                selected_border: hex(0xffffff, 1.),
                hover_bg: hex(0xd1e6ff, 1.),
                hover_text: Some(hex(0x3b3b3b, 1.)),
                hover_border: hex(0xffffff, 1.),
                link: hex(0x99c8ff, 1.),
                focus: (1., hex(0xffffff, 1.)),
            }
        } else {
            ChromiumColors {
                bg: hex(0xffffff, 1.),
                border: hex(0xbfbfbf, 1.),
                divider: hex(0xcecece, 1.),
                text: hex(0x101010, 1.),
                other_month: hex(0x767676, 1.),
                disabled: hex(0x101010, 0.3),
                today_border: hex(0x767676, 1.),
                selected_bg: hex(0x0075ff, 1.),
                selected_text: hex(0xffffff, 1.),
                selected_border: hex(0x0075ff, 1.),
                hover_bg: hex(0x0075ff, 0.3),
                hover_text: None,
                hover_border: hex(0x000000, 1.),
                link: hex(0x0078d4, 1.),
                focus: (2., hex(0x101010, 1.)),
            }
        }
    }
}

/// The month title (`MonthPopupButton`, ICU's year-and-month).
pub fn chromium_title(lang: Lang, month: NaiveDate) -> String {
    let (y, m) = (month.year(), month.month());
    match lang {
        Lang::ZhCn | Lang::ZhHant | Lang::Ja => format!("{y}年{m}月"),
        Lang::En => format!("{} {y}", MONTHS_EN[month.month0() as usize]),
        Lang::Fr => format!("{} {y}", MONTHS_FR[month.month0() as usize]),
        Lang::Es => format!("{} de {y}", MONTHS_ES[month.month0() as usize]),
    }
}

const MONTHS_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_FR: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const MONTHS_ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];

/// The weekday labels from Sunday (Windows' shortest day names, which Blink's LocaleWin uses).
fn chromium_weekdays(lang: Lang) -> [&'static str; 7] {
    match lang {
        Lang::ZhCn | Lang::ZhHant => ["日", "一", "二", "三", "四", "五", "六"],
        Lang::Ja => ["日", "月", "火", "水", "木", "金", "土"],
        Lang::En => ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"],
        Lang::Fr => ["di", "lu", "ma", "me", "je", "ve", "sa"],
        Lang::Es => ["D", "L", "M", "X", "J", "V", "S"],
    }
}

/// 清除 and 今天 (`clearLabel`, `todayLabel`).
fn chromium_buttons(lang: Lang) -> (&'static str, &'static str) {
    match lang {
        Lang::ZhCn | Lang::ZhHant => ("清除", "今天"),
        Lang::Ja => ("クリア", "今日"),
        Lang::En => ("Clear", "Today"),
        Lang::Fr => ("Effacer", "Aujourd'hui"),
        Lang::Es => ("Borrar", "Hoy"),
    }
}

/// Blink's ↑ (`_BackwardTriangle`) or ↓ (`_ForwardTriangle`), 16×16.
fn arrow(up: bool, color: Rgba) -> impl IntoElement {
    const UP: [(f32, f32); 9] = [
        (14.6484, 8.10156),
        (8.5, 1.95312),
        (8.5, 16.),
        (7.5, 16.),
        (7.5, 1.95312),
        (1.35156, 8.10156),
        (0.648438, 7.39844),
        (8., 0.046875),
        (15.3516, 7.39844),
    ];
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let o = bounds.origin;
            let points: Vec<_> = UP.iter().map(|&(x, y)| o + point(px(x), px(if up { y } else { 16. - y }))).collect();
            let mut path = gpui::PathBuilder::fill();
            path.add_polygon(&points, true);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(16.))
}

/// The title's disclosure triangle, 7×5: `polygon points='0,1 7,1 3.5,5'`.
fn triangle(color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let o = bounds.origin;
            let points = [o + point(px(0.), px(1.)), o + point(px(7.), px(1.)), o + point(px(3.5), px(5.))];
            let mut path = gpui::PathBuilder::fill();
            path.add_polygon(&points, true);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w(px(7.))
    .h(px(5.))
}

fn chromium(picker: &Rc<RefCell<Picker>>, lang: Lang) -> Div {
    let mut p = picker.borrow_mut();
    let c = ChromiumColors::new(p.dark);
    let first = first_weekday(lang);
    let labels = chromium_weekdays(lang);
    let today = p.today();
    let can_back = p.can_go_back();
    let font = |d: Div| d.text_size(px(12.)).line_height(px(15.));

    let nav = |id: &'static str, up: bool, enabled: bool| {
        let base = div()
            .id(id)
            .w(px(28.))
            .h(px(24.))
            .ml(px(4.))
            .flex()
            .justify_center()
            .pt(px(4.))
            .border_1()
            .border_color(hex(0, 0.))
            .child(arrow(up, if enabled { c.text } else { c.disabled }));
        if enabled {
            base.hover(|s| s.bg(c.hover_bg).border_color(c.hover_border))
                .on_click(act(picker, move |p| p.shift_month(if up { -1 } else { 1 })))
        } else {
            base
        }
    };
    let header = div()
        .flex()
        .h(px(24.))
        .child(
            div()
                .flex_1()
                .flex()
                .items_center()
                .text_color(c.text)
                .font_weight(FontWeight::BOLD)
                .child(font(div()).child(chromium_title(lang, p.month)))
                .child(div().ml(px(4.)).mr(px(1.)).mb(px(2.)).child(triangle(c.text))),
        )
        .child(nav("calendar-previous", true, can_back))
        .child(nav("calendar-next", false, true));

    let weekdays = div().flex().mt(px(10.)).h(px(29.)).pt(px(1.)).children((0..7).map(|i| {
        font(div()).w(px(28.)).line_height(px(28.)).text_center().text_color(c.text).child(labels[((first + i) % 7) as usize])
    }));

    let days = grid(p.month, first);
    let rows = days.chunks(7).enumerate().map(|(row, week)| {
        div().flex().h(px(28.)).children(week.iter().enumerate().map(|(col, &day)| {
            let enabled = p.enabled(day);
            let selected = p.selected == Some(day);
            let (bg, text, border) = if !enabled {
                (c.bg, c.disabled, hex(0, 0.))
            } else if selected {
                (c.selected_bg, c.selected_text, c.focus.1)
            } else if day == today {
                (c.bg, if day.month() == p.month.month() { c.text } else { c.other_month }, c.today_border)
            } else {
                (c.bg, if day.month() == p.month.month() { c.text } else { c.other_month }, hex(0, 0.))
            };
            let cell = font(div())
                .id(("calendar-day", row * 7 + col))
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(2.))
                .bg(bg)
                .text_color(text)
                .border_color(border)
                .when(selected && enabled, |d| d.font_weight(FontWeight::BOLD))
                .map(|d| if selected && enabled && c.focus.0 > 1. { d.border_2() } else { d.border_1() })
                .child(day.day().to_string());
            if enabled && !selected {
                cell.hover(|s| {
                    let s = s.bg(c.hover_bg).border_color(c.hover_border);
                    match c.hover_text {
                        Some(t) => s.text_color(t),
                        None => s,
                    }
                })
                .on_click(act(picker, move |p| p.choose(day)))
            } else {
                cell
            }
        }))
    });

    let (clear_label, today_label) = chromium_buttons(lang);
    let link = |id: &'static str, label: &'static str, enabled: bool| {
        font(div())
            .id(id)
            .absolute()
            .bottom(px(12.))
            .h(px(20.))
            .flex()
            .items_center()
            .border_1()
            .border_color(hex(0, 0.))
            .text_color(if enabled { c.link } else { c.disabled })
            .child(label)
            .when(enabled, |d| d.hover(|s| s.bg(c.hover_bg).border_color(c.hover_border)))
    };
    let today_enabled = p.enabled(today);
    let calendar = div()
        .absolute()
        .top_0()
        .left_0()
        .w(px(CHROMIUM_CALENDAR_WIDTH))
        .h(px(CHROMIUM_HEIGHT))
        .p(px(10.))
        .border_r_1()
        .border_color(c.divider)
        .child(header)
        .child(weekdays)
        .children(rows)
        .child(link("calendar-clear", clear_label, true).left(px(20.)).on_click(act(picker, |p| p.clear())))
        .child(
            link("calendar-today", today_label, today_enabled)
                .right(px(20.))
                .when(today_enabled, |d| d.on_click(act(picker, |p| p.choose_today()))),
        );

    // The hour and minute columns: three rounds each, the chosen one at the top of the middle.
    let (hour, minute) = (p.time.hour() as usize, p.time.minute() as usize);
    if !p.scrolled {
        p.scrolled = true;
        p.hours.scroll_to_top_of_item(24 + hour);
        p.minutes.scroll_to_top_of_item(60 + minute);
    }
    let column = |id: &'static str, count: usize, chosen: usize, handle: &ScrollHandle, is_hour: bool| {
        div()
            .id(id)
            .w(px(52.))
            .h(px(248.))
            .m(px(2.))
            .overflow_y_scroll()
            .track_scroll(handle)
            .children((0..count * 3).map(move |i| {
                let v = i % count;
                let selected = v == chosen;
                div()
                    .id((id, i))
                    .flex_none()
                    .w(px(52.))
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_2()
                    .rounded(px(2.))
                    .text_size(px(14.))
                    .line_height(px(32.))
                    .map(|d| {
                        if selected {
                            d.bg(c.selected_bg).text_color(c.selected_text).font_weight(FontWeight::BOLD).border_color(if c.focus.0 > 1. {
                                hex(0, 0.)
                            } else {
                                c.selected_border
                            })
                        } else {
                            d.text_color(c.text).border_color(hex(0, 0.)).hover(|s| {
                                let s = s.bg(c.hover_bg);
                                match c.hover_text {
                                    Some(t) => s.text_color(t),
                                    None => s,
                                }
                            })
                        }
                    })
                    .child(format!("{v:02}"))
                    .on_click(act(picker, move |p| {
                        if is_hour {
                            p.choose_time(Some(v as u32), None)
                        } else {
                            p.choose_time(None, Some(v as u32))
                        }
                    }))
            }))
    };
    let times = div()
        .absolute()
        .top(px(13.))
        .left(px(CHROMIUM_CALENDAR_WIDTH + 1.))
        .flex()
        .child(column("calendar-hours", 24, hour, &p.hours, true))
        .child(column("calendar-minutes", 60, minute, &p.minutes, false));

    div()
        .relative()
        .w(px(CHROMIUM_WIDTH + 2.))
        .h(px(CHROMIUM_HEIGHT + 2.))
        .border_1()
        .border_color(c.border)
        .bg(c.bg)
        .shadow(shadows(&[Shadow(0., 2., 8., 0., hex(0, 0.25), false)]))
        .child(div().relative().size_full().child(calendar).child(times))
}

// ---- GtkCalendar (WebKitGTK) ----

/// Adwaita's 11pt interface text.
const GTK_FONT: f32 = 14.67;
/// A day column: the label's 3px padding each side around the widest weekday name, and the
/// grid's 3px gap (`margin-right: 3px`).
const GTK_COLUMN: f32 = 34.;
const GTK_ROW: f32 = 27.;
/// The popover's 8px padding, the calendar's 1px border, the grid's 3px left padding.
const GTK_WIDTH: f32 = 8. * 2. + 2. + 3. + 7. * GTK_COLUMN;

/// GtkCalendar's month names (`%OB`, standalone).
fn gtk_month(lang: Lang, month: NaiveDate) -> String {
    let i = month.month0() as usize;
    match lang {
        Lang::ZhCn | Lang::ZhHant => {
            const ZH: [&str; 12] = ["一月", "二月", "三月", "四月", "五月", "六月", "七月", "八月", "九月", "十月", "十一月", "十二月"];
            ZH[i].to_owned()
        }
        Lang::Ja => format!("{}月", i + 1),
        Lang::En => MONTHS_EN[i].to_owned(),
        Lang::Fr => MONTHS_FR[i].to_owned(),
        Lang::Es => MONTHS_ES[i].to_owned(),
    }
}

/// GtkCalendar's weekday names from Sunday (`%a`).
fn gtk_weekdays(lang: Lang) -> [&'static str; 7] {
    match lang {
        Lang::ZhCn => ["日", "一", "二", "三", "四", "五", "六"],
        Lang::ZhHant | Lang::Ja => ["日", "月", "火", "水", "木", "金", "土"],
        Lang::En => ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
        Lang::Fr => ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
        Lang::Es => ["dom", "lun", "mar", "mié", "jue", "vie", "sáb"],
    }
}

/// Adwaita's `pan-start-symbolic` / `pan-end-symbolic`, 16×16.
fn chevron(back: bool, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let o = bounds.origin;
            let flip = |x: f32| if back { x } else { 16. - x };
            let points =
                [(10.5, 3.), (11.9, 4.4), (8.3, 8.), (11.9, 11.6), (10.5, 13.), (5.5, 8.)].map(|(x, y)| o + point(px(flip(x)), px(y)));
            let mut path = gpui::PathBuilder::fill();
            path.add_polygon(&points, true);
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(16.))
}

fn gtk(picker: &Rc<RefCell<Picker>>, lang: Lang) -> Div {
    let p = picker.borrow();
    let dark = p.dark;
    let (bg, fg, border) = if dark {
        (hex(0x36363a, 1.), hex(0xffffff, 1.), hex(0xffffff, 0.15))
    } else {
        (hex(0xffffff, 1.), hex(0x000006, 0.8), hex(0x000006, 0.12))
    };
    let accent = hex(0x3584e4, 1.);
    let hover = if dark { hex(0xffffff, 0.07) } else { hex(0x000006, 0.07) };
    let first = first_weekday(lang);
    let names = gtk_weekdays(lang);
    let today = p.today();
    let font = |d: Div| d.text_size(px(GTK_FONT)).line_height(px(18.));

    let button = |id: &'static str, back: bool, months: i32| {
        div()
            .id(id)
            .size(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .hover(|s| s.bg(hover))
            .child(chevron(back, fg))
            .on_click(act(picker, move |p| p.shift_month(months)))
    };
    let header = div()
        .flex()
        .items_center()
        .border_b_1()
        .border_color(border)
        .child(button("calendar-month-back", true, -1))
        .child(font(div()).flex_1().text_center().child(gtk_month(lang, p.month)))
        .child(button("calendar-month-next", false, 1))
        .child(button("calendar-year-back", true, -12))
        .child(font(div()).px(px(4.)).child(p.month.year().to_string()))
        .child(button("calendar-year-next", false, 12));

    let cell = |d: Div| d.mt(px(3.)).mr(px(3.)).w(px(GTK_COLUMN - 3.)).h(px(GTK_ROW - 3.)).flex().items_center().justify_center();
    let names_row = div().flex().pl(px(3.)).children((0..7).map(|i| cell(font(div())).child(names[((first + i) % 7) as usize])));
    let days = grid(p.month, first);
    let rows = days.chunks(7).enumerate().map(|(row, week)| {
        div().flex().pl(px(3.)).children(week.iter().enumerate().map(|(col, &day)| {
            let selected = p.selected == Some(day);
            let other = day.month() != p.month.month();
            cell(font(div()))
                .relative()
                .rounded(px(6.))
                .map(|d| {
                    if selected {
                        d.bg(accent).text_color(hex(0xffffff, 1.))
                    } else {
                        d.text_color(if other { Rgba { a: fg.a * 0.3, ..fg } } else { fg })
                    }
                })
                .when(p.keyboard && day == p.focus, |d| d.border_2().border_color(Rgba { a: 0.5, ..accent }))
                .when(day == today && !selected, |d| d.child(div().absolute().bottom_0().left_0().right_0().h(px(2.)).bg(border)))
                .child(day.day().to_string())
                .id(("calendar-day", row * 7 + col))
                .on_click(act(picker, move |p| p.choose(day)))
        }))
    });

    div()
        .w(px(GTK_WIDTH))
        .p(px(8.))
        .rounded(px(12.))
        .bg(bg)
        .text_color(fg)
        .shadow(shadows(&[
            Shadow(0., 0., 0., 1., hex(0, 0.05), false),
            Shadow(0., 1., 5., 1., hex(0, 0.09), false),
            Shadow(0., 2., 14., 3., hex(0, 0.05), false),
        ]))
        .child(div().border_1().border_color(border).child(header).child(names_row).children(rows).pb(px(3.)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap()
    }

    fn picker(style: Style, value: Option<&str>, min: &str) -> (Picker, futures::channel::mpsc::UnboundedReceiver<Option<NaiveDateTime>>) {
        let (sender, receiver) = futures::channel::mpsc::unbounded();
        (Picker::new(style, value.map(at), at(min), false, sender), receiver)
    }

    fn sent(receiver: &mut futures::channel::mpsc::UnboundedReceiver<Option<NaiveDateTime>>) -> Vec<Option<NaiveDateTime>> {
        std::iter::from_fn(|| receiver.try_next().ok().flatten()).collect()
    }

    #[test]
    fn the_grid_starts_on_the_regions_first_weekday() {
        let december = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(); // a Tuesday
        let sunday = grid(december, 0);
        assert_eq!(sunday.len(), 42);
        assert_eq!(sunday[0], NaiveDate::from_ymd_opt(2026, 11, 29).unwrap());
        let monday = grid(december, first_weekday(Lang::Fr));
        assert_eq!(monday[0], NaiveDate::from_ymd_opt(2026, 11, 30).unwrap());
        assert_eq!(chromium_title(Lang::ZhCn, december), "2026年12月");
        assert_eq!(chromium_title(Lang::En, december), "December 2026");
        assert_eq!(chromium_title(Lang::Es, december), "diciembre de 2026");
    }

    #[test]
    fn chromium_keeps_to_the_minimum_and_pushes_every_choice() {
        let (mut p, mut rx) = picker(Style::Chromium, Some("2026-12-22T10:30"), "2026-12-10T09:30");
        assert!(!p.enabled(NaiveDate::from_ymd_opt(2026, 12, 9).unwrap()));
        assert!(!p.can_go_back());
        p.choose(NaiveDate::from_ymd_opt(2026, 12, 9).unwrap());
        assert!(sent(&mut rx).is_empty(), "a day before the minimum can't be chosen");
        p.choose(NaiveDate::from_ymd_opt(2026, 12, 24).unwrap());
        assert_eq!(sent(&mut rx), vec![Some(at("2026-12-24T10:30"))]);
        // ↓: the same day next month; ↑ back again.
        p.shift_month(1);
        assert_eq!(p.value(), Some(at("2027-01-24T10:30")));
        p.shift_month(-1);
        p.shift_month(-1);
        assert_eq!(p.month, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), "not before the minimum's month");
        // Up a week from the 14th would pass the minimum: it stays.
        p.choose(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
        p.key("up");
        assert_eq!(p.selected, NaiveDate::from_ymd_opt(2026, 12, 14));
        p.key("right");
        assert_eq!(p.selected, NaiveDate::from_ymd_opt(2026, 12, 15));
        // Escape puts the opening value back and stays open; then closes.
        sent(&mut rx);
        p.key("escape");
        assert_eq!(sent(&mut rx), vec![Some(at("2026-12-22T10:30"))]);
        assert!(!p.closed);
        p.key("escape");
        assert!(p.closed);
        // A time cell keeps the day.
        let (mut p, mut rx) = picker(Style::Chromium, None, "2026-12-10T09:30");
        assert_eq!(p.value(), Some(at("2026-12-10T09:30")), "today at now while the field is empty");
        p.choose_time(Some(18), None);
        p.choose_time(None, Some(5));
        assert_eq!(sent(&mut rx), vec![Some(at("2026-12-10T18:30")), Some(at("2026-12-10T18:05"))]);
        p.clear();
        assert_eq!(sent(&mut rx), vec![None]);
        assert!(p.closed);
    }

    #[test]
    fn gtk_moves_its_focus_by_keyboard_and_has_no_limits() {
        let (mut p, mut rx) = picker(Style::Gtk, Some("2026-12-22T10:30"), "2026-12-10T09:30");
        assert!(p.enabled(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()));
        p.key("down");
        p.key("down");
        assert!(sent(&mut rx).is_empty(), "the arrows only move the focus");
        assert_eq!(p.month, NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        p.key("enter");
        assert_eq!(sent(&mut rx), vec![Some(at("2027-01-05T10:30"))]);
        p.shift_month(-12);
        assert_eq!(p.value(), Some(at("2026-01-05T10:30")));
        p.key("escape");
        assert!(p.closed);
    }
}
