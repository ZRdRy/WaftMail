//! The dates the WebDAV card shows, as WebKit on macOS formats them for the app (checked for
//! every month, a day's hours and each language against tests/data/intl-webdav-webkit-macos.json,
//! made with JavaScriptCore's `Intl`):
//!
//! - [`short`]: `Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "short" })`, the
//!   last sync (`{0} 个邮箱 · 同步于 {1}`);
//! - [`medium_date`]: `{ dateStyle: "medium" }`, a certificate's 有效期至;
//! - [`full`]: `new Date(ms).toLocaleString(locale)`, the credential backup's 备份于 {0}.

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike, Utc};

use crate::i18n::Lang;

const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_FR: [&str; 12] =
    ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
const MONTHS_ES: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];

fn local(ms: i64) -> DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now)
}

/// CLDR's day periods for Traditional Chinese, as ICU prints them before a 12-hour time.
fn zh_hant_period(hour: u32) -> &'static str {
    match hour {
        0..=4 => "凌晨",
        5..=7 => "清晨",
        8..=11 => "上午",
        12 => "中午",
        13..=18 => "下午",
        _ => "晚上",
    }
}

fn h12(hour: u32) -> u32 {
    if hour % 12 == 0 { 12 } else { hour % 12 }
}

fn ampm(hour: u32) -> &'static str {
    if hour < 12 { "AM" } else { "PM" }
}

pub fn short(ms: i64, lang: Lang) -> String {
    short_at(local(ms), lang)
}

pub fn medium_date(ms: i64, lang: Lang) -> String {
    medium_date_at(local(ms), lang)
}

/// The date in UTC, as [`medium_date`]: for a day that is the same everywhere.
pub fn utc_day(ms: i64, lang: Lang) -> String {
    medium_date_at(Utc.timestamp_millis_opt(ms).single().unwrap_or_else(Utc::now), lang)
}

pub fn full(ms: i64, lang: Lang) -> String {
    full_at(local(ms), lang)
}

fn short_at<T: TimeZone>(d: DateTime<T>, lang: Lang) -> String {
    let (y, mo, day, h, mi) = (d.year(), d.month(), d.day(), d.hour(), d.minute());
    let yy = y.rem_euclid(100);
    match lang {
        Lang::ZhCn => format!("{y}/{mo}/{day} {h:02}:{mi:02}"),
        Lang::ZhHant => format!("{y}/{mo}/{day} {}{}:{mi:02}", zh_hant_period(h), h12(h)),
        Lang::En => format!("{mo}/{day}/{yy:02}, {}:{mi:02} {}", h12(h), ampm(h)),
        Lang::Ja => format!("{y}/{mo:02}/{day:02} {h}:{mi:02}"),
        Lang::Fr => format!("{day:02}/{mo:02}/{y} {h:02}:{mi:02}"),
        Lang::Es => format!("{day}/{mo}/{yy:02}, {h}:{mi:02}"),
    }
}

fn medium_date_at<T: TimeZone>(d: DateTime<T>, lang: Lang) -> String {
    let (y, mo, day) = (d.year(), d.month(), d.day());
    let m = mo as usize - 1;
    match lang {
        Lang::ZhCn | Lang::ZhHant => format!("{y}年{mo}月{day}日"),
        Lang::En => format!("{} {day}, {y}", MONTHS_EN[m]),
        Lang::Ja => format!("{y}/{mo:02}/{day:02}"),
        Lang::Fr => format!("{day} {} {y}", MONTHS_FR[m]),
        Lang::Es => format!("{day} {} {y}", MONTHS_ES[m]),
    }
}

fn full_at<T: TimeZone>(d: DateTime<T>, lang: Lang) -> String {
    let (y, mo, day, h, mi, s) = (d.year(), d.month(), d.day(), d.hour(), d.minute(), d.second());
    match lang {
        Lang::ZhCn => format!("{y}/{mo}/{day} {h:02}:{mi:02}:{s:02}"),
        Lang::ZhHant => format!("{y}/{mo}/{day} {}{}:{mi:02}:{s:02}", zh_hant_period(h), h12(h)),
        Lang::En => format!("{mo}/{day}/{y}, {}:{mi:02}:{s:02} {}", h12(h), ampm(h)),
        Lang::Ja => format!("{y}/{mo}/{day} {h}:{mi:02}:{s:02}"),
        Lang::Fr => format!("{day:02}/{mo:02}/{y} {h:02}:{mi:02}:{s:02}"),
        Lang::Es => format!("{day}/{mo}/{y}, {h}:{mi:02}:{s:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_as_webkit_prints_them() {
        let data: serde_json::Value =
            serde_json::from_str(include_str!("../../../../tests/data/intl-webdav-webkit-macos.json")).unwrap();
        let cases = data["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 150);
        for case in cases {
            let lang = Lang::parse(case["lang"].as_str().unwrap());
            let p: Vec<u32> = case["date"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32).collect();
            let at = chrono::Utc.with_ymd_and_hms(p[0] as i32, p[1], p[2], p[3], p[4], p[5]).unwrap();
            assert_eq!(short_at(at, lang), case["short"].as_str().unwrap(), "{case}");
            assert_eq!(medium_date_at(at, lang), case["medium"].as_str().unwrap(), "{case}");
            assert_eq!(full_at(at, lang), case["full"].as_str().unwrap(), "{case}");
        }
    }
}
