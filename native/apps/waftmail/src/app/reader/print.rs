//! 导出为 PDF / 打印 (`handlePrintOrPdf` in ThreadReader.tsx): the document the app writes into
//! its hidden iframe and prints. Only the conversation's newest message, its body sanitized
//! with remote pictures blocked (inline `cid:` pictures shown from their previews), under a
//! header with the conversation's subject, the sender, the recipients, Cc and the time.
//!
//! The native client lays this document out with the reader's renderer and writes it as a
//! PDF (crates/mail-print), which the system's print panel prints or saves.

use chrono::{Datelike, TimeZone, Timelike};
use waftmail_core::models::{MessageDetail, Participant};

use crate::i18n::Lang;

/// `useUiLanguage()`: the language tag the app gives `toLocaleString` and `<html lang>`.
pub(crate) fn locale_tag(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhCn => "zh-CN",
        Lang::ZhHant => "zh-Hant",
        Lang::En => "en",
        Lang::Ja => "ja",
        Lang::Fr => "fr",
        Lang::Es => "es",
    }
}

/// `new Date(ms).toLocaleString(locale)` as WebKit on macOS writes it (its ICU data): checked
/// against JavaScriptCore for each language, every hour of the day and dates of one and two
/// digits (see the test). Windows and Linux web views weren't measured; they use the same forms.
pub(crate) fn locale_datetime(ms: i64, lang: Lang) -> String {
    let Some(d) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    let (y, mo, day) = (d.year(), d.month(), d.day());
    let (h, mi, s) = (d.hour(), d.minute(), d.second());
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    match lang {
        Lang::ZhCn => format!("{y}/{mo}/{day} {h:02}:{mi:02}:{s:02}"),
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
            format!("{y}/{mo}/{day} {period}{h12}:{mi:02}:{s:02}")
        }
        Lang::En => format!("{mo}/{day}/{y}, {h12}:{mi:02}:{s:02} {}", if h < 12 { "AM" } else { "PM" }),
        Lang::Ja => format!("{y}/{mo}/{day} {h}:{mi:02}:{s:02}"),
        Lang::Fr => format!("{day:02}/{mo:02}/{y} {h:02}:{mi:02}:{s:02}"),
        Lang::Es => format!("{day}/{mo}/{y}, {h}:{mi:02}:{s:02}"),
    }
}

/// The print document's `escapeHtml`: `&`, `<`, `>` and `"` (not `'`).
fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `p.name ? `${p.name} <${p.email}>` : p.email`.
fn person(p: &Participant) -> String {
    if p.name.is_empty() { p.email.clone() } else { format!("{} <{}>", p.name, p.email) }
}

/// The print document's `<title>`, which also names the print job: the subject, or "Waft".
pub(crate) fn print_title(subject: &str) -> String {
    if subject.is_empty() { "Waft".to_owned() } else { subject.to_owned() }
}

/// The sanitizer moved each link's target to `data-waftmail-link` (the reader opens links
/// itself); the print document puts it back as `href` on `<a>` and `<area>`, so links look like
/// links on paper.
pub(crate) fn restore_links(html: &str) -> String {
    use std::sync::LazyLock;
    // A start tag of `a` or `area`, its attributes quoted or not.
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)<(?:a|area)(?:\s+[^\s"'>/=]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'>]+))?)*\s*/?>"#).unwrap()
    });
    static LINK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"(?i)\sdata-waftmail-link\s*=\s*("[^"]*"|'[^']*')"#).unwrap());
    static HREF: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r#"(?i)\shref\s*="#).unwrap());
    TAG.replace_all(html, |c: &regex::Captures| {
        let tag = &c[0];
        let Some(link) = LINK.captures(tag) else { return tag.to_owned() };
        if HREF.is_match(tag) {
            return tag.to_owned();
        }
        let end = tag.len() - if tag.ends_with("/>") { 2 } else { 1 };
        format!("{} href={}{}", tag[..end].trim_end(), &link[1], &tag[end..])
    })
    .into_owned()
}

/// The document `handlePrintOrPdf` writes: `subject` is the conversation's (`summary.subject`),
/// `message` the newest message, `body` its sanitized HTML.
pub(crate) fn print_document(lang: Lang, subject: &str, message: &MessageDetail, body: &str) -> String {
    let locale = locale_tag(lang);
    let join = |people: &[Participant]| people.iter().map(person).collect::<Vec<_>>().join(", ");
    let to = join(&message.to);
    let cc = join(&message.cc);
    let heading = if subject.is_empty() { lang.t("(无主题)") } else { subject.to_owned() };
    let date = locale_datetime(message.date, lang);
    let cc_line = if cc.is_empty() { String::new() } else { format!("<div>{}</div>", escape_html(&lang.tf("抄送：{0}", &[&cc]))) };
    format!(
        "<!doctype html><html lang=\"{locale}\"><head><meta charset=\"utf-8\"><meta name=\"referrer\" content=\"no-referrer\">\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: \">\
<title>{title}</title><style>
        body{{font-family:-apple-system,BlinkMacSystemFont,\"SF Pro Text\",\"PingFang SC\",sans-serif;color:#18181c;padding:28px 34px;line-height:1.6;font-size:13.5px;}}
        .hdr{{border-bottom:1px solid #e5e7eb;padding-bottom:14px;margin-bottom:20px;}}
        .subj{{font-size:18px;font-weight:600;margin:0 0 8px 0;}}
        .meta{{font-size:12px;color:#555863;line-height:1.5;}}
        img{{max-width:100%;height:auto;}}
      </style></head><body>
        <div class=\"hdr\">
          <h1 class=\"subj\">{heading}</h1>
          <div class=\"meta\">
            <div>{from}</div>
            <div>{to}</div>
            {cc_line}
            <div>{date}</div>
          </div>
        </div>
        <div>{body}</div>
      </body></html>",
        title = escape_html(&print_title(subject)),
        heading = escape_html(&heading),
        from = escape_html(&lang.tf("发件人：{0}", &[&person(&message.from)])),
        to = escape_html(&lang.tf("收件人：{0}", &[&to])),
        date = escape_html(&lang.tf("时间：{0}", &[&date])),
        body = restore_links(body),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `new Date(y, m - 1, d, h, mi, s).toLocaleString(locale)` in JavaScriptCore (macOS 27,
    /// `osascript -l JavaScript`), local time, for zh-CN, zh-Hant, en, ja, fr, es.
    const WEBKIT: [((i32, u32, u32, u32, u32, u32), [&str; 6]); 7] = [
        ((2026, 12, 10, 9, 30, 0), ["2026/12/10 09:30:00", "2026/12/10 上午9:30:00", "12/10/2026, 9:30:00 AM", "2026/12/10 9:30:00", "10/12/2026 09:30:00", "10/12/2026, 9:30:00"]),
        ((2026, 1, 5, 0, 7, 3), ["2026/1/5 00:07:03", "2026/1/5 凌晨12:07:03", "1/5/2026, 12:07:03 AM", "2026/1/5 0:07:03", "05/01/2026 00:07:03", "5/1/2026, 0:07:03"]),
        ((2026, 7, 9, 12, 0, 0), ["2026/7/9 12:00:00", "2026/7/9 中午12:00:00", "7/9/2026, 12:00:00 PM", "2026/7/9 12:00:00", "09/07/2026 12:00:00", "9/7/2026, 12:00:00"]),
        ((2026, 7, 9, 13, 4, 5), ["2026/7/9 13:04:05", "2026/7/9 下午1:04:05", "7/9/2026, 1:04:05 PM", "2026/7/9 13:04:05", "09/07/2026 13:04:05", "9/7/2026, 13:04:05"]),
        ((2025, 3, 31, 23, 59, 59), ["2025/3/31 23:59:59", "2025/3/31 晚上11:59:59", "3/31/2025, 11:59:59 PM", "2025/3/31 23:59:59", "31/03/2025 23:59:59", "31/3/2025, 23:59:59"]),
        ((2026, 10, 1, 6, 15, 9), ["2026/10/1 06:15:09", "2026/10/1 清晨6:15:09", "10/1/2026, 6:15:09 AM", "2026/10/1 6:15:09", "01/10/2026 06:15:09", "1/10/2026, 6:15:09"]),
        ((2026, 4, 20, 19, 45, 30), ["2026/4/20 19:45:30", "2026/4/20 晚上7:45:30", "4/20/2026, 7:45:30 PM", "2026/4/20 19:45:30", "20/04/2026 19:45:30", "20/4/2026, 19:45:30"]),
    ];
    const LANGS: [Lang; 6] = [Lang::ZhCn, Lang::ZhHant, Lang::En, Lang::Ja, Lang::Fr, Lang::Es];

    fn local_ms(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
        chrono::Local.with_ymd_and_hms(y, mo, d, h, mi, s).single().unwrap().timestamp_millis()
    }

    #[test]
    fn times_read_as_webkit_writes_them() {
        for ((y, mo, d, h, mi, s), expected) in WEBKIT {
            for (lang, want) in LANGS.iter().zip(expected) {
                assert_eq!(locale_datetime(local_ms(y, mo, d, h, mi, s), *lang), want, "{lang:?} {y}-{mo}-{d} {h}:{mi}:{s}");
            }
        }
        // Traditional Chinese names each part of the day (JavaScriptCore, every hour of 2026-07-09).
        let periods = ["凌晨", "凌晨", "凌晨", "凌晨", "凌晨", "清晨", "清晨", "清晨", "上午", "上午", "上午", "上午", "中午", "下午", "下午", "下午", "下午", "下午", "下午", "晚上", "晚上", "晚上", "晚上", "晚上"];
        for (h, period) in periods.iter().enumerate() {
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            assert_eq!(locale_datetime(local_ms(2026, 7, 9, h as u32, 30, 0), Lang::ZhHant), format!("2026/7/9 {period}{h12}:30:00"));
        }
    }

    #[test]
    fn links_get_their_targets_back() {
        assert_eq!(
            restore_links(r#"<p>See <a data-waftmail-link="https://example.test/a?b=1&amp;c=2" style="color:red">this</a>.</p>"#),
            r#"<p>See <a data-waftmail-link="https://example.test/a?b=1&amp;c=2" style="color:red" href="https://example.test/a?b=1&amp;c=2">this</a>.</p>"#
        );
        assert_eq!(
            restore_links(r#"<map><area shape="rect" data-waftmail-link="mailto:a@example.test"/></map>"#),
            r#"<map><area shape="rect" data-waftmail-link="mailto:a@example.test" href="mailto:a@example.test"/></map>"#
        );
        // An attribute value with ">" in it, a link without a target, and other tags stay.
        assert_eq!(
            restore_links(r#"<a title="a > b" data-waftmail-link="https://x.test/">x</a><a name="top">t</a><abbr data-waftmail-link="y">z</abbr>"#),
            r#"<a title="a > b" data-waftmail-link="https://x.test/" href="https://x.test/">x</a><a name="top">t</a><abbr data-waftmail-link="y">z</abbr>"#
        );
    }

    #[test]
    fn the_document_is_the_apps() {
        let message = MessageDetail {
            id: "m".into(),
            thread_id: "t".into(),
            account_id: "a".into(),
            remote_uid: None,
            rfc_message_id: String::new(),
            subject: String::new(),
            snippet: String::new(),
            from: Participant { name: "Lumen <Billing>".into(), email: "billing@lumen.example".into() },
            reply_to: None,
            security_analysis: None,
            to: vec![
                Participant { name: "Alex".into(), email: "alex@example.test".into() },
                Participant { name: String::new(), email: "team@example.test".into() },
            ],
            cc: Vec::new(),
            bcc: Vec::new(),
            date: local_ms(2026, 12, 10, 9, 30, 0),
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_sent: false,
            is_draft: false,
            is_spam: false,
            body_version: Some(1),
            html_body: String::new(),
            text_body: String::new(),
            tracker_count: 0,
            tracker_vendors: Vec::new(),
            otp_code: None,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            attachments: Vec::new(),
            local_state: None,
        };
        let doc = print_document(Lang::ZhCn, "Plan & \"billing\"", &message, "<p>Hi</p>");
        assert!(doc.starts_with("<!doctype html><html lang=\"zh-CN\">"));
        assert!(doc.contains("<title>Plan &amp; &quot;billing&quot;</title>"));
        assert!(doc.contains("<h1 class=\"subj\">Plan &amp; &quot;billing&quot;</h1>"));
        assert!(doc.contains("<div>发件人：Lumen &lt;Billing&gt; &lt;billing@lumen.example&gt;</div>"));
        assert!(doc.contains("<div>收件人：Alex &lt;alex@example.test&gt;, team@example.test</div>"));
        assert!(!doc.contains("抄送"), "no Cc line without Cc");
        assert!(doc.contains("<div>时间：2026/12/10 09:30:00</div>"));
        assert!(doc.contains("<div><p>Hi</p></div>"));
        // No subject: "(无主题)" in the heading and "Waft" in the title; Cc in English.
        let mut with_cc = message.clone();
        with_cc.cc = vec![Participant { name: String::new(), email: "cc@example.test".into() }];
        let doc = print_document(Lang::En, "", &with_cc, "");
        assert!(doc.contains("<title>Waft</title>"));
        assert!(doc.contains(&format!("<h1 class=\"subj\">{}</h1>", Lang::En.t("(无主题)"))));
        assert!(doc.contains(&format!("<div>{}</div>", Lang::En.tf("抄送：{0}", &["cc@example.test"]))));
        assert!(doc.contains("12/10/2026, 9:30:00 AM"));
    }
}
