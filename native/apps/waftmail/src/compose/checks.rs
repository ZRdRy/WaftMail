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
