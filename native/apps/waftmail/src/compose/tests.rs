//! The reply helpers against the TypeScript in WebKit: every case in
//! `native/fixtures/compose/reply-cases.json` (regenerate with
//! `node native/scripts/export-reply.mjs` from the repository root).

use serde_json::{json, Value};
use waftmail_core::models::MessageDetail;

use super::checks::*;
use super::reply::*;
use crate::i18n::Lang;

fn cases() -> Vec<Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/compose/reply-cases.json");
    let text = std::fs::read_to_string(path).expect("reply-cases.json (run native/scripts/export-reply.mjs)");
    let mut doc: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(doc["engine"], "WebKit");
    doc["cases"].take().as_array().cloned().expect("cases")
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

fn quote(v: &Value) -> Option<QuotedReply> {
    if v.is_null() { None } else { Some(serde_json::from_value(v.clone()).expect("QuotedReply")) }
}

fn strings(v: &Value) -> Vec<String> {
    serde_json::from_value(v.clone()).expect("string list")
}

fn local_of(case: &Value) -> LocalTime {
    let l: Vec<i64> = serde_json::from_value(case["local"].clone()).expect("local");
    [l[0], l[1], l[2], l[3], l[4]]
}

fn mode_of(v: &Value) -> ReplyMode {
    serde_json::from_value(v.clone()).expect("mode")
}

fn message(v: &Value) -> MessageDetail {
    serde_json::from_value(v.clone()).expect("MessageDetail")
}

/// What the Rust port returns for a case, as the TypeScript would serialize it.
fn run(case: &Value) -> Value {
    let args = case["args"].as_array().expect("args");
    let lang = Lang::parse(case["lang"].as_str().unwrap_or("zh-CN"));
    match s(&case["fn"]) {
        "sanitizeQuoteHtml" => match sanitize_quote_html(s(&args[0]), s(&args[1])) {
            Some((html, text)) => json!({ "html": html, "text": text }),
            None => Value::Null,
        },
        "quoteToInlineEditorHtml" => json!(quote_to_inline_editor_html(&quote(&args[0]).unwrap())),
        "appendQuotedHtml" => json!(append_quoted_html(s(&args[0]), quote(&args[1]).as_ref())),
        "appendQuotedText" => json!(append_quoted_text(s(&args[0]), quote(&args[1]).as_ref())),
        "formatQuotedPlainText" => json!(format_quoted_plain_text(&quote(&args[0]).unwrap())),
        "extractComposeQuotedReply" => {
            let (editor_html, quoted) = extract_compose_quoted_reply(s(&args[0]["htmlBody"]), quote(&args[0]["quotedReply"]).as_ref());
            json!({ "editorHtml": editor_html, "quotedReply": quoted })
        }
        "plainTextToQuoteHtml" => json!(plain_text_to_quote_html(s(&args[0]))),
        "escapeText" => json!(escape_text(s(&args[0]))),
        "signatureHtml" => json!(signature_html(s(&args[0]))),
        "formatQuotedSender" => json!(format_quoted_sender(s(&args[0]["name"]), s(&args[0]["email"]))),
        "formatQuoteDate" => {
            let n = |i: usize| args[i].as_i64().unwrap();
            json!(format_quote_date(Lang::parse(s(&args[0])), [n(1), n(2), n(3), n(4), n(5)]))
        }
        "replyFields" => {
            let local = local_of(case);
            let fields = reply_fields(&message(&args[1]), mode_of(&args[2]), s(&args[3]), true, lang, &|_| local);
            serde_json::to_value(fields).unwrap()
        }
        "buildQuotedReply" => {
            let local = local_of(case);
            json!(build_quoted_reply(&message(&args[1]), lang, &|_| local))
        }
        "withPendingAddresses" => json!(with_pending_addresses(&strings(&args[0]), s(&args[1]))),
        "incompleteAddress" => json!(incomplete_address(s(&args[0]))),
        "sendWarnings" => {
            let opened: Opened = serde_json::from_value(args[0]["opened"].clone()).unwrap();
            let sending: Sending = serde_json::from_value(args[0]["sending"].clone()).unwrap();
            let email = |id: &str| match id {
                "acct-1" => "me@example.test".to_owned(),
                "acct-2" => "work@lumen.example".to_owned(),
                other => other.to_owned(),
            };
            let warnings = send_warnings(&opened, &sending, &email);
            json!({ "warnings": warnings, "concernsRecipients": concerns_recipients(&warnings) })
        }
        other => panic!("no Rust port for {other}"),
    }
}

#[test]
fn reply_helpers_match_the_app() {
    let cases = cases();
    let mut by_fn: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    let mut failures = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let name = s(&case["fn"]).to_owned();
        let got = run(case);
        let entry = by_fn.entry(name.clone()).or_default();
        entry.0 += 1;
        if got != case["result"] {
            entry.1 += 1;
            if failures.len() < 12 {
                let args = case["args"].to_string();
                let args: String = args.chars().take(400).collect();
                failures.push(format!(
                    "#{i} {name} {}\n  args: {args}\n  want: {}\n  got:  {}",
                    case["lang"].as_str().unwrap_or(""),
                    case["result"],
                    got
                ));
            }
        }
    }
    for (name, (count, failed)) in &by_fn {
        eprintln!("{name}: {} of {count} match", count - failed);
    }
    let failed: usize = by_fn.values().map(|v| v.1).sum();
    assert!(failed == 0, "{failed} of {} cases differ from the app:\n{}", cases.len(), failures.join("\n"));
}

#[test]
fn reply_ui_text_substitutes_once() {
    // A value that looks like a placeholder stays as it is (translate's single pass).
    assert_eq!(
        super::reply::ui_text(Lang::ZhCn, "在 {0}，{1} 写道：", &["{1}", "Lin"]),
        "在 {1}，Lin 写道："
    );
}

#[test]
fn a_new_mail_is_written_from_a_mailbox_that_can_send() {
    use super::{open_compose_draft, ComposeAccount, ComposePartial};
    // (id, provider, 仅收信)
    let accounts = |list: &[(&str, &str, bool)]| -> Vec<ComposeAccount> {
        list.iter()
            .map(|(id, provider, receive_only)| ComposeAccount {
                id: (*id).into(),
                provider: (*provider).into(),
                receive_only: *receive_only,
                ..ComposeAccount::default()
            })
            .collect()
    };
    let from = |list: &[(&str, &str, bool)], active: Option<&str>| open_compose_draft(ComposePartial::default(), &accounts(list), active).account_id;
    let mixed = [("only", "customImap", true), ("works", "customImap", false), ("other", "gmail", false)];
    // 全部邮箱: the first that can send, not the 仅收信 one before it.
    assert_eq!(from(&mixed, None), "works");
    // The mailbox shown, unless it only receives.
    assert_eq!(from(&mixed, Some("other")), "other");
    assert_eq!(from(&mixed, Some("only")), "works");
    // Nothing can send: as before, so that 发送 says how to turn it on for that mailbox.
    let none = [("a", "customImap", true), ("b", "customImap", true)];
    assert_eq!(from(&none, None), "a");
    assert_eq!(from(&none, Some("b")), "b");
    // The sample mailbox gives way to the user's own; it is not written from in its place.
    assert_eq!(from(&[("demo", "demo", false), ("own", "gmail", false)], None), "own");
    assert_eq!(from(&[("demo", "demo", false), ("own", "customImap", true)], None), "own");
    assert_eq!(from(&[("demo", "demo", false)], None), "demo");
    assert_eq!(from(&[], None), "");
    // A reply, a draft or a forward keeps the account it belongs to.
    let kept = ComposePartial { account_id: Some("only".into()), ..ComposePartial::default() };
    assert_eq!(open_compose_draft(kept, &accounts(&mixed), Some("works")).account_id, "only");
}

#[test]
fn putting_the_mailboxes_in_another_order_keeps_the_sender() {
    use super::{open_compose_draft, ComposeAccount, ComposePartial};
    let account = |id: &str, created_at| ComposeAccount { id: id.into(), provider: "gmail".into(), created_at, ..ComposeAccount::default() };
    let (first, second, third) = (account("first", 10), account("second", 20), account("third", 30));
    let from = |accounts: &[ComposeAccount], active: Option<&str>| open_compose_draft(ComposePartial::default(), accounts, active).account_id;
    for order in [[&first, &second, &third], [&third, &second, &first], [&second, &third, &first]] {
        let order = order.map(Clone::clone);
        assert_eq!(from(&order, None), "first");
        // The mailbox shown still comes before it.
        assert_eq!(from(&order, Some("third")), "third");
    }
    // The first one added only receives: the next one added that can send.
    let receives = ComposeAccount { receive_only: true, ..first.clone() };
    assert_eq!(from(&[third, second, receives], None), "second");
}
