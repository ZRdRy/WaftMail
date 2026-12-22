//! What a new-mail notification says with 显示新邮件详情 on. The desktop app only ever says that
//! there is new mail; this is the native app's own.
//!
//! Every part comes from a stranger's letter, so each is put on one line of limited length,
//! without control characters or the marks that reorder text.

use crate::db::NewInboxLetter;
use crate::events::NewMailDetails;

/// `value` on one line of at most `limit` characters.
fn one_line(value: &str, limit: usize) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{00ad}' | '\u{034f}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let text: String = value.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        return text;
    }
    let short: String = text.chars().take(limit - 1).collect();
    format!("{}…", short.trim_end())
}

/// With one mailbox: the sender, then the subject and the first words. With several, the
/// mailbox comes first and the sender moves to the subject's line. `(3)` in front when there
/// is more new mail than the letter described.
pub(super) fn words(language: &str, count: usize, letter: &NewInboxLetter) -> NewMailDetails {
    let (no_sender, no_subject, colon) = match language {
        "en" => ("Unknown sender", "(No subject)", ": "),
        "fr" => ("Expéditeur inconnu", "(Sans objet)", " : "),
        "es" => ("Remitente desconocido", "(Sin asunto)", ": "),
        "ja" => ("差出人不明", "（件名なし）", "："),
        "zh-Hant" => ("未知寄件者", "（無主旨）", "："),
        _ => ("未知发件人", "（无主题）", "："),
    };
    let or = |value: String, instead: &str| if value.is_empty() { instead.to_owned() } else { value };
    let sender = or(one_line(&letter.from.name, 40), &one_line(&letter.from.email, 60));
    let sender = or(sender, no_sender);
    let subject = or(one_line(&letter.subject, 80), no_subject);
    let snippet = one_line(&letter.snippet, 100);

    let (title, first) = if letter.several_accounts {
        let email = one_line(&letter.account_email, 60);
        let name = one_line(&letter.account_name, 24);
        let local = email.split('@').next().unwrap_or_default();
        // A mailbox nobody named carries its address, or the part before the @, as its name.
        let named = !name.is_empty() && !name.eq_ignore_ascii_case(&email) && !name.eq_ignore_ascii_case(local);
        (if named { format!("{name} · {email}") } else { email }, format!("{sender}{colon}{subject}"))
    } else {
        (sender, subject.clone())
    };
    let title = if count > 1 { format!("({count}) {title}") } else { title };
    let body = if snippet.is_empty() || snippet == subject { first } else { format!("{first}\n{snippet}") };
    NewMailDetails { title, body }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Participant;

    fn letter() -> NewInboxLetter {
        NewInboxLetter {
            thread_id: "t1".into(),
            account_name: "Work".into(),
            account_email: "alex@example.test".into(),
            several_accounts: false,
            from: Participant { name: "Sam Lee".into(), email: "sam@example.test".into() },
            subject: "Lunch on Friday".into(),
            snippet: "See you at noon".into(),
            describable: true,
        }
    }

    #[test]
    fn one_mailbox_leads_with_the_sender_and_several_with_the_mailbox() {
        let said = words("en", 1, &letter());
        assert_eq!((said.title.as_str(), said.body.as_str()), ("Sam Lee", "Lunch on Friday\nSee you at noon"));
        let several = NewInboxLetter { several_accounts: true, ..letter() };
        let said = words("zh-CN", 3, &several);
        assert_eq!((said.title.as_str(), said.body.as_str()), ("(3) Work · alex@example.test", "Sam Lee：Lunch on Friday\nSee you at noon"));
        // A mailbox named after its own address is not named twice.
        for name in ["", "ALEX@example.test", "Alex"] {
            let several = NewInboxLetter { several_accounts: true, account_name: name.into(), ..letter() };
            assert_eq!(words("en", 1, &several).title, "alex@example.test", "{name:?}");
        }
    }

    #[test]
    fn missing_repeated_and_hostile_parts_stay_readable() {
        let empty = NewInboxLetter {
            from: Participant { name: "\0\n".into(), email: "sam@example.test".into() },
            subject: "\u{202e}\u{200b}".into(),
            snippet: " \tHello\r\n\u{034f} world\0 ".into(),
            ..letter()
        };
        let said = words("en", 1, &empty);
        assert_eq!((said.title.as_str(), said.body.as_str()), ("sam@example.test", "(No subject)\nHello world"));
        let nobody = NewInboxLetter { from: Participant { name: String::new(), email: String::new() }, ..letter() };
        assert_eq!(words("fr", 1, &nobody).title, "Expéditeur inconnu");
        // The first words of a letter that only repeats its subject.
        let repeated = NewInboxLetter { snippet: "Lunch  on Friday".into(), ..letter() };
        assert_eq!(words("en", 1, &repeated).body, "Lunch on Friday");
        assert_eq!(one_line("本周会议安排", 4), "本周会…");
        assert_eq!(one_line("本周会议", 4), "本周会议");
        assert_eq!(one_line("one two three", 9), "one two…");
    }
}
