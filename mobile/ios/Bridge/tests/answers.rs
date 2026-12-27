//! What the fictional mailbox answers in place of an AI service, a translation service and DNS,
//! through the C interface.

mod support;

use serde_json::{json, Value};
use support::{answer, call, event, events, forget_events, letter, mailbox, partials, refused, send, text, thread, wait_for_partial};

fn reply(subject: &str, change: Value) -> Value {
    let mut req = json!({ "threadId": thread("inbox", subject)["id"], "intent": "confirm" });
    req.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    json!({ "req": req, "requestId": format!("reply-{subject}-{change}") })
}

#[test]
fn a_reply_is_written_bit_by_bit() {
    let _turn = mailbox();
    let writing = send("ai_generate_reply", reply("周五评审的材料", json!({ "tone": null })));
    let written = answer(writing).unwrap();
    let so_far = partials(writing);
    assert!(so_far.len() > 10 && so_far.windows(2).all(|pair| pair[1].starts_with(&pair[0])), "{so_far:?}");
    assert_eq!(*so_far.last().unwrap(), text(&written["textBody"]));
    assert_eq!(written["subject"], "Re: 周五评审的材料");
    assert!(text(&written["htmlBody"]).starts_with("<p>陈禾：</p><p>收到。"), "{written}");

    // Another version differs from the one it replaces, back and forth; a short one is short.
    let another = |previous: &Value| {
        let change = json!({ "revision": "different", "previousVersion": previous["textBody"] });
        call("ai_generate_reply", reply("周五评审的材料", change))
    };
    let second = another(&written);
    assert_ne!(second["textBody"], written["textBody"]);
    assert_eq!(another(&second)["textBody"], written["textBody"]);
    let short = call("ai_generate_reply", reply("周五评审的材料", json!({ "revision": "shorter" })));
    assert!(text(&short["textBody"]).len() < text(&written["textBody"]).len());

    // An English letter is answered in English, one without a text of its own all the same, and
    // so is an intent the user made up.
    let english = call("ai_generate_reply", reply("Re: Notes on the spring issue", json!({ "intent": "decline" })));
    assert_eq!(english["subject"], "Re: Notes on the spring issue");
    assert!(text(&english["textBody"]).starts_with("Hi Lars,"), "{english}");
    let other = call("ai_generate_reply", reply("上周末的照片", json!({ "intent": "my-own" })));
    assert!(text(&other["textBody"]).starts_with("你好："), "{other}");
}

#[test]
fn writing_can_be_stopped() {
    let _turn = mailbox();
    let params = reply("Q1 发布计划", json!({}));
    let writing = send("ai_generate_reply", params.clone());
    let first = wait_for_partial(writing);
    assert_eq!(call("ai_cancel", json!({ "requestId": params["requestId"] })), true);
    let stopped = answer(writing).unwrap_err();
    assert_eq!((&stopped["kind"], &stopped["message"]), (&json!("cancelled"), &json!("已停止")));
    let written = partials(writing).last().unwrap().clone();
    assert!(written.starts_with(&first) && written.chars().count() < 40, "{written}");
    assert_eq!(call("ai_cancel", json!({ "requestId": params["requestId"] })), false);
}

#[test]
fn drafts_are_polished_and_questions_answered() {
    let _turn = mailbox();
    let polish = |req: Value| call("ai_polish_draft", json!({ "req": req, "requestId": "polish" }));
    let new = polish(json!({ "customInstruction": "通知大家例会改时间" }));
    assert_eq!(new["revisedSubject"], "例会改到周四下午两点");
    let english = polish(json!({ "draftText": "苏黎：问题先发你。", "action": "translate_en" }));
    assert!(text(&english["revisedHtml"]).starts_with("<p>Hi Su Li,</p>"), "{english}");
    assert!(text(&english["revisedText"]).starts_with("Hi Su Li,\n\n") && !text(&english["changeSummary"]).is_empty());
    let better = polish(json!({ "draftText": "苏黎：问题先发你。", "action": "friendly" }));
    assert_eq!(better["revisedSubject"], Value::Null);
    assert!(text(&better["revisedText"]).starts_with("苏黎："), "{better}");

    let (message, _) = letter(&thread("inbox", "周五评审的材料"));
    let ask = |question: &str, message: &Value| {
        let params = json!({ "text": "麻烦周四前看一眼", "question": question, "contextMessageId": message, "requestId": question });
        text(&call("ai_ask_mail_selection", params))
    };
    assert!(ask("解释这段话", &message["id"]).starts_with("陈禾更新了评审方案"));
    assert!(ask("解释这段话", &Value::Null).starts_with("这句话是在说明"));
    assert!(ask("提炼要点", &message["id"]).lines().count() > 2);
    assert!(!ask("发布会推迟吗？", &message["id"]).is_empty());
    let nothing = refused("ai_ask_mail_selection", json!({ "text": " ", "question": "解释", "requestId": "nothing" }));
    assert_eq!(nothing["kind"], "too_long");
}

#[test]
fn text_is_translated() {
    let _turn = mailbox();
    let translate = |segments: Value, to: &str| {
        call("translate_segments", json!({ "req": { "messageId": "me:gmail:lars-1", "targetLang": to, "segments": segments } }))
    };
    let answer = translate(json!(["Hi Yu'an,", "<a i=\"0\">Something new</a>", "Re: Notes on the spring issue"]), "zh-CN");
    assert_eq!(answer["translations"], json!(["予安，你好：", "<a i=\"0\">Something new</a>", "Re: 关于春季刊的几点想法"]));
    assert_eq!((&answer["detectedLanguage"], &answer["provider"], &answer["providerLabel"]), (&json!("en"), &json!("bing"), &json!("微软翻译")));
    let english = translate(json!(["周五评审的材料"]), "en");
    assert_eq!((&english["translations"][0], &english["detectedLanguage"]), (&json!("Materials for Friday's review"), &json!("zh-CN")));

    // Every sentence of the two letters in English has a translation.
    for subject in ["Re: Notes on the spring issue", "Unusual sign-in activity"] {
        let (_, body) = letter(&thread("inbox", subject));
        let html = support::prepared(&body["htmlBody"], false);
        let known = translate(json!([html["html"]]), "zh-CN");
        let left = call("mail_text", json!({ "html": known["translations"][0] }));
        assert!(text(&left).chars().filter(|c| c.is_ascii_lowercase()).count() < 60, "{subject}: {left}");
    }
}

#[test]
fn senders_are_checked() {
    let _turn = mailbox();
    let check = |subject: &str, change: Value| {
        let mut params = json!({ "messageId": letter(&thread("inbox", subject)).0["id"] });
        params.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        call("analyze_email_security", params)
    };
    let stored = check("停用", json!({}));
    assert_eq!((&stored["riskLevel"], &stored["domainHealth"]["checkedLive"]), (&json!("danger"), &json!(false)));
    let looked_up = check("停用", json!({ "forceRefresh": true }));
    assert_eq!(looked_up["domainHealth"], json!({
        "domain": "acct-verify.example", "punycode": null, "hasMx": false, "hasSpf": false, "dmarcPolicy": null,
        "dmarcFound": false, "checkedLive": true,
    }));
    assert_eq!(looked_up["riskLevel"], "danger");
    let reviewed = check("停用", json!({ "useAi": true }));
    assert!(text(&reviewed["aiReview"]["note"]).starts_with("同意高危判断"), "{reviewed}");
    assert_eq!(check("停用", json!({})), reviewed);
    let fine = check("周五评审的材料", json!({ "useAi": true, "forceRefresh": true, "language": "en" }));
    assert_eq!((&fine["riskLevel"], &fine["aiReview"]["language"]), (&json!("safe"), &json!("en")));
    assert!(text(&fine["aiReview"]["note"]).starts_with("没有发现异常"), "{fine}");

    let verify = |subject: &str| call("verify_sender_domain", json!({ "messageId": letter(&thread("inbox", subject)).0["id"] }));
    assert_eq!((verify("停用"), verify("周五评审的材料")), (json!("providerDmarcFail"), json!("providerDmarcPass")));
}

#[test]
fn to_dos_are_found() {
    let _turn = mailbox();
    let titles = || -> Vec<String> {
        call("list_mail_todos", json!({})).as_array().unwrap().iter().map(|todo| text(&todo["title"])).collect()
    };
    let extract = |subject: &str| {
        let message = letter(&thread("inbox", subject)).0;
        call("extract_mail_todos", json!({ "accountId": message["accountId"], "messageId": message["id"] }))
    };
    assert_eq!(extract("12 月账单"), json!({ "scanned": 1, "added": 0 }));
    forget_events();
    assert_eq!(extract("Unusual sign-in activity"), json!({ "scanned": 1, "added": 1 }));
    event("todos-changed");
    let after = titles();
    assert!(after.contains(&"确认 Meridian 账户最近一次登录是不是本人".to_owned()), "{after:?}");
    assert_eq!(extract("Unusual sign-in activity"), json!({ "scanned": 1, "added": 0 }));
    assert_eq!(extract("周末去爬山吗"), json!({ "scanned": 1, "added": 0 }));
    assert!(events("todos-changed").is_empty());
    assert_eq!(titles(), after);

    // The recent letters nobody has looked through yet.
    let scanned = call("scan_recent_todos", json!({ "accountId": null }));
    assert!(scanned["scanned"].as_i64() > Some(3) && scanned["added"] == 1, "{scanned}");
    event("todos-changed");
    assert!(titles().contains(&"节前定下春季刊封面".to_owned()), "{:?}", titles());
    assert_eq!(call("scan_recent_todos", json!({ "accountId": "me" })), json!({ "scanned": 0, "added": 0 }));
}

#[test]
fn services_are_tested_and_needed() {
    let _turn = mailbox();
    let config = call("ai_config", json!({}));
    assert_eq!((&config["enabled"], &config["hasApiKey"], &config["model"]), (&json!(true), &json!(true), &json!("deepseek-flash")));
    let mut req = config.clone();
    assert_eq!(call("test_ai_connection", json!({ "req": req }))["message"], "连接成功（模型：deepseek-flash）");
    req["apiKey"] = json!("wrong");
    let refusal = call("test_ai_connection", json!({ "req": req }));
    assert_eq!((&refusal["ok"], &refusal["message"]), (&json!(false), &json!("AI 服务不认这个密钥，可能填错了或已失效")));

    let sorting = call("decision_config", json!({}));
    assert_eq!((&sorting["enabled"], &sorting["provider"], &sorting["hasApiKey"]), (&json!(true), &json!("jev"), &json!(true)));
    assert_eq!(call("test_decision_connection", json!({ "req": sorting }))["ok"], true);
    let translation = call("translation_config", json!({}));
    let tested = call("test_translation_config", json!({ "req": translation }));
    assert_eq!((&tested["ok"], &tested["translatedSample"], &tested["message"]), (&json!(true), &json!("你好，你本月的账单已经可以查看了。"), &json!("微软翻译 连接成功")));

    // Without a service there are no answers.
    req = config.clone();
    req["enabled"] = json!(false);
    call("save_ai_config", json!({ "req": req }));
    let refusal = refused("ai_generate_reply", reply("周五评审的材料", json!({})));
    assert_eq!((&refusal["kind"], &refusal["message"]), (&json!("setup"), &json!("还没有设置 AI 服务")));
    let message = letter(&thread("inbox", "停用")).0;
    let id = &message["id"];
    assert_eq!(refused("analyze_email_security", json!({ "messageId": id, "useAi": true, "forceRefresh": true })), "请先在设置 → AI 助手中启用并配置服务");
    assert_eq!(refused("extract_mail_todos", json!({ "messageId": id, "accountId": "me" })), "请先在设置 → AI 助手中启用并配置 API Key");
    call("save_ai_config", json!({ "req": config }));
    assert_eq!(call("ai_config", json!({})), config);
}
