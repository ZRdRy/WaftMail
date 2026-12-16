//! The snooze times offered in menus (`src/lib/snooze.ts`), with their labels and the
//! day or clock-time hints as `toLocaleDateString` writes them in each interface language.

use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, TimeZone, Timelike};

use crate::i18n::Lang;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnoozeId {
    Hour,
    Evening,
    Morning,
    Weekend,
    Monday,
}

#[derive(Clone, Debug)]
pub struct SnoozeChoice {
    pub id: SnoozeId,
    pub label: String,
    pub hint: String,
    pub until_ms: i64,
}

impl SnoozeId {
    /// Every choice, in the order `snooze_choices` offers them.
    pub const ALL: [SnoozeId; 5] = [SnoozeId::Hour, SnoozeId::Evening, SnoozeId::Morning, SnoozeId::Weekend, SnoozeId::Monday];

    /// The name `rememberSnoozeChoice` stores.
    pub fn as_str(self) -> &'static str {
        match self {
            SnoozeId::Hour => "hour",
            SnoozeId::Evening => "evening",
            SnoozeId::Morning => "morning",
            SnoozeId::Weekend => "weekend",
            SnoozeId::Monday => "monday",
        }
    }

    /// `lastSnoozeChoice`: anything else is no choice.
    pub fn parse(name: &str) -> Option<SnoozeId> {
        SnoozeId::ALL.into_iter().find(|id| id.as_str() == name)
    }

    /// The lucide icon each choice shows (`SNOOZE_ICONS`).
    pub fn icon(self) -> &'static str {
        match self {
            SnoozeId::Hour => "clock",
            SnoozeId::Evening => "sunset",
            SnoozeId::Morning => "sun",
            SnoozeId::Weekend => "calendar",
            SnoozeId::Monday => "calendar-days",
        }
    }
}

const HOUR_MS: i64 = 3_600_000;

fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now)
}

/// `d` moved by `days` and set to `hour`:00 local time.
fn at(d: DateTime<Local>, days: i64, hour: u32) -> DateTime<Local> {
    let date = d.date_naive() + Duration::days(days);
    let naive = date.and_time(NaiveTime::from_hms_opt(hour, 0, 0).unwrap());
    Local.from_local_datetime(&naive).earliest().unwrap_or(d)
}

/// Midnight on the Monday of `d`'s week.
fn week_start(d: DateTime<Local>) -> DateTime<Local> {
    at(d, -(d.weekday().num_days_from_monday() as i64), 0)
}

const WEEKDAYS: [[&str; 7]; 6] = [
    ["周一", "周二", "周三", "周四", "周五", "周六", "周日"],
    ["週一", "週二", "週三", "週四", "週五", "週六", "週日"],
    ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    ["月", "火", "水", "木", "金", "土", "日"],
    ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."],
    ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"],
];
const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_FR: [&str; 12] =
    ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
const MONTHS_ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];

fn lang_ix(lang: Lang) -> usize {
    match lang {
        Lang::ZhCn => 0,
        Lang::ZhHant => 1,
        Lang::En => 2,
        Lang::Ja => 3,
        Lang::Fr => 4,
        Lang::Es => 5,
    }
}

/// `toLocaleString(lang, { dateStyle: "medium", timeStyle: "short" })` as WebKit on macOS
/// prints it: the snoozed toast's "将于 {0} 回到收件箱". Checked against WebKit for every
/// month, every hour and each language (tests/data/intl-medium-datetime-webkit-macos.json).
/// Windows and Linux web views weren't measured; they use the same forms here.
pub fn medium_datetime(d: DateTime<Local>, lang: Lang) -> String {
    let (y, mo, day, h, mi) = (d.year(), d.month(), d.day(), d.hour(), d.minute());
    let m = mo as usize - 1;
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    match lang {
        Lang::ZhCn => format!("{y}年{mo}月{day}日 {h:02}:{mi:02}"),
        Lang::ZhHant => {
            // CLDR's day periods for Chinese.
            let period = match h {
                0..=4 => "凌晨",
                5..=7 => "清晨",
                8..=11 => "上午",
                12 => "中午",
                13..=18 => "下午",
                _ => "晚上",
            };
            format!("{y}年{mo}月{day}日 {period}{h12}:{mi:02}")
        }
        Lang::En => {
            let ampm = if h < 12 { "AM" } else { "PM" };
            format!("{} {day}, {y} at {h12}:{mi:02} {ampm}", MONTHS_EN[m])
        }
        Lang::Ja => format!("{y}/{mo:02}/{day:02} {h}:{mi:02}"),
        Lang::Fr => format!("{day} {} {y} à {h:02}:{mi:02}", MONTHS_FR[m]),
        Lang::Es => format!("{day} {} {y}, {h}:{mi:02}", MONTHS_ES[m]),
    }
}

/// `toLocaleDateString(lang, { weekday: "short", month: "short", day: "numeric" })`, as the
/// web view the app ran in formats it: WebKit on macOS uses the system's ICU data, which puts
/// a space before the Chinese weekday; Chromium (WebView2 on Windows) and WebKitGTK don't.
pub fn short_day(d: DateTime<Local>, lang: Lang) -> String {
    let wd = WEEKDAYS[lang_ix(lang)][d.weekday().num_days_from_monday() as usize];
    let (m, day) = (d.month(), d.day());
    match lang {
        Lang::ZhCn if cfg!(target_os = "macos") => format!("{m}月{day}日 {wd}"),
        Lang::ZhCn | Lang::ZhHant => format!("{m}月{day}日{wd}"),
        Lang::Ja => format!("{m}月{day}日({wd})"),
        Lang::En => format!("{wd}, {} {day}", MONTHS_EN[m as usize - 1]),
        Lang::Fr => format!("{wd} {day} {}", MONTHS_FR[m as usize - 1]),
        Lang::Es => format!("{wd}, {day} {}", MONTHS_ES[m as usize - 1]),
    }
}

/// `toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit", hourCycle: "h23" })`.
pub fn clock(d: DateTime<Local>) -> String {
    format!("{:02}:{:02}", d.hour(), d.minute())
}

/// `toLocaleString(lang, { weekday: "short", hour: "2-digit", minute: "2-digit", hourCycle: "h23" })`,
/// per web view as in [`short_day`].
fn weekday_clock(d: DateTime<Local>, lang: Lang) -> String {
    let wd = WEEKDAYS[lang_ix(lang)][d.weekday().num_days_from_monday() as usize];
    let c = clock(d);
    let macos = cfg!(target_os = "macos");
    match lang {
        Lang::ZhCn if !macos => format!("{wd}{c}"),
        Lang::Ja if !macos => format!("{c} ({wd})"),
        Lang::ZhCn | Lang::ZhHant | Lang::En | Lang::Fr | Lang::Ja => format!("{wd} {c}"),
        Lang::Es => format!("{wd}, {c}"),
    }
}

/// The five choices at `now_ms`, always in the same order.
pub fn snooze_choices(now_ms: i64, lang: Lang) -> Vec<SnoozeChoice> {
    let now = local(now_ms);
    let is_today = |d: DateTime<Local>| d.date_naive() == now.date_naive();
    let next_slot = |hour: u32| {
        let today = at(now, 0, hour);
        if today.timestamp_millis() > now_ms { today } else { at(now, 1, hour) }
    };
    let in_an_hour = local(now_ms + HOUR_MS);
    let evening = next_slot(20);
    let morning = next_slot(9);
    let mut saturday = at(week_start(now), 5, 10);
    if saturday.timestamp_millis() <= now_ms {
        saturday = at(saturday, 7, 10);
    }
    let saturday_this_week = week_start(saturday) == week_start(now);
    let monday = at(week_start(now), 7, 9);
    vec![
        SnoozeChoice {
            id: SnoozeId::Hour,
            label: lang.t("1 小时后"),
            hint: if is_today(in_an_hour) { clock(in_an_hour) } else { weekday_clock(in_an_hour, lang) },
            until_ms: in_an_hour.timestamp_millis(),
        },
        SnoozeChoice {
            id: SnoozeId::Evening,
            label: lang.t(if is_today(evening) { "今晚 20:00" } else { "明晚 20:00" }),
            hint: short_day(evening, lang),
            until_ms: evening.timestamp_millis(),
        },
        SnoozeChoice {
            id: SnoozeId::Morning,
            label: lang.t(if is_today(morning) { "今天 09:00" } else { "明天 09:00" }),
            hint: short_day(morning, lang),
            until_ms: morning.timestamp_millis(),
        },
        SnoozeChoice {
            id: SnoozeId::Weekend,
            label: lang.t(if saturday_this_week { "本周六 10:00" } else { "下周六 10:00" }),
            hint: short_day(saturday, lang),
            until_ms: saturday.timestamp_millis(),
        },
        SnoozeChoice {
            id: SnoozeId::Monday,
            label: lang.t("下周一 09:00"),
            hint: short_day(monday, lang),
            until_ms: monday.timestamp_millis(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stored names are the ones `rememberSnoozeChoice` writes; anything else is no choice.
    #[test]
    fn snooze_ids_round_trip_through_their_stored_names() {
        for id in [SnoozeId::Hour, SnoozeId::Evening, SnoozeId::Morning, SnoozeId::Weekend, SnoozeId::Monday] {
            assert_eq!(SnoozeId::parse(id.as_str()), Some(id));
        }
        assert_eq!(SnoozeId::as_str(SnoozeId::Weekend), "weekend");
        assert_eq!(SnoozeId::parse("Evening"), None);
        assert_eq!(SnoozeId::parse(""), None);
    }

    fn ms(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).single().unwrap().timestamp_millis()
    }

    /// Every weekday and month against what the web view printed. The tables were exported
    /// from WebKit on macOS and from Node (full ICU, as Chromium) with the same calls the app
    /// makes; see tests/data.
    #[test]
    fn snooze_toast_dates_match_webkit() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../tests/data/intl-medium-datetime-webkit-macos.json")).unwrap();
        let mut checked = 0;
        for case in table["cases"].as_array().unwrap() {
            let lang = Lang::parse(case["lang"].as_str().unwrap());
            let n: Vec<u32> = case["date"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32).collect();
            let d = local(ms(n[0] as i32, n[1], n[2], n[3], n[4]));
            assert_eq!(medium_datetime(d, lang), case["text"].as_str().unwrap(), "{case}");
            checked += 1;
        }
        // Every hour of the day in the languages with a 12-hour clock or no zero padding.
        for (tag, hours) in table["short_time_hours_at_07"].as_object().unwrap() {
            let lang = Lang::parse(tag);
            for (h, want) in hours.as_array().unwrap().iter().enumerate() {
                let full = medium_datetime(local(ms(2026, 12, 13, h as u32, 7)), lang);
                let want = want.as_str().unwrap();
                assert!(full.ends_with(want), "{tag} {h}: {full} should end with {want}");
                checked += 1;
            }
        }
        assert_eq!(checked, 108 + 4 * 24);
    }

    #[test]
    fn hints_match_the_web_view_in_every_language() {
        let table: serde_json::Value = serde_json::from_str(if cfg!(target_os = "macos") {
            include_str!("../tests/data/intl-webkit-macos.json")
        } else {
            include_str!("../tests/data/intl-chromium.json")
        })
        .unwrap();
        let langs = [
            ("zh-CN", Lang::ZhCn),
            ("zh-Hant", Lang::ZhHant),
            ("en", Lang::En),
            ("ja", Lang::Ja),
            ("fr", Lang::Fr),
            ("es", Lang::Es),
        ];
        let strings = |v: &serde_json::Value| -> Vec<String> {
            v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
        };
        for (tag, lang) in langs {
            let t = &table["languages"][tag];
            for (i, want) in strings(&t["short_day_week"]).iter().enumerate() {
                let d = local(ms(2026, 12, 7 + i as u32, 9, 30));
                assert_eq!(&short_day(d, lang), want, "{tag} day {i}");
                assert_eq!(&weekday_clock(d, lang), &strings(&t["weekday_clock"])[i], "{tag} clock {i}");
            }
            for (i, want) in strings(&t["short_day_months"]).iter().enumerate() {
                let d = local(ms(2026, 1 + i as u32, 15, 20, 5));
                assert_eq!(&short_day(d, lang), want, "{tag} month {i}");
            }
            assert_eq!(clock(local(ms(2026, 12, 7, 9, 30))), t["clock"].as_str().unwrap());
        }
    }

    #[test]
    fn choices_on_a_thursday_morning() {
        let now = ms(2026, 12, 10, 9, 30);
        let c = snooze_choices(now, Lang::ZhCn);
        assert_eq!(c[0].hint, "10:30");
        assert_eq!(c[1].label, "今晚 20:00");
        assert_eq!(c[2].label, "明天 09:00");
        assert_eq!(c[2].until_ms, ms(2026, 12, 11, 9, 0));
        assert_eq!(c[3].label, "本周六 10:00");
        assert_eq!(c[3].until_ms, ms(2026, 12, 12, 10, 0));
        assert_eq!(c[4].until_ms, ms(2026, 12, 14, 9, 0));
    }

    #[test]
    fn late_evening_and_weekend() {
        let c = snooze_choices(ms(2026, 12, 12, 21, 0), Lang::ZhCn); // Saturday 21:00
        assert_eq!(c[1].label, "明晚 20:00");
        assert_eq!(c[3].label, "下周六 10:00");
        assert_eq!(c[3].until_ms, ms(2026, 12, 19, 10, 0));
    }
}
