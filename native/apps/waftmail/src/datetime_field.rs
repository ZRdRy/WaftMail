//! The date and time field WebKit draws for `<input type="datetime-local">` on macOS (the
//! custom snooze time, `CustomSnoozeDialog.tsx`): the date and time in the order and with the
//! separators of the Mac's region (`NSDateFormatter` short date and short time, whatever the
//! page's language: "2026/12/10 10:30" on a Chinese Mac, "12/10/2026, 10:30 AM" on an
//! American one), every number a field of its own, zero-padded to its range's digits (four
//! for the year, two for the rest), with an AM/PM field where the region uses a 12-hour clock.
//!
//! One field at a time has the focus. Digits type into it and move on once no further digit
//! could fit; the arrow keys up and down step it round its range; left, right and Tab move
//! between fields; Backspace empties it. An empty field shows the current date or time in
//! grey, and the whole value is then empty, as is a date that doesn't exist (February 30).

use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Year,
    Month,
    Day,
    /// 0–23.
    Hour24,
    /// 1–12, with a [`Kind::Period`] field.
    Hour12,
    Minute,
    /// AM (0) or PM (1).
    Period,
}

impl Kind {
    fn range(self) -> (i32, i32) {
        match self {
            Kind::Year => (1, 275_760),
            Kind::Month => (1, 12),
            Kind::Day => (1, 31),
            Kind::Hour24 => (0, 23),
            Kind::Hour12 => (1, 12),
            Kind::Minute => (0, 59),
            Kind::Period => (0, 1),
        }
    }

    /// How many digits a value is shown with, and how many can be typed before moving on.
    fn digits(self) -> usize {
        match self {
            Kind::Year => 4,
            Kind::Period => 0,
            _ => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Field(Kind),
    Text(String),
}

/// The fields and separators of a region's date and time, and its AM and PM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub parts: Vec<Part>,
    pub am: String,
    pub pm: String,
}

impl Format {
    /// An ICU date pattern ("y/M/d HH:mm", "M/d/yy, h:mm a"): letters are fields, text in
    /// single quotes and everything else is shown as it is. Any year is a full year field
    /// (a two-digit year can't be edited); day periods (`a`, `b`, `B`) are the AM/PM field.
    pub fn parse(pattern: &str, am: &str, pm: &str) -> Format {
        let mut parts: Vec<Part> = Vec::new();
        let mut text = String::new();
        let chars: Vec<char> = pattern.chars().collect();
        let mut i = 0;
        let flush = |text: &mut String, parts: &mut Vec<Part>| {
            if !text.is_empty() {
                parts.push(Part::Text(std::mem::take(text)));
            }
        };
        while i < chars.len() {
            let c = chars[i];
            if c == '\'' {
                // 'quoted' text; '' is a quote.
                if chars.get(i + 1) == Some(&'\'') {
                    text.push('\'');
                    i += 2;
                    continue;
                }
                i += 1;
                while i < chars.len() {
                    if chars[i] == '\'' {
                        if chars.get(i + 1) == Some(&'\'') {
                            text.push('\'');
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    text.push(chars[i]);
                    i += 1;
                }
                i += 1;
                continue;
            }
            if c.is_ascii_alphabetic() {
                let start = i;
                while i < chars.len() && chars[i] == c {
                    i += 1;
                }
                let kind = match c {
                    'y' | 'Y' | 'u' => Some(Kind::Year),
                    'M' | 'L' if i - start <= 2 => Some(Kind::Month),
                    'd' => Some(Kind::Day),
                    'H' | 'k' => Some(Kind::Hour24),
                    'h' | 'K' => Some(Kind::Hour12),
                    'm' => Some(Kind::Minute),
                    'a' | 'b' | 'B' => Some(Kind::Period),
                    _ => None,
                };
                if let Some(kind) = kind {
                    flush(&mut text, &mut parts);
                    parts.push(Part::Field(kind));
                }
                continue;
            }
            text.push(c);
            i += 1;
        }
        flush(&mut text, &mut parts);
        // Text before the first field or after the last one isn't shown.
        while matches!(parts.first(), Some(Part::Text(_))) {
            parts.remove(0);
        }
        while matches!(parts.last(), Some(Part::Text(_))) {
            parts.pop();
        }
        Format { parts, am: am.to_owned(), pm: pm.to_owned() }
    }

    /// The Mac's region, as WebKit reads it for the field.
    #[cfg(target_os = "macos")]
    pub fn system() -> Format {
        use core_foundation::base::TCFType;
        use core_foundation::string::CFString;
        use core_foundation_sys::date_formatter::*;
        use core_foundation_sys::locale::CFLocaleCopyCurrent;
        // SAFETY: Core Foundation calls on objects created here; the formatter and locale are
        // released by wrapping them, the format string is borrowed (Get rule) and copied.
        unsafe {
            let locale = CFLocaleCopyCurrent();
            let formatter = CFDateFormatterCreate(std::ptr::null(), locale, kCFDateFormatterShortStyle, kCFDateFormatterShortStyle);
            let pattern = CFString::wrap_under_get_rule(CFDateFormatterGetFormat(formatter)).to_string();
            let symbol = |key| {
                let value = CFDateFormatterCopyProperty(formatter, key);
                if value.is_null() {
                    String::new()
                } else {
                    CFString::wrap_under_create_rule(value as _).to_string()
                }
            };
            let (am, pm) = (symbol(kCFDateFormatterAMSymbol), symbol(kCFDateFormatterPMSymbol));
            core_foundation_sys::base::CFRelease(formatter as _);
            core_foundation_sys::base::CFRelease(locale as _);
            Format::parse(&pattern, if am.is_empty() { "AM" } else { &am }, if pm.is_empty() { "PM" } else { &pm })
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn system() -> Format {
        Format::parse("y/MM/dd HH:mm", "AM", "PM")
    }

    fn fields(&self) -> impl Iterator<Item = (usize, Kind)> + '_ {
        self.parts.iter().enumerate().filter_map(|(i, p)| match p {
            Part::Field(k) => Some((i, *k)),
            Part::Text(_) => None,
        })
    }
}

/// A pause longer than this between digits starts the field's number again.
const TYPE_AHEAD: Duration = Duration::from_secs(1);

/// The field's state: a value (or nothing) per field, the focused field and what was typed.
#[derive(Clone, Debug)]
pub struct DateTimeField {
    pub format: Format,
    /// One per part; `None` for separators and empty fields.
    values: Vec<Option<i32>>,
    /// The focused part (always a field).
    pub focused: usize,
    typed: String,
    last_digit: Option<Instant>,
}

impl DateTimeField {
    pub fn new(format: Format, value: NaiveDateTime) -> DateTimeField {
        let values = format.parts.iter().map(|p| if let Part::Field(k) = p { Some(read(*k, value)) } else { None }).collect();
        let focused = format.fields().next().map_or(0, |(i, _)| i);
        DateTimeField { format, values, focused, typed: String::new(), last_digit: None }
    }

    /// The value, when every field is filled and the date exists.
    pub fn value(&self) -> Option<NaiveDateTime> {
        let (mut year, mut month, mut day, mut hour, mut minute, mut h12, mut pm) = (None, None, None, None, None, None, None);
        for (i, kind) in self.format.fields() {
            let v = self.values[i]?;
            match kind {
                Kind::Year => year = Some(v),
                Kind::Month => month = Some(v as u32),
                Kind::Day => day = Some(v as u32),
                Kind::Hour24 => hour = Some(v as u32),
                Kind::Hour12 => h12 = Some(v as u32),
                Kind::Minute => minute = Some(v as u32),
                Kind::Period => pm = Some(v == 1),
            }
        }
        let hour = match (hour, h12) {
            (Some(h), _) => h,
            (None, Some(h)) => h % 12 + if pm.unwrap_or(false) { 12 } else { 0 },
            (None, None) => 0,
        };
        NaiveDate::from_ymd_opt(year?, month?, day?)?.and_hms_opt(hour, minute.unwrap_or(0), 0)
    }

    /// What a part shows, and whether it is the grey placeholder of an empty field (the
    /// value `now` has there).
    pub fn display(&self, part: usize, now: NaiveDateTime) -> (String, bool) {
        match &self.format.parts[part] {
            Part::Text(t) => (t.clone(), false),
            Part::Field(kind) => match self.values[part] {
                Some(v) => (self.show(*kind, v), false),
                None => (self.show(*kind, read(*kind, now)), true),
            },
        }
    }

    fn show(&self, kind: Kind, v: i32) -> String {
        match kind {
            Kind::Period => if v == 1 { self.format.pm.clone() } else { self.format.am.clone() },
            _ => format!("{v:0width$}", width = kind.digits()),
        }
    }

    pub fn is_field(&self, part: usize) -> bool {
        matches!(self.format.parts.get(part), Some(Part::Field(_)))
    }

    fn kind(&self) -> Option<Kind> {
        match self.format.parts.get(self.focused) {
            Some(Part::Field(k)) => Some(*k),
            _ => None,
        }
    }

    /// A click on a field.
    pub fn focus(&mut self, part: usize) {
        if self.is_field(part) && part != self.focused {
            self.focused = part;
            self.typed.clear();
        }
    }

    pub fn focus_first(&mut self) {
        let first = self.format.fields().next();
        if let Some((i, _)) = first {
            self.focus(i);
        }
    }

    pub fn focus_last(&mut self) {
        let last = self.format.fields().last();
        if let Some((i, _)) = last {
            self.focus(i);
        }
    }

    /// The next (or previous) field; false at the end, where Tab leaves the control.
    pub fn move_focus(&mut self, forward: bool) -> bool {
        let fields: Vec<usize> = self.format.fields().map(|(i, _)| i).collect();
        let Some(at) = fields.iter().position(|&i| i == self.focused) else { return false };
        let next = if forward { fields.get(at + 1) } else { at.checked_sub(1).and_then(|p| fields.get(p)) };
        match next {
            Some(&i) => {
                self.focus(i);
                true
            }
            None => false,
        }
    }

    /// A digit typed into the focused field, `at` the time of the key press.
    pub fn type_digit(&mut self, digit: u32, at: Instant) {
        let Some(kind) = self.kind() else { return };
        if kind == Kind::Period {
            return;
        }
        if self.last_digit.is_some_and(|t| at.duration_since(t) > TYPE_AHEAD) {
            self.typed.clear();
        }
        self.last_digit = Some(at);
        let width = kind.digits();
        if self.typed.len() >= width {
            // Typing on keeps the last digits, as in a fixed-width counter.
            self.typed.remove(0);
        }
        self.typed.push(char::from_digit(digit, 10).unwrap_or('0'));
        let typed: i32 = self.typed.parse().unwrap_or(0);
        let (min, max) = kind.range();
        // Until it reaches the range's minimum (a month's first 0) the field stays empty.
        self.values[self.focused] = (typed >= min && typed <= max).then_some(typed);
        // On to the next field once no further digit could fit.
        if self.typed.len() >= width || typed * 10 > max.min(if kind == Kind::Year { 9999 } else { max }) {
            self.typed.clear();
            self.move_focus(true);
        }
    }

    /// A for AM, P for PM, in the AM/PM field (the first letter of either symbol).
    pub fn type_letter(&mut self, letter: char) -> bool {
        if self.kind() != Some(Kind::Period) {
            return false;
        }
        let first = |s: &str| s.chars().next().map(|c| c.to_lowercase().collect::<String>());
        let typed = Some(letter.to_lowercase().collect::<String>());
        let v = if first(&self.format.am) == typed {
            0
        } else if first(&self.format.pm) == typed {
            1
        } else {
            return false;
        };
        self.values[self.focused] = Some(v);
        self.move_focus(true);
        true
    }

    /// Up (+1) or down (−1), round the range; an empty field starts at its minimum going up
    /// and its maximum going down.
    pub fn step(&mut self, delta: i32) {
        let Some(kind) = self.kind() else { return };
        self.typed.clear();
        let (min, max) = kind.range();
        let v = match self.values[self.focused] {
            None if delta > 0 => min,
            None => max,
            Some(v) => {
                let span = max - min + 1;
                (v - min + delta).rem_euclid(span) + min
            }
        };
        self.values[self.focused] = Some(v);
    }

    /// The whole value at once (a day chosen in the calendar, datetime_popover.rs): every
    /// field filled.
    pub fn set_value(&mut self, value: NaiveDateTime) {
        let DateTimeField { format, values, typed, .. } = self;
        for (i, part) in format.parts.iter().enumerate() {
            if let Part::Field(kind) = part {
                values[i] = Some(read(*kind, value));
            }
        }
        typed.clear();
    }

    /// Backspace or Delete: the field is emptied.
    pub fn clear(&mut self) {
        self.typed.clear();
        if self.is_field(self.focused) {
            self.values[self.focused] = None;
        }
    }
}

fn read(kind: Kind, v: NaiveDateTime) -> i32 {
    match kind {
        Kind::Year => v.year(),
        Kind::Month => v.month() as i32,
        Kind::Day => v.day() as i32,
        Kind::Hour24 => v.hour() as i32,
        Kind::Hour12 => {
            let h = v.hour() % 12;
            if h == 0 { 12 } else { h as i32 }
        }
        Kind::Minute => v.minute() as i32,
        Kind::Period => (v.hour() >= 12) as i32,
    }
}

/// `localMinute`: the value an hour from `now`, to the minute.
pub fn an_hour_from(now: NaiveDateTime) -> NaiveDateTime {
    let later = now + chrono::Duration::hours(1);
    later.with_second(0).and_then(|v| v.with_nanosecond(0)).unwrap_or(later)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn shown(f: &DateTimeField) -> String {
        let now = at("2026-12-13 12:30");
        (0..f.format.parts.len()).map(|i| f.display(i, now).0).collect()
    }

    #[test]
    fn region_patterns_become_fields_in_their_order() {
        let zh = Format::parse("y/M/d HH:mm", "上午", "下午");
        assert_eq!(shown(&DateTimeField::new(zh.clone(), at("2027-03-05 21:05"))), "2027/03/05 21:05");
        assert_eq!(shown(&DateTimeField::new(zh, at("2026-12-10 10:30"))), "2026/12/10 10:30");
        let us = Format::parse("M/d/yy, h:mm a", "AM", "PM");
        assert_eq!(shown(&DateTimeField::new(us.clone(), at("2027-03-05 21:05"))), "03/05/2027, 09:05 PM");
        assert_eq!(shown(&DateTimeField::new(us, at("2027-03-05 00:15"))), "03/05/2027, 12:15 AM");
        let de = Format::parse("dd.MM.yy, HH:mm", "AM", "PM");
        assert_eq!(shown(&DateTimeField::new(de, at("2027-03-05 21:05"))), "05.03.2027, 21:05");
        let ko = Format::parse("y. M. d. a h:mm", "오전", "오후");
        assert_eq!(shown(&DateTimeField::new(ko, at("2027-03-05 21:05"))), "2027. 03. 05. 오후 09:05");
        let quoted = Format::parse("d 'de' MMMM", "AM", "PM");
        assert_eq!(quoted.parts, vec![Part::Field(Kind::Day)]);
    }

    #[test]
    fn the_value_reads_back_through_twelve_hour_fields() {
        let us = Format::parse("M/d/yy, h:mm a", "AM", "PM");
        for v in ["2027-03-05 00:15", "2027-03-05 12:00", "2027-03-05 21:05", "2026-12-31 23:59"] {
            assert_eq!(DateTimeField::new(us.clone(), at(v)).value(), Some(at(v)), "{v}");
        }
    }

    #[test]
    fn digits_fill_a_field_then_move_on() {
        let zh = Format::parse("y/M/d HH:mm", "上午", "下午");
        let mut f = DateTimeField::new(zh, at("2026-12-10 10:30"));
        let t = Instant::now();
        for d in [2, 0, 2, 7] {
            f.type_digit(d, t);
        }
        // Month: 3 can't take another digit, so it moves on at once.
        f.type_digit(3, t);
        // Day: 0 is below the range and waits; 5 completes it.
        f.type_digit(0, t);
        assert_eq!(f.value(), None, "a day of 0 leaves the field empty");
        f.type_digit(5, t);
        f.type_digit(2, t);
        f.type_digit(1, t);
        f.type_digit(0, t);
        f.type_digit(5, t);
        assert_eq!(f.value(), Some(at("2027-03-05 21:05")));
        assert_eq!(shown(&f), "2027/03/05 21:05");
    }

    #[test]
    fn a_pause_starts_the_number_again() {
        let zh = Format::parse("y/M/d HH:mm", "上午", "下午");
        let mut f = DateTimeField::new(zh, at("2026-12-10 10:30"));
        f.focus(2); // month
        let t = Instant::now();
        f.type_digit(1, t);
        assert_eq!(f.focused, 2, "1 may take another digit");
        f.type_digit(1, t + Duration::from_millis(1500));
        assert_eq!(shown(&f), "2026/01/10 10:30");
        f.type_digit(2, t + Duration::from_millis(1700));
        assert_eq!(shown(&f), "2026/12/10 10:30");
        assert_eq!(f.focused, 4, "moved on to the day");
    }

    #[test]
    fn arrows_step_round_the_range_and_backspace_empties() {
        let zh = Format::parse("y/M/d HH:mm", "上午", "下午");
        let mut f = DateTimeField::new(zh, at("2026-12-10 23:59"));
        f.focus(2);
        f.step(1);
        assert_eq!(shown(&f), "2026/01/10 23:59");
        f.step(-1);
        f.step(-1);
        assert_eq!(shown(&f), "2026/11/10 23:59");
        f.focus(8); // minute
        f.step(1);
        assert_eq!(shown(&f), "2026/11/10 23:00");
        f.clear();
        assert_eq!(f.value(), None);
        assert_eq!(f.display(8, at("2026-12-13 12:30")), ("30".to_owned(), true));
        f.step(-1);
        assert_eq!(shown(&f), "2026/11/10 23:59");
    }

    #[test]
    fn a_date_that_does_not_exist_has_no_value() {
        let zh = Format::parse("y/M/d HH:mm", "上午", "下午");
        let mut f = DateTimeField::new(zh, at("2027-02-28 10:30"));
        f.focus(4);
        let t = Instant::now();
        f.type_digit(3, t);
        f.type_digit(0, t);
        assert_eq!(shown(&f), "2027/02/30 10:30");
        assert_eq!(f.value(), None);
    }

    #[test]
    fn tab_moves_through_the_fields_and_leaves_at_the_ends() {
        let us = Format::parse("M/d/yy, h:mm a", "AM", "PM");
        let mut f = DateTimeField::new(us, at("2027-03-05 09:05"));
        let mut visited = vec![f.focused];
        while f.move_focus(true) {
            visited.push(f.focused);
        }
        assert_eq!(visited.len(), 6);
        assert!(f.type_letter('p'));
        assert_eq!(f.value(), Some(at("2027-03-05 21:05")));
        f.focus_first();
        assert!(!f.move_focus(false));
    }

    #[test]
    fn a_chosen_date_fills_every_field() {
        let us = Format::parse("M/d/yy, h:mm a", "AM", "PM");
        let mut f = DateTimeField::new(us, at("2026-12-14 09:05"));
        f.focus(2);
        f.clear();
        assert_eq!(f.value(), None);
        f.set_value(at("2026-12-22 21:05"));
        assert_eq!(f.value(), Some(at("2026-12-22 21:05")));
        assert_eq!(f.focused, 2, "the focus stays where it was");
    }

    #[test]
    fn an_hour_from_now_to_the_minute() {
        let now = NaiveDateTime::parse_from_str("2026-12-10 09:30:42", "%Y-%m-%d %H:%M:%S").unwrap();
        assert_eq!(an_hour_from(now), at("2026-12-10 10:30"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_format_has_a_date_and_a_time() {
        let f = Format::system();
        let kinds: Vec<Kind> = f.fields().map(|(_, k)| k).collect();
        for k in [Kind::Year, Kind::Month, Kind::Day, Kind::Minute] {
            assert!(kinds.contains(&k), "{k:?} in {:?}", f.parts);
        }
    }
}
