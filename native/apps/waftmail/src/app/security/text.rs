//! What SecurityCard.tsx says and decides, as plain functions: the reasons on the alert bar
//! (`summarizeReasons`), the summary and finding details (src/lib/securityText.ts), the domain
//! cells (`healthStatusText`), the sender-domain check's words, the decision model's hints
//! (src/lib/triage.ts `phishingHints`, `decisionReady`), the AI review consent
//! (`aiServiceKey`, `hasAiReviewConsent`) and `Intl.ListFormat` as WebKit formats lists.

use waftmail_core::decision_model::{DecisionConfig, PhishingSignals};
use waftmail_core::models::{AiConfig, MessageDetail, SecurityAnalysis, SecurityFinding, SenderDomainAuth};

use crate::i18n::Lang;

/// Where the services the user agreed to send excerpts to are kept: the UI-values store
/// (`kv_settings` row `ui.aiReviewConsent`), a JSON array of service addresses. The WebView
/// kept it in `localStorage["waftmail.aiReviewConsent"]`, in the same form; crate::web_storage
/// brings it over once, on the first start (not on Windows).
pub const CONSENT_KEY: &str = "aiReviewConsent";

/// `PHISHING_HINT_THRESHOLD`: a phishing trait is mentioned from this probability up.
pub const PHISHING_HINT_THRESHOLD: f64 = 0.75;

/// How long after a first empty answer the decision model is asked once more
/// (`useDecisionPhishingHints`: a message that has just arrived may not be looked at yet).
pub const HINT_RETRY: std::time::Duration = std::time::Duration::from_millis(4000);

/// How long the 移入垃圾邮件 toast with 撤销 stays (`duration: 7000`).
pub const SPAM_TOAST: std::time::Duration = std::time::Duration::from_millis(7000);

/// The three colours of a domain cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Bad,
    Muted,
}

/// `healthStatusText`: a record found (`yes`), missing (`no`) or unknown.
pub fn health_status(lang: Lang, value: Option<bool>, yes: &str, no: &str) -> (String, Tone) {
    match value {
        Some(true) => (lang.t(yes), Tone::Ok),
        Some(false) => (lang.t(no), Tone::Bad),
        None => (lang.t("未知"), Tone::Muted),
    }
}

/// The three cells: MX 记录, SPF 域记录, DMARC 策略.
pub fn domain_cells(lang: Lang, analysis: Option<&SecurityAnalysis>) -> [(String, String, Tone); 3] {
    let health = analysis.map(|a| &a.domain_health);
    let (mx, mx_tone) = health_status(lang, health.and_then(|h| h.has_mx), "正常", "缺失");
    let (spf, spf_tone) = health_status(lang, health.and_then(|h| h.has_spf), "已设", "缺失");
    let (dmarc, dmarc_tone) = match health.and_then(|h| h.dmarc_policy.as_deref()).filter(|p| !p.is_empty()) {
        Some(policy) => (lang.t(if policy == "reject" { "严格" } else { "宽松" }), Tone::Ok),
        // "缺失" only when the lookup succeeded and found no record; a failed lookup is unknown.
        None => health_status(lang, health.and_then(|h| (h.dmarc_found == Some(false)).then_some(false)), "已设", "缺失"),
    };
    [
        (lang.t("MX 记录"), mx, mx_tone),
        (lang.t("SPF 域记录"), spf, spf_tone),
        (lang.t("DMARC 策略"), dmarc, dmarc_tone),
    ]
}

/// `summarizeReasons`: up to three kinds of finding, else the summary (`securitySummary`).
/// The app's chain of `else if`s, as it is: a homoglyph finding already named can still be
/// named as a brand when its id says so.
pub fn summarize_reasons(lang: Lang, analysis: &SecurityAnalysis) -> String {
    let mut tags: Vec<&'static str> = Vec::new();
    for f in &analysis.findings {
        if f.severity == "info" {
            continue;
        }
        let category = f.category.as_str();
        if category == "homoglyph" && !tags.contains(&"同形字伪装") {
            tags.push("同形字伪装");
        } else if f.id.starts_with("brand-") {
            // Only danger-level evidence is called impersonation; a mere brand mention is "to verify".
            let tag = if f.severity == "danger" { "仿冒品牌" } else { "品牌存疑" };
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        } else if category == "link" && !tags.contains(&"异常链接") {
            tags.push("异常链接");
        } else if category == "domain" && !tags.contains(&"域名异常") {
            tags.push("域名异常");
        } else if category == "content" && !tags.contains(&"社工话术") {
            tags.push("社工话术");
        }
        if tags.len() >= 3 {
            break;
        }
    }
    if tags.is_empty() {
        security_summary(lang, analysis)
    } else {
        tags.iter().map(|t| lang.t(t)).collect::<Vec<_>>().join(" · ")
    }
}

/// `securitySummary`: a safe mail's own summary; otherwise its two worst findings, named.
pub fn security_summary(lang: Lang, analysis: &SecurityAnalysis) -> String {
    if analysis.risk_level == "safe" {
        return lang.diagnostic(&analysis.summary);
    }
    let reasons: Vec<String> = ["danger", "warn"]
        .iter()
        .flat_map(|severity| analysis.findings.iter().filter(move |f| f.severity == *severity))
        .take(2)
        .map(|f| lang.diagnostic(&f.title))
        .collect();
    if reasons.is_empty() {
        return lang.diagnostic(&analysis.summary);
    }
    let list = list_format(lang, &reasons);
    let source = if analysis.risk_level == "danger" { "检测到高风险特征：{0}。" } else { "存在需要核实的特征：{0}。" };
    lang.tf(source, &[&list])
}

/// `securityFindingDetail`: an attachment's name is mail content and stays as it is.
pub fn finding_detail(lang: Lang, finding: &SecurityFinding) -> String {
    let separator = if finding.id == "active-attachment" { finding.detail.rfind('：') } else { None };
    match separator {
        Some(at) if lang != Lang::ZhCn => {
            let (name, reason) = finding.detail.split_at(at);
            format!("{name}: {}", lang.diagnostic(&reason['：'.len_utf8()..]))
        }
        _ => lang.diagnostic(&finding.detail),
    }
}

/// `new Intl.ListFormat(language).format(items)` as WebKit formats it on macOS (checked
/// against JavaScriptCore): "A和B", "A、B和C"; "A and B", "A, B, and C"; "A、B、C"; "A, B et
/// C"; "A y B", with Spanish "y" becoming "e" before a word starting with "i" or "hi" (not
/// "hia", "hie").
pub fn list_format(lang: Lang, items: &[String]) -> String {
    let n = items.len();
    match n {
        0 => return String::new(),
        1 => return items[0].clone(),
        _ => {}
    }
    let (middle, two, last): (&str, &str, &str) = match lang {
        Lang::ZhCn | Lang::ZhHant => ("、", "和", "和"),
        Lang::Ja => ("、", "、", "、"),
        Lang::En => (", ", " and ", ", and "),
        Lang::Fr => (", ", " et ", " et "),
        Lang::Es => (", ", " y ", " y "),
    };
    let mut out = items[0].clone();
    for (i, item) in items.iter().enumerate().skip(1) {
        let mut joint = if i + 1 < n { middle } else if n == 2 { two } else { last };
        if lang == Lang::Es && i + 1 == n && spanish_e(item) {
            joint = " e ";
        }
        out.push_str(joint);
        out.push_str(item);
    }
    out
}

/// ICU's rule for Spanish "y": "e" before "i…" and "hi…", but not "hia…" or "hie…".
fn spanish_e(word: &str) -> bool {
    let lower: String = word.chars().take(3).collect::<String>().to_lowercase();
    lower.starts_with('i') || (lower.starts_with("hi") && !lower.starts_with("hia") && !lower.starts_with("hie"))
}

/// `isLocalService` (src/lib/triage.ts): a service on this computer needs no key. The URL is
/// read as WebKit reads it (`new URL`), so `127.1` is `127.0.0.1`.
pub fn is_local_service(base_url: &str) -> bool {
    let Ok(url) = url::Url::parse(base_url.trim()) else { return false };
    match url.host() {
        Some(url::Host::Domain(host)) => host == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.octets()[0] == 127,
        Some(url::Host::Ipv6(ip)) => ip == std::net::Ipv6Addr::LOCALHOST,
        None => false,
    }
}

/// `decisionReady(config) && config.phishing` (useDecisionPhishingHints): the decision model
/// is on, set up far enough to be asked (`decisionGap`: an address, a model, a key unless it
/// runs on this computer), and asked to point out phishing traits.
pub fn phishing_hints_active(cfg: Option<&DecisionConfig>) -> bool {
    let Some(cfg) = cfg else { return false };
    let gap = cfg.base_url.trim().is_empty()
        || cfg.model.trim().is_empty()
        || (!cfg.has_api_key && !is_local_service(&cfg.base_url));
    cfg.enabled && !gap && cfg.phishing
}

/// `phishingHints`: the Chinese source text of each trait at or above `threshold`, most
/// likely first.
pub fn phishing_hints(signals: Option<&PhishingSignals>, threshold: f64) -> Vec<&'static str> {
    let Some(s) = signals else { return Vec::new() };
    let mut traits = vec![
        (s.credentials, "索要密码、验证码或付款"),
        (s.urgent, "催促你立刻操作"),
        (s.impersonation, "自称的机构与发件域名不符"),
    ];
    traits.retain(|(p, _)| p.is_finite() && *p >= threshold);
    // Array.prototype.sort is stable: equal probabilities keep this order.
    traits.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    traits.into_iter().map(|(_, text)| text).collect()
}

/// `aiServiceKey`: the service that receives the excerpt; a different model at the same
/// address is the same service.
pub fn ai_service_key(base_url: &str) -> String {
    base_url.trim().trim_end_matches('/').to_lowercase()
}

/// `consentedAiServices`: the stored array's strings; anything unreadable is no consent.
pub fn parse_consent(saved: Option<&str>) -> Vec<String> {
    let Some(saved) = saved else { return Vec::new() };
    match serde_json::from_str::<serde_json::Value>(saved) {
        Ok(serde_json::Value::Array(items)) => items.into_iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    }
}

/// `hasAiReviewConsent`: turning on automatic AI review is consent already; otherwise each
/// service is asked once.
pub fn has_ai_review_consent(cfg: &AiConfig, consented: &[String]) -> bool {
    cfg.auto_analyze_phishing || consented.contains(&ai_service_key(&cfg.base_url))
}

/// The consent dialog's reason: what is sent, then that it is asked once (Chinese and
/// Japanese sentences join without a space).
pub fn consent_reason(lang: Lang) -> String {
    let scope = lang.t("会发送发件域名、脱敏主题与正文摘录、链接域名和本地规则名称。AI 只提供复核意见。");
    let joined = scope.ends_with(['。', '！', '？']);
    format!("{scope}{}{}", if joined { "" } else { " " }, lang.t("同意后，这个服务以后复核时不再询问。"))
}

/// Whether a mailbox can have a message's sender domain checked: an OAuth Gmail or Outlook
/// account (`accountCanVerify`).
pub fn account_can_verify(provider: &str, auth_method: &str) -> bool {
    auth_method == "oauth" && matches!(provider, "gmail" | "outlook")
}

/// `authKey`: a check stands for this version of the message only.
pub fn auth_key(msg: &MessageDetail) -> String {
    serde_json::json!([msg.id, msg.body_version, msg.from.email, msg.subject, msg.rfc_message_id]).to_string()
}

/// The state of the sender-domain check shown (`auth`): none, under way, or its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Pending,
    Done(SenderDomainAuth),
}

/// `authLabel`.
pub fn auth_label(lang: Lang, auth: Option<Auth>) -> String {
    lang.t(match auth {
        Some(Auth::Done(SenderDomainAuth::ProviderDmarcFail)) => "发件域验证失败",
        Some(Auth::Done(SenderDomainAuth::ProviderDmarcPass | SenderDomainAuth::AlignedDkimPass)) => "发件域已验证",
        _ => "发件身份未验证",
    })
}

/// `authNote` on the alert bar: the verified domain is named, so a look-alike domain that
/// signs its own mail is not mistaken for the brand it imitates.
pub fn auth_note(lang: Lang, auth: Option<Auth>, from_email: &str) -> Option<String> {
    match auth? {
        Auth::Pending => Some(lang.t("正在核验发件域…")),
        Auth::Done(SenderDomainAuth::ProviderDmarcFail) => Some(lang.t("发件域验证失败")),
        Auth::Done(SenderDomainAuth::ProviderDmarcPass | SenderDomainAuth::AlignedDkimPass) => {
            let domain = from_email.rsplit('@').next().unwrap_or_default();
            Some(lang.tf("已验证发件域 {0}", &[domain]))
        }
        Auth::Done(SenderDomainAuth::Unknown) => None,
    }
}

/// What the details say about the sender's authentication.
pub fn auth_detail(lang: Lang, auth: Option<Auth>) -> String {
    lang.t(match auth {
        Some(Auth::Done(SenderDomainAuth::ProviderDmarcPass)) => "已验证收件服务商的签名，该签名记录本封邮件通过 DMARC。",
        Some(Auth::Done(SenderDomainAuth::ProviderDmarcFail)) => {
            "收件服务商签名记录为 DMARC 失败。转发可能影响认证，请独立核对敏感请求。"
        }
        Some(Auth::Done(SenderDomainAuth::AlignedDkimPass)) => "已在本机验证覆盖原邮件的 DKIM 签名，签名域与发件域一致。",
        Some(Auth::Done(SenderDomainAuth::Unknown)) => "本封原件中暂无可核实的发件域认证结果。",
        _ => "本封邮件尚无可信的 SPF、DKIM 或 DMARC 认证结果。",
    })
}

/// `trackerLabel` and `blockedLabel`: what was blocked in the body, if anything.
pub fn blocked_label(lang: Lang, blocked: usize, vendors: &[String]) -> Option<String> {
    (blocked > 0).then(|| lang.tf("已拦截 {0} 个{1}", &[&blocked.to_string(), &tracker_label(lang, vendors)]))
}

fn tracker_label(lang: Lang, vendors: &[String]) -> String {
    lang.t(if vendors.iter().any(|v| v == "微型远程图片") { "疑似追踪资源" } else { "追踪像素" })
}

/// `vendorNames`: the blocked trackers' vendors as a list.
pub fn vendor_names(lang: Lang, vendors: &[String]) -> String {
    let names: Vec<String> = vendors.iter().map(|v| lang.diagnostic(v)).collect();
    list_format(lang, &names)
}

/// `vendorTitle`: the tooltip naming the blocked trackers' vendors.
pub fn vendor_title(lang: Lang, blocked: usize, vendors: &[String]) -> Option<String> {
    let names = vendor_names(lang, vendors);
    (blocked > 0 && !names.is_empty()).then(|| lang.tf("已拦截{0}（{1}）", &[&tracker_label(lang, vendors), &names]))
}

/// The AI review shown: only one written in the interface's language.
pub fn ai_review_note(lang: Lang, analysis: Option<&SecurityAnalysis>) -> Option<String> {
    let review = analysis?.ai_review.as_ref()?;
    let tag = crate::app::settings::values::lang_tag(lang);
    // A review stored before reviews had a language reads as zh-CN (serde's default).
    (review.language == tag).then(|| review.note.clone())
}

/// Which of SecurityCard's appearances a message gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// 安全核验中… (a pulsing shield), while the local check runs.
    Checking,
    /// 本封邮件的风险检查暂不可用, plainly or in a pill with what was blocked.
    Unavailable,
    /// The quiet pill of an ordinary mail (or one only the decision model or a failed sender
    /// check questions).
    Pill,
    /// The alert bar: 需谨慎核实.
    Caution,
    /// The alert bar: 高危钓鱼风险.
    Danger,
}

/// SecurityCard's choice of appearance.
pub fn look(analysis: Option<&SecurityAnalysis>, has_hints: bool, loading: bool) -> Look {
    match analysis {
        None if has_hints => Look::Pill,
        None if loading => Look::Checking,
        None => Look::Unavailable,
        Some(a) if a.risk_level == "danger" => Look::Danger,
        Some(a) if a.risk_level == "caution" => Look::Caution,
        Some(_) => Look::Pill,
    }
}

/// `showAdvisory`: the details say 邮件安全详情 rather than calling the mail safe.
pub fn show_advisory(analysis: Option<&SecurityAnalysis>, has_hints: bool, auth: Option<Auth>) -> bool {
    match analysis {
        None => true,
        Some(a) => a.risk_level == "safe" && (has_hints || auth == Some(Auth::Done(SenderDomainAuth::ProviderDmarcFail))),
    }
}

/// The details dialog's buttons, in the order Tab visits them (the document's).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Control {
    /// ✕ in the header, which Radix focuses when the dialog opens.
    Close,
    /// 核验这封邮件的发件域.
    Verify,
    /// 查询域名记录.
    Lookup,
    /// 配置 AI.
    ConfigureAi,
    /// AI 深度复核.
    Review,
    /// 将这封邮件移入垃圾邮件.
    Spam,
}

/// Where Tab (`backwards`: Shift-Tab) takes the focus from `current` among `controls` (each
/// with whether it can take it: a `disabled` button can't). Radix's `FocusScope loop
/// trapped`: it goes round and never leaves the dialog; from a button that is gone or
/// disabled, Tab starts from the first and Shift-Tab from the last.
pub fn next_control(controls: &[(Control, bool)], current: Control, backwards: bool) -> Control {
    let open: Vec<Control> = controls.iter().filter(|(_, enabled)| *enabled).map(|(c, _)| *c).collect();
    let n = open.len();
    match (open.iter().position(|c| *c == current), backwards) {
        _ if n == 0 => current,
        (Some(i), false) => open[(i + 1) % n],
        (Some(i), true) => open[(i + n - 1) % n],
        (None, false) => open[0],
        (None, true) => open[n - 1],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waftmail_core::models::DomainHealth;

    fn finding(id: &str, category: &str, severity: &str, title: &str) -> SecurityFinding {
        SecurityFinding { id: id.into(), category: category.into(), severity: severity.into(), title: title.into(), detail: String::new() }
    }

    fn analysis(risk: &str, findings: Vec<SecurityFinding>) -> SecurityAnalysis {
        SecurityAnalysis {
            message_id: "m".into(),
            risk_level: risk.into(),
            score: 0,
            summary: "本封邮件的本地规则检查未发现明显风险。".into(),
            sender_verdict: String::new(),
            domain_verdict: String::new(),
            recommendation: String::new(),
            findings,
            domain_health: DomainHealth::default(),
            ai_review: None,
            analyzed_at: 0,
        }
    }

    #[test]
    fn the_alert_bar_names_up_to_three_kinds_of_finding() {
        let a = analysis(
            "danger",
            vec![
                finding("brand-paypal", "sender", "danger", "仿冒「PayPal」"),
                finding("x1", "link", "warn", "包含裸 IP 跳转链接"),
                finding("x2", "link", "danger", "欺骗链接：显示网址与目标不符"),
                finding("info", "domain", "info", "发件域名后缀"),
                finding("h", "homoglyph", "warn", "相似字 / 同形字伪装"),
                finding("c", "content", "warn", "正文提及时限和敏感事项"),
            ],
        );
        assert_eq!(summarize_reasons(Lang::ZhCn, &a), "仿冒品牌 · 异常链接 · 同形字伪装");
        // A brand only mentioned is "to verify", not impersonation.
        let b = analysis("caution", vec![finding("brand-apple", "sender", "warn", "显示名称提及「Apple」")]);
        assert_eq!(summarize_reasons(Lang::ZhCn, &b), "品牌存疑");
        // Nothing to name: the summary, with the two worst findings.
        let c = analysis("caution", vec![finding("a", "sender", "warn", "发件人邮箱格式异常")]);
        assert_eq!(summarize_reasons(Lang::ZhCn, &c), "存在需要核实的特征：发件人邮箱格式异常。");
    }

    #[test]
    fn the_summary_lists_danger_before_warnings_in_each_language() {
        let a = analysis(
            "danger",
            vec![
                finding("a", "link", "warn", "包含裸 IP 跳转链接"),
                finding("b", "sender", "danger", "发件人邮箱格式异常"),
                finding("c", "content", "warn", "正文提及时限和敏感事项"),
            ],
        );
        assert_eq!(security_summary(Lang::ZhCn, &a), "检测到高风险特征：发件人邮箱格式异常和包含裸 IP 跳转链接。");
        let en = security_summary(Lang::En, &a);
        assert!(en.contains(" and ") && !en.contains('：'), "{en}");
        assert_eq!(security_summary(Lang::ZhCn, &analysis("safe", vec![])), "本封邮件的本地规则检查未发现明显风险。");
    }

    #[test]
    fn lists_are_formatted_as_webkit_formats_them() {
        let abc: Vec<String> = ["A", "B", "C", "D"].iter().map(|s| s.to_string()).collect();
        let cases = [
            (Lang::ZhCn, ["A", "A和B", "A、B和C", "A、B、C和D"]),
            (Lang::ZhHant, ["A", "A和B", "A、B和C", "A、B、C和D"]),
            (Lang::En, ["A", "A and B", "A, B, and C", "A, B, C, and D"]),
            (Lang::Ja, ["A", "A、B", "A、B、C", "A、B、C、D"]),
            (Lang::Fr, ["A", "A et B", "A, B et C", "A, B, C et D"]),
            (Lang::Es, ["A", "A y B", "A, B y C", "A, B, C y D"]),
        ];
        for (lang, expected) in cases {
            for (n, want) in expected.iter().enumerate() {
                assert_eq!(list_format(lang, &abc[..n + 1]), *want, "{lang:?} {n}");
            }
        }
        // Spanish "y" → "e" (JavaScriptCore: "A e Idioma", "A y hielo", "A e hilo", "A y hí").
        for (word, want) in [("Idioma", "A e Idioma"), ("hielo", "A y hielo"), ("hilo", "A e hilo"), ("HIA", "A y HIA"), ("hí", "A y hí"), ("Yo", "A y Yo")] {
            assert_eq!(list_format(Lang::Es, &["A".into(), word.into()]), want);
        }
    }

    #[test]
    fn domain_cells_tell_missing_from_unknown() {
        let mut a = analysis("caution", vec![]);
        let cells = domain_cells(Lang::ZhCn, Some(&a));
        assert!(cells.iter().all(|c| c.2 == Tone::Muted && c.1 == "未知"));
        a.domain_health = DomainHealth {
            domain: "example.test".into(),
            has_mx: Some(true),
            has_spf: Some(false),
            dmarc_found: Some(false),
            checked_live: true,
            ..Default::default()
        };
        let cells = domain_cells(Lang::ZhCn, Some(&a));
        assert_eq!(cells.map(|c| (c.1, c.2)), [("正常".into(), Tone::Ok), ("缺失".into(), Tone::Bad), ("缺失".into(), Tone::Bad)]);
        a.domain_health.dmarc_policy = Some("reject".into());
        assert_eq!(domain_cells(Lang::ZhCn, Some(&a))[2].1, "严格");
        a.domain_health.dmarc_policy = Some("quarantine".into());
        assert_eq!(domain_cells(Lang::ZhCn, Some(&a))[2].1, "宽松");
        // A failed DMARC lookup (found unknown) is unknown, not missing.
        a.domain_health.dmarc_policy = None;
        a.domain_health.dmarc_found = None;
        assert_eq!(domain_cells(Lang::ZhCn, Some(&a))[2].2, Tone::Muted);
        assert_eq!(domain_cells(Lang::En, Some(&a))[0].0, "MX records");
    }

    #[test]
    fn phishing_hints_start_at_three_quarters_most_likely_first() {
        let s = PhishingSignals { urgent: 0.8, credentials: 0.75, impersonation: 0.9 };
        assert_eq!(phishing_hints(Some(&s), PHISHING_HINT_THRESHOLD), ["自称的机构与发件域名不符", "催促你立刻操作", "索要密码、验证码或付款"]);
        let low = PhishingSignals { urgent: 0.749, credentials: f64::NAN, impersonation: 0.1 };
        assert!(phishing_hints(Some(&low), PHISHING_HINT_THRESHOLD).is_empty());
        assert!(phishing_hints(None, PHISHING_HINT_THRESHOLD).is_empty());
        // Equal probabilities keep the app's order.
        let tie = PhishingSignals { urgent: 0.8, credentials: 0.8, impersonation: 0.8 };
        assert_eq!(phishing_hints(Some(&tie), PHISHING_HINT_THRESHOLD), ["索要密码、验证码或付款", "催促你立刻操作", "自称的机构与发件域名不符"]);
    }

    #[test]
    fn hints_need_a_ready_decision_model_that_looks_for_phishing() {
        let mut cfg = DecisionConfig::default();
        assert!(!phishing_hints_active(Some(&cfg)));
        cfg.enabled = true;
        // The default service's address needs a key.
        assert!(!phishing_hints_active(Some(&cfg)));
        cfg.has_api_key = true;
        assert!(phishing_hints_active(Some(&cfg)));
        cfg.phishing = false;
        assert!(!phishing_hints_active(Some(&cfg)));
        cfg.phishing = true;
        cfg.model = " ".into();
        assert!(!phishing_hints_active(Some(&cfg)));
        cfg.model = "m".into();
        cfg.has_api_key = false;
        for (url, local) in [("http://127.0.0.1:9/v1", true), ("http://localhost:8080", true), ("http://[::1]:1/", true), ("https://127.example", false)] {
            cfg.base_url = url.into();
            assert_eq!(phishing_hints_active(Some(&cfg)), local, "{url}");
        }
        assert!(!phishing_hints_active(None));
    }

    #[test]
    fn consent_is_per_service_address_and_automatic_review_is_consent() {
        let mut cfg = AiConfig { base_url: "https://API.example.com/v1/ ".into(), ..Default::default() };
        assert_eq!(ai_service_key(&cfg.base_url), "https://api.example.com/v1");
        let saved = parse_consent(Some(r#"["https://api.example.com/v1", 3, null]"#));
        assert_eq!(saved, ["https://api.example.com/v1"]);
        assert!(has_ai_review_consent(&cfg, &saved));
        cfg.base_url = "https://other.example.com/v1".into();
        assert!(!has_ai_review_consent(&cfg, &saved));
        cfg.auto_analyze_phishing = true;
        assert!(has_ai_review_consent(&cfg, &[]));
        assert!(parse_consent(Some("{}")).is_empty() && parse_consent(Some("not json")).is_empty() && parse_consent(None).is_empty());
        assert!(consent_reason(Lang::ZhCn).contains("复核意见。同意后"));
        assert!(consent_reason(Lang::En).contains(". "), "{}", consent_reason(Lang::En));
    }

    #[test]
    fn only_oauth_gmail_and_outlook_can_verify() {
        assert!(account_can_verify("gmail", "oauth") && account_can_verify("outlook", "oauth"));
        assert!(!account_can_verify("gmail", "password") && !account_can_verify("yahoo", "oauth") && !account_can_verify("customImap", "password"));
    }

    #[test]
    fn the_sender_check_is_named_as_the_app_names_it() {
        let pass = Some(Auth::Done(SenderDomainAuth::ProviderDmarcPass));
        let fail = Some(Auth::Done(SenderDomainAuth::ProviderDmarcFail));
        assert_eq!(auth_label(Lang::ZhCn, pass), "发件域已验证");
        assert_eq!(auth_label(Lang::ZhCn, fail), "发件域验证失败");
        assert_eq!(auth_label(Lang::ZhCn, Some(Auth::Pending)), "发件身份未验证");
        assert_eq!(auth_label(Lang::ZhCn, None), "发件身份未验证");
        assert_eq!(auth_note(Lang::ZhCn, pass, "a@paypa1.example").as_deref(), Some("已验证发件域 paypa1.example"));
        assert_eq!(auth_note(Lang::ZhCn, Some(Auth::Done(SenderDomainAuth::Unknown)), "a@b.c"), None);
        assert_eq!(auth_detail(Lang::ZhCn, None), "本封邮件尚无可信的 SPF、DKIM 或 DMARC 认证结果。");
        assert_eq!(auth_detail(Lang::ZhCn, Some(Auth::Pending)), "本封邮件尚无可信的 SPF、DKIM 或 DMARC 认证结果。");
    }

    #[test]
    fn the_card_looks_as_the_app_draws_it() {
        let safe = analysis("safe", vec![]);
        let danger = analysis("danger", vec![]);
        assert_eq!(look(None, false, true), Look::Checking);
        assert_eq!(look(None, false, false), Look::Unavailable);
        assert_eq!(look(None, true, true), Look::Pill);
        assert_eq!(look(Some(&safe), false, false), Look::Pill);
        assert_eq!(look(Some(&danger), true, false), Look::Danger);
        assert!(show_advisory(None, true, None));
        assert!(!show_advisory(Some(&safe), false, None));
        assert!(show_advisory(Some(&safe), true, None));
        assert!(show_advisory(Some(&safe), false, Some(Auth::Done(SenderDomainAuth::ProviderDmarcFail))));
        assert!(!show_advisory(Some(&danger), true, None));
    }

    #[test]
    fn an_attachment_name_stays_as_written() {
        let mut f = finding("active-attachment", "attachment", "danger", "附件可执行");
        f.detail = "发票.exe：可执行程序或脚本，打开后会直接运行".into();
        assert!(finding_detail(Lang::En, &f).starts_with("发票.exe: "));
        assert_eq!(finding_detail(Lang::ZhCn, &f), f.detail);
    }

    #[test]
    fn only_a_review_in_the_interface_language_is_shown() {
        let mut a = analysis("danger", vec![]);
        a.ai_review = Some(waftmail_core::models::AiSecurityReview { cache_key: "k".into(), note: "看起来可疑".into(), language: "zh-CN".into() });
        assert_eq!(ai_review_note(Lang::ZhCn, Some(&a)).as_deref(), Some("看起来可疑"));
        assert_eq!(ai_review_note(Lang::En, Some(&a)), None);
    }

    #[test]
    fn blocked_trackers_are_named() {
        assert_eq!(blocked_label(Lang::ZhCn, 0, &[]), None);
        assert_eq!(blocked_label(Lang::ZhCn, 2, &["Mailchimp".into()]).as_deref(), Some("已拦截 2 个追踪像素"));
        assert_eq!(blocked_label(Lang::ZhCn, 1, &["微型远程图片".into()]).as_deref(), Some("已拦截 1 个疑似追踪资源"));
        assert_eq!(vendor_title(Lang::ZhCn, 2, &["Mailchimp".into(), "HubSpot".into()]).as_deref(), Some("已拦截追踪像素（Mailchimp和HubSpot）"));
    }

    #[test]
    fn tab_goes_round_the_dialogs_buttons_and_skips_disabled_ones() {
        use Control::*;
        // A danger mail with verification, AI not set up, 查询域名记录 running.
        let controls = [(Close, true), (Verify, true), (Lookup, false), (ConfigureAi, true), (Review, true), (Spam, true)];
        assert_eq!(next_control(&controls, Close, false), Verify);
        assert_eq!(next_control(&controls, Verify, false), ConfigureAi, "the running lookup is disabled");
        assert_eq!(next_control(&controls, Spam, false), Close, "round to the first");
        assert_eq!(next_control(&controls, Close, true), Spam, "Shift-Tab round to the last");
        assert_eq!(next_control(&controls, ConfigureAi, true), Verify);
        // From a button that has gone (移入垃圾邮件 after the move) or is disabled now.
        let fewer = [(Close, true), (Lookup, true), (Review, false)];
        assert_eq!(next_control(&fewer, Spam, false), Close);
        assert_eq!(next_control(&fewer, Review, true), Lookup);
        // Nothing to go to: the focus stays.
        assert_eq!(next_control(&[(Close, false)], Close, false), Close);
    }
}
