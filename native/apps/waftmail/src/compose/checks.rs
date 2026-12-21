//! Recipient entry and the checks before sending: `src/lib/recipientAddresses.ts` and
//! `src/lib/sendChecks.ts`.

use serde::{Deserialize, Serialize};

use super::purify::{is_js_space, js_to_lower, js_trim};

/// `withPendingAddresses`: what is still typed in a recipient field joins its chips.
pub fn with_pending_addresses(list: &[String], input: &str) -> Vec<String> {
    if js_trim(input).is_empty() {
        return list.to_vec();
    }
    let mut result = list.to_vec();
    let mut seen: std::collections::HashSet<String> = list.iter().map(|a| js_to_lower(a)).collect();
    for part in split_addresses(input) {
        if seen.insert(js_to_lower(part)) {
            result.push(part.to_owned());
        }
    }
    result
}

/// `input.split(/[,;，；\s]+/).filter(Boolean)`.
pub fn split_addresses(input: &str) -> Vec<&str> {
    input.split(|c: char| matches!(c, ',' | ';' | '，' | '；') || is_js_space(c)).filter(|p| !p.is_empty()).collect()
}

/// `incompleteAddress`: no `@`, or nothing before or after it.
pub fn incomplete_address(address: &str) -> bool {
    // `address.match(/<([^<>]+)>$/)?.[1] ?? address`
    let mailbox = address
        .strip_suffix('>')
        .and_then(|inner| {
            let open = inner.rfind('<')?;
            let content = &inner[open + 1..];
            (!content.is_empty() && !content.contains('>')).then_some(content)
        })
        .unwrap_or(address);
    match mailbox.rfind('@') {
        None | Some(0) => true,
        Some(at) => at + 1 == mailbox.len(),
    }
}

/// The mailbox of an address: what is between the angle brackets, or all of it.
fn mailbox_of(address: &str) -> &str {
    address
        .strip_suffix('>')
        .and_then(|inner| {
            let open = inner.rfind('<')?;
            let content = &inner[open + 1..];
            (!content.is_empty() && !content.contains('>')).then_some(content)
        })
        .unwrap_or(address)
}

/// Whether mail can be addressed to `domain`: an address literal (`[192.0.2.1]`), or labels
/// with a suffix after the last dot (`example.com`). `example`, `example.` and `.com` are not:
/// no mail server can look them up, and the message comes back undelivered.
fn deliverable_domain(domain: &str) -> bool {
    if domain.starts_with('[') {
        return domain.len() > 2 && domain.ends_with(']');
    }
    let mut labels = domain.split('.');
    let count = labels.clone().count();
    count >= 2 && labels.all(|label| !label.is_empty())
}

/// An address that can't be sent to as it stands: `incomplete_address`, or a domain typed
/// without its suffix (`name@example` for `name@example.com`). Such an address stays in the
/// field to be completed, its chip is marked, and Send asks for it to be checked.
pub fn unsendable_address(address: &str) -> bool {
    if incomplete_address(address) {
        return true;
    }
    let mailbox = mailbox_of(address);
    mailbox.rfind('@').is_none_or(|at| !deliverable_domain(&mailbox[at + 1..]))
}

/// Whether one of the addresses typed has a domain without its suffix (`name@example`).
pub fn domain_lacks_suffix(input: &str) -> bool {
    split_addresses(input).into_iter().any(|address| !incomplete_address(address) && unsendable_address(address))
}

/// The domain of an address, when it is one mail can be sent to.
pub fn address_domain(address: &str) -> Option<&str> {
    let mailbox = mailbox_of(address.trim());
    let domain = &mailbox[mailbox.rfind('@')? + 1..];
    deliverable_domain(domain).then_some(domain)
}

/// What is typed when it is one address whose domain is being typed: the part before the
/// `@` and what there is of the domain (`("name", "exam")` for `name@exam`).
pub fn typed_domain(input: &str) -> Option<(&str, &str)> {
    let input = input.trim();
    if input.is_empty() || split_addresses(input).len() != 1 || input.contains(['<', '>']) {
        return None;
    }
    let at = input.rfind('@')?;
    (at > 0).then(|| (&input[..at], &input[at + 1..]))
}

/// The addresses that complete what is typed with a domain already known (`name@exam` with
/// `example.com` gives `name@example.com`), in the order the domains are given, without
/// repeats, `limit` at most. A domain typed in full is not offered again.
pub fn domain_completions<'a>(input: &str, known: impl IntoIterator<Item = &'a str>, limit: usize) -> Vec<String> {
    let Some((local, partial)) = typed_domain(input) else { return Vec::new() };
    let partial = js_to_lower(partial);
    let mut seen = std::collections::HashSet::new();
    let mut found = Vec::new();
    for domain in known {
        let lower = js_to_lower(domain);
        if lower == partial || !lower.starts_with(&partial) || !deliverable_domain(domain) || !seen.insert(lower) {
            continue;
        }
        found.push(format!("{local}@{domain}"));
        if found.len() == limit {
            break;
        }
    }
    found
}

/// `SendWarning`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SendWarning {
    ReplyNotice {
        text: String,
    },
    AccountChanged {
        from: String,
        to: String,
    },
    Lookalike {
        address: String,
        #[serde(rename = "similarTo")]
        similar_to: String,
    },
    MissingAttachment,
    EmptySubject,
}

/// `SendCheckInput.opened`: the message as the compose window opened it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opened {
    pub account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    #[serde(default)]
    pub reply_notice: Option<String>,
    pub is_reply: bool,
}

/// `SendCheckInput.sending`: what is about to be sent.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sending {
    pub account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub text: String,
    pub attachment_count: usize,
}

/// `editDistance`, over UTF-16 code units.
fn edit_distance(a: &[u16], b: &[u16]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut diagonal = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let above = row[j];
            row[j] = (row[j] + 1).min(row[j - 1] + 1).min(diagonal + usize::from(a[i - 1] != b[j - 1]));
            diagonal = above;
        }
    }
    row[b.len()]
}

/// `split`: local part and domain around the last `@` (with JS `slice` on a missing one).
fn split(address: &[u16]) -> (&[u16], &[u16]) {
    match address.iter().rposition(|&u| u == u16::from(b'@')) {
        Some(at) => (&address[..at], &address[at + 1..]),
        // `slice(0, -1)` and `slice(0)`.
        None => (&address[..address.len().saturating_sub(1)], address),
    }
}

/// `looksLike`: a near-identical domain, or the same name elsewhere.
fn looks_like(candidate: &str, known: &str) -> bool {
    let a: Vec<u16> = js_to_lower(candidate).encode_utf16().collect();
    let b: Vec<u16> = js_to_lower(known).encode_utf16().collect();
    let (a_local, a_domain) = split(&a);
    let (b_local, b_domain) = split(&b);
    if a_domain.is_empty() || b_domain.is_empty() || a_domain == b_domain {
        return false;
    }
    if edit_distance(a_domain, b_domain) <= 2 {
        return true;
    }
    a_local.len() >= 3 && a_local == b_local
}

/// `ATTACHMENT_WORDS`: `/(附件|附上|attached|attachment)/i`.
fn mentions_attachment(s: &str) -> bool {
    if s.contains("附件") || s.contains("附上") {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    lower.contains("attached") || lower.contains("attachment")
}

/// `sendWarnings`.
pub fn send_warnings(opened: &Opened, sending: &Sending, account_email: &dyn Fn(&str) -> String) -> Vec<SendWarning> {
    let mut warnings = Vec::new();
    if opened.is_reply {
        if let Some(text) = opened.reply_notice.as_ref().filter(|t| !t.is_empty()) {
            warnings.push(SendWarning::ReplyNotice { text: text.clone() });
        }
        if !opened.account_id.is_empty() && sending.account_id != opened.account_id {
            warnings.push(SendWarning::AccountChanged {
                from: account_email(&opened.account_id),
                to: account_email(&sending.account_id),
            });
        }
        let conversation: Vec<&String> = opened.to.iter().chain(&opened.cc).chain(&opened.bcc).collect();
        let known: std::collections::HashSet<String> = conversation.iter().map(|a| js_to_lower(a)).collect();
        for address in sending.to.iter().chain(&sending.cc).chain(&sending.bcc) {
            if known.contains(&js_to_lower(address)) {
                continue;
            }
            if let Some(similar) = conversation.iter().find(|other| looks_like(address, other)) {
                warnings.push(SendWarning::Lookalike { address: address.clone(), similar_to: (*similar).clone() });
            }
        }
    }
    if sending.attachment_count == 0 && mentions_attachment(&format!("{} {}", sending.subject, sending.text)) {
        warnings.push(SendWarning::MissingAttachment);
    }
    if js_trim(&sending.subject).is_empty() {
        warnings.push(SendWarning::EmptySubject);
    }
    warnings
}

/// `concernsRecipients`: whether the dialog lists where the message goes.
pub fn concerns_recipients(warnings: &[SendWarning]) -> bool {
    warnings.iter().any(|w| {
        matches!(w, SendWarning::ReplyNotice { .. } | SendWarning::AccountChanged { .. } | SendWarning::Lookalike { .. })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_without_its_suffix_cannot_be_sent_to() {
        // The address a message came back from: the `.com` was never typed.
        assert!(unsendable_address("lin.xiaowen@example"));
        assert!(unsendable_address("Lin Xiaowen <lin.xiaowen@example>"));
        assert!(unsendable_address("lin.xiaowen@example."));
        assert!(unsendable_address("lin.xiaowen@.com"));
        assert!(unsendable_address("lin.xiaowen@example..com"));
        // What `incomplete_address` already held back.
        assert!(unsendable_address("lin.xiaowen"));
        assert!(unsendable_address("lin.xiaowen@"));
        assert!(unsendable_address("@example.com"));
        // Complete addresses, with a name, a subdomain or an address literal.
        assert!(!unsendable_address("lin.xiaowen@example.com"));
        assert!(!unsendable_address("Lin Xiaowen <lin.xiaowen@mail.example.com.cn>"));
        assert!(!unsendable_address("postmaster@[192.0.2.1]"));
        // `incompleteAddress` itself is as the desktop app's (compose/tests.rs).
        assert!(!incomplete_address("lin.xiaowen@example"));
    }

    #[test]
    fn what_is_typed_is_held_back_only_for_a_missing_suffix() {
        assert!(domain_lacks_suffix("lin.xiaowen@example"));
        assert!(domain_lacks_suffix("a@example.com, b@example"));
        assert!(!domain_lacks_suffix("a@example.com; b@example.org"));
        // A name before the address is committed as it always was.
        assert!(!domain_lacks_suffix("Lin Xiaowen <lin.xiaowen@example.com>"));
    }

    #[test]
    fn a_typed_domain_is_completed_from_the_known_ones() {
        let known = ["example.com", "Example.com", "example.org", "elsewhere.test", "exam"];
        assert_eq!(domain_completions("lin@exam", known, 3), ["lin@example.com", "lin@example.org"]);
        assert_eq!(domain_completions(" lin@EXAMPLE ", known, 3), ["lin@example.com", "lin@example.org"]);
        // Nothing typed after the `@` yet: the known domains, as many as asked for.
        assert_eq!(domain_completions("lin@", known, 2), ["lin@example.com", "lin@example.org"]);
        // Typed in full, another domain, no `@`, or more than one address: nothing to offer.
        assert_eq!(domain_completions("lin@example.com", ["example.com"], 3), Vec::<String>::new());
        assert_eq!(domain_completions("lin@example.com", ["example.com.cn"], 3), ["lin@example.com.cn"]);
        assert_eq!(domain_completions("lin@other", known, 3), Vec::<String>::new());
        assert_eq!(domain_completions("lin", known, 3), Vec::<String>::new());
        assert_eq!(domain_completions("a@example.com, lin@exam", known, 3), Vec::<String>::new());
        assert_eq!(domain_completions("@exam", known, 3), Vec::<String>::new());
    }

    #[test]
    fn the_domain_of_an_address_is_read_only_when_it_is_complete() {
        assert_eq!(address_domain("Lin <lin@Example.com>"), Some("Example.com"));
        assert_eq!(address_domain(" lin@example.com "), Some("example.com"));
        assert_eq!(address_domain("lin@example"), None);
        assert_eq!(address_domain("lin"), None);
    }
}
