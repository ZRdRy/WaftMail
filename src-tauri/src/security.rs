use crate::models::{DomainHealth, MessageDetail, SecurityAnalysis, SecurityFinding};
use chrono::Utc;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use strsim::damerau_levenshtein;
use unicode_security::{skeleton, RestrictionLevel, RestrictionLevelDetection};
use url::Url;

mod phrases;

/// Bump whenever scoring rules change so cached verdicts from older rules are discarded.
pub const SECURITY_RULESET_VERSION: u32 = 8;

#[derive(Clone, Copy)]
struct BrandEntry {
    name: &'static str,
    keywords: &'static [&'static str],
    official_domains: &'static [&'static str],
}

const KNOWN_BRANDS: &[BrandEntry] = &[
    BrandEntry {
        name: "Apple / iCloud",
        keywords: &["apple", "appleid", "icloud"],
        official_domains: &[
            "apple.com",
            "icloud.com",
            "me.com",
            "mac.com",
            "appleid.com",
            "itunes.com",
            "apple.news",
            "apple.com.cn",
            "icloud.com.cn",
        ],
    },
    BrandEntry {
        name: "Google / Gmail",
        keywords: &["google", "gmail", "accounts.google"],
        official_domains: &[
            "google.com",
            "gmail.com",
            "youtube.com",
            "googlemail.com",
            "googlegroups.com",
            "withgoogle.com",
            "android.com",
            "google.cn",
            "google.com.hk",
            "google.com.tw",
            "google.com.sg",
            "google.com.au",
            "google.co.jp",
            "google.co.uk",
            "google.co.in",
            "google.co.kr",
            "google.de",
            "google.fr",
            "google.ca",
        ],
    },
    BrandEntry {
        name: "Microsoft / Outlook",
        keywords: &["microsoft", "outlook", "office365", "onedrive"],
        official_domains: &[
            "microsoft.com",
            "outlook.com",
            "live.com",
            "hotmail.com",
            "office.com",
            "office365.com",
            "microsoftonline.com",
            "microsoft365.com",
            "microsoftstore.com",
            "sharepointonline.com",
            "onedrive.com",
            "windows.com",
            "xbox.com",
            "skype.com",
            "azure.com",
            "msn.com",
            "outlook.fr",
            "outlook.de",
            "outlook.es",
            "outlook.it",
            "outlook.jp",
            "outlook.com.au",
            "hotmail.co.uk",
            "hotmail.fr",
            "hotmail.de",
            "hotmail.it",
            "hotmail.es",
            "hotmail.co.jp",
            "live.cn",
            "live.co.uk",
            "live.fr",
            "live.de",
            "live.ca",
            "live.jp",
            "live.com.au",
        ],
    },
    BrandEntry {
        name: "PayPal",
        keywords: &["paypal"],
        official_domains: &[
            "paypal.com",
            "paypal.cn",
            "paypal.co.uk",
            "paypal.de",
            "paypal.fr",
            "paypal.it",
            "paypal.es",
            "paypal.ca",
            "paypal.com.au",
        ],
    },
    BrandEntry {
        name: "Stripe",
        keywords: &["stripe"],
        official_domains: &["stripe.com"],
    },
    BrandEntry {
        name: "Amazon",
        keywords: &["amazon", "amazonaws"],
        official_domains: &[
            "amazon.com",
            "amazon.cn",
            "amazon.co.jp",
            "amazon.co.uk",
            "amazon.de",
            "amazon.fr",
            "amazon.it",
            "amazon.es",
            "amazon.nl",
            "amazon.se",
            "amazon.pl",
            "amazon.ca",
            "amazon.in",
            "amazon.sg",
            "amazon.ae",
            "amazon.sa",
            "amazon.eg",
            "amazon.com.au",
            "amazon.com.br",
            "amazon.com.mx",
            "amazon.com.tr",
            "amazon.com.be",
            "amazon.jobs",
            "amazonaws.com",
            "amazonaws.com.cn",
            "amazonses.com",
        ],
    },
    BrandEntry {
        name: "GitHub",
        keywords: &["github"],
        official_domains: &[
            "github.com",
            "githubusercontent.com",
            "githubapp.com",
            "github.blog",
        ],
    },
    BrandEntry {
        name: "Cloudflare",
        keywords: &["cloudflare"],
        official_domains: &["cloudflare.com", "cloudflare.net"],
    },
    BrandEntry {
        name: "Linear",
        keywords: &["linear"],
        official_domains: &["linear.app"],
    },
    BrandEntry {
        name: "Figma",
        keywords: &["figma"],
        official_domains: &["figma.com"],
    },
    BrandEntry {
        name: "Notion",
        keywords: &["notion"],
        official_domains: &["notion.so", "notion.site", "notion.com", "makenotion.com"],
    },
    BrandEntry {
        name: "Dropbox",
        keywords: &["dropbox"],
        official_domains: &["dropbox.com", "dropboxmail.com", "hellosign.com"],
    },
    BrandEntry {
        name: "Netflix",
        keywords: &["netflix"],
        official_domains: &["netflix.com"],
    },
    BrandEntry {
        name: "支付宝 Alipay",
        keywords: &["alipay", "支付宝"],
        official_domains: &["alipay.com", "antgroup.com"],
    },
    BrandEntry {
        name: "腾讯 / 微信 / QQ",
        keywords: &["tencent", "wechat", "weixin", "qqmail", "微信", "腾讯", "qq邮箱"],
        official_domains: &[
            "qq.com",
            "foxmail.com",
            "tencent.com",
            "wechat.com",
            "weixin.qq.com",
            "tenpay.com",
            "qcloud.com",
            "tencentcloud.com",
        ],
    },
    BrandEntry {
        name: "阿里 / 淘宝 / 阿里云",
        keywords: &["alibaba", "taobao", "aliyun", "tmall", "淘宝", "阿里云"],
        official_domains: &[
            "alibaba.com",
            "alibaba-inc.com",
            "alibabagroup.com",
            "taobao.com",
            "aliyun.com",
            "aliyun-inc.com",
            "aliyundrive.com",
            "alipan.com",
            "alibabacloud.com",
            "tmall.com",
            "1688.com",
        ],
    },
    BrandEntry {
        name: "京东 JD",
        keywords: &["jd", "jingdong", "京东"],
        official_domains: &["jd.com", "jd.hk", "jdcloud.com"],
    },
    BrandEntry {
        name: "飞书 / 字节跳动",
        keywords: &["feishu", "larksuite", "bytedance", "飞书"],
        official_domains: &["feishu.cn", "larksuite.com", "larkoffice.com", "bytedance.com"],
    },
    BrandEntry {
        name: "网易邮箱",
        keywords: &["netease", "163mail", "126mail", "网易"],
        official_domains: &[
            "163.com",
            "126.com",
            "188.com",
            "yeah.net",
            "netease.com",
            "youdao.com",
        ],
    },
    BrandEntry {
        name: "中国工商银行 ICBC",
        keywords: &["icbc", "工商银行"],
        official_domains: &["icbc.com.cn", "icbcasia.com", "icbc-ltd.com"],
    },
    BrandEntry {
        name: "招商银行 CMB",
        keywords: &["cmbchina", "招商银行"],
        official_domains: &["cmbchina.com"],
    },
    BrandEntry {
        name: "中国银行 BOC",
        keywords: &["boc", "中国银行"],
        official_domains: &["boc.cn", "bankofchina.com", "bank-of-china.com", "bochk.com"],
    },
    BrandEntry {
        name: "中国建设银行 CCB",
        keywords: &["ccb", "建设银行"],
        official_domains: &["ccb.com"],
    },
    BrandEntry {
        name: "顺丰速运 SF Express",
        keywords: &["sf-express", "顺丰"],
        official_domains: &["sf-express.com"],
    },
    BrandEntry {
        name: "中国国航 Air China",
        keywords: &["airchina", "中国国际航空"],
        official_domains: &["airchina.com", "airchina.com.cn"],
    },
];

const HIGH_RISK_TLDS: &[&str] = &[
    "xyz", "top", "click", "icu", "vip", "tk", "ml", "ga", "cf", "gq", "buzz", "work", "loan",
    "monster", "rest", "fit", "cfd",
];

const PRIVACY_RELAY_DOMAINS: &[&str] = &[
    "privaterelay.appleid.com",
    "duck.com",
    "mozmail.com",
    "simplelogin.co",
    "simplelogin.com",
    "passmail.net",
    "addy.io",
    "anonaddy.me",
];

/// Brand words that are also everyday vocabulary. In a display name they only count as a
/// brand claim when they lead the name ("Apple Support"), not when they appear inside an
/// unrelated phrase ("Economic Outlook", "Big Apple Coffee").
const GENERIC_NAME_KEYWORDS: &[&str] = &["apple", "linear", "notion", "stripe", "outlook", "amazon"];

/// Longer phrases that merely contain a CJK brand keyword and must not count as that brand.
const KEYWORD_EXCLUSIONS: &[&str] = &["京东方", "中国银行业", "中国银行间", "中国银行保险"];

/// Words phishing domains glue onto a brand name ("paypal-secure", "appleid-verify").
const LURE_AFFIXES: &[&str] = &[
    "id", "ids", "secure", "security", "safe", "safety", "support", "help", "helpdesk", "service",
    "services", "login", "signin", "logon", "sso", "auth", "verify", "verification", "verified",
    "validate", "confirm", "account", "accounts", "acct", "billing", "bill", "invoice", "payment",
    "payments", "pay", "wallet", "refund", "update", "updates", "alert", "alerts", "notice",
    "notification", "notify", "recovery", "recover", "unlock", "restore", "reset", "password",
    "center", "centre", "team", "official", "online", "customer", "care", "mail", "email",
    "webmail", "cloud", "store", "shop", "app", "apps", "web", "portal", "admin", "info", "cn",
    "com", "net", "org", "www", "my", "mobile", "prime", "drive", "find", "findmy", "bank", "card",
    "connexion", "securite", "assistance", "compte", "paiement",
    "sesion", "cuenta", "seguridad", "verificar", "soporte", "pago", "facturacion",
];

/// Words that turn a brand mention in a display name into an explicit "I am this brand" claim.
const NAME_SERVICE_WORDS_ASCII: &[&str] = &[
    "support", "security", "service", "services", "team", "billing", "account", "accounts",
    "payment", "payments", "verify", "verification", "alert", "alerts", "notification",
    "notifications", "help", "helpdesk", "customer", "care", "center", "centre", "admin",
    "official", "id", "pay", "store", "cloud", "mail", "noreply",
    "assistance", "sécurité", "paiement", "facturation", "soporte", "seguridad", "pagos", "facturación",
];
const NAME_SERVICE_WORDS_CJK: &[&str] = &[
    "客服", "安全", "中心", "官方", "团队", "通知", "账单", "支持", "服务", "账户", "帐户", "账号",
    "帐号", "支付", "验证", "认证", "提醒", "系统", "管理员", "團隊", "帳單", "服務",
    "帳戶", "帳號", "驗證", "認證", "系統", "管理員", "サポート", "セキュリティ",
    "アカウント", "お支払い", "認証",
];

/// Click-tracking and link-rewriting services. A visible URL that differs from one of these
/// hrefs is normal newsletter / mail-gateway behaviour, not a deceptive link.
const LINK_REDIRECTOR_DOMAINS: &[&str] = &[
    "safelinks.protection.outlook.com",
    "urldefense.com",
    "urldefense.proofpoint.com",
    "protect-us.mimecast.com",
    "protect-eu.mimecast.com",
    "mimecastprotect.com",
    "sendgrid.net",
    "list-manage.com",
    "mandrillapp.com",
    "awstrack.me",
    "hubspotemail.net",
    "hubspotlinks.com",
    "sparkpostmail.com",
    "mailgun.org",
    "klclick.com",
    "exacttarget.com",
    "substack.com",
    "beehiiv.com",
    "sendcloud.net",
];

/// Extra evidence about the sender that the rules cannot derive from the message itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalysisContext {
    /// The user has already sent mail to this exact address, so identity heuristics
    /// (brand look-alikes, display-name claims, domain hygiene) are not applied to it.
    pub known_correspondent: bool,
}

pub fn is_privacy_relay_domain(domain: &str) -> bool {
    let clean = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    PRIVACY_RELAY_DOMAINS
        .iter()
        .any(|relay| clean == *relay || clean.ends_with(&format!(".{relay}")))
}

fn contains_keyword_with_boundary(haystack_lower: &str, kw_lower: &str) -> bool {
    if !kw_lower.is_ascii() {
        return haystack_lower.contains(kw_lower);
    }
    for (idx, _) in haystack_lower.match_indices(kw_lower) {
        let before_ok = haystack_lower[..idx]
            .chars()
            .next_back()
            .map(|c| !c.is_ascii_alphanumeric())
            .unwrap_or(true);
        let after_ok = haystack_lower[idx + kw_lower.len()..]
            .chars()
            .next()
            .map(|c| !c.is_ascii_alphanumeric())
            .unwrap_or(true);
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

static URL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"https?://[^\s<>"'()]+[^\s<>"'().,;!?]"#).unwrap());
static EMAIL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}").unwrap());
/// "alice@example.com via Some List" style names produced by mailing lists and helpdesks.
static VIA_NAME_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\bvia\b|\bon behalf of\b|通过|代表|转发").unwrap());

static DOMAIN_HEALTH_CACHE: Lazy<Mutex<HashMap<String, (Instant, DomainHealth)>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));

#[derive(Debug, Deserialize)]
struct DohResponse {
    #[serde(rename = "Status")]
    status: Option<u32>,
    #[serde(rename = "Answer")]
    answer: Option<Vec<DohAnswer>>,
}

#[derive(Debug, Deserialize)]
struct DohAnswer {
    #[serde(rename = "type")]
    rr_type: Option<u16>,
    data: Option<String>,
}

fn is_bidi_override(ch: char) -> bool {
    matches!(ch, '\u{202D}' | '\u{202E}')
}

fn is_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_zero_width(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{00AD}' | '\u{034F}'
    )
}

fn is_invisible_or_bidi(ch: char) -> bool {
    is_zero_width(ch) || is_bidi_control(ch)
}

/// Invisible characters are always deceptive inside an address. In a display name they are
/// only deceptive when they split a word ("Pay<ZWSP>Pal"): emoji sequences use ZWJ, Persian
/// and Indic names use ZWNJ, and sloppy encoders leave a BOM at the edges.
fn has_deceptive_invisibles(text: &str, strict: bool) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        if strict {
            if is_invisible_or_bidi(ch) {
                return true;
            }
            continue;
        }
        if is_bidi_override(ch) {
            return true;
        }
        if !is_zero_width(ch) {
            continue;
        }
        let prev = chars[..i].iter().rev().find(|c| !is_invisible_or_bidi(**c));
        let next = chars[i + 1..].iter().find(|c| !is_invisible_or_bidi(**c));
        if let (Some(p), Some(n)) = (prev, next) {
            if p.is_alphanumeric() && n.is_alphanumeric() && (p.is_ascii() || n.is_ascii()) {
                return true;
            }
        }
    }
    false
}

fn strip_invisibles(text: &str) -> String {
    text.chars().filter(|c| !is_invisible_or_bidi(*c)).collect()
}

fn split_email(email: &str) -> (String, String) {
    let trimmed = email.trim();
    if let Some((local, domain)) = trimmed.rsplit_once('@') {
        (local.to_string(), domain.trim().trim_end_matches('.').to_string())
    } else {
        (trimmed.to_string(), String::new())
    }
}

fn domain_matches_official(domain: &str, official: &str) -> bool {
    let d = domain.to_ascii_lowercase();
    let o = official.to_ascii_lowercase();
    d == o || d.ends_with(&format!(".{o}"))
}

fn matches_any_official(domain: &str, brand: &BrandEntry) -> bool {
    brand
        .official_domains
        .iter()
        .any(|off| domain_matches_official(domain, off))
}

/// Government sites, under a suffix that only authorities can register. Companies send people
/// there as a matter of course: to file a website, to pay a tax.
fn is_government_site(host: &str) -> bool {
    domain_matches_official(host.trim_end_matches('.'), "gov.cn")
}

fn brand_owning_domain(domain: &str) -> Option<&'static BrandEntry> {
    KNOWN_BRANDS.iter().find(|b| matches_any_official(domain, b))
}

fn fold_leet(input: &str) -> String {
    let skel: String = skeleton(input).collect();
    skel.to_ascii_lowercase()
        .replace("rn", "m")
        .replace("vv", "w")
        .chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | '!' => 'l',
            '3' => 'e',
            '4' => 'a',
            '5' => 's',
            '7' => 't',
            _ => c,
        })
        .collect()
}

pub fn organizational_domain(ascii_domain: &str) -> String {
    let clean = ascii_domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if is_ip_host(&clean) { return clean; }
    psl::domain_str(&clean).unwrap_or(&clean).to_owned()
}

fn registrable_label(domain: &str) -> String {
    organizational_domain(domain)
        .split('.')
        .next()
        .unwrap_or("")
        .to_string()
}

fn is_latin_like(c: char) -> bool {
    c.is_ascii() || matches!(c as u32, 0x00C0..=0x024F | 0x0300..=0x036F | 0x1E00..=0x1EFF)
}

/// Why a single domain label / mailbox name looks like deliberate script confusion.
/// Plain internationalised names (müller, 日本語, 中文) return `None`: one script, and they
/// do not collapse into an ASCII look-alike.
fn confusable_reason(label: &str) -> Option<&'static str> {
    if label.is_ascii() {
        return None;
    }
    if label.detect_restriction_level() > RestrictionLevel::HighlyRestrictive {
        return Some("混用了多种文字");
    }
    if label.chars().any(|c| !is_latin_like(c)) {
        let skel: String = skeleton(label).collect();
        if skel.is_ascii() {
            return Some("整段使用形似英文字母的其他文字");
        }
    }
    None
}

fn is_lure_affix(token: &str) -> bool {
    !token.is_empty()
        && (LURE_AFFIXES.contains(&token) || token.chars().all(|c| c.is_ascii_digit()))
}

/// Whether `kw` is a real token of the label rather than a substring of another word.
/// Returns `Some(true)` when it is combined with a phishing-style affix.
fn label_keyword_match(label: &str, kw: &str) -> Option<bool> {
    let tokens: Vec<&str> = label.split('-').filter(|t| !t.is_empty()).collect();
    let mut hit = false;
    let mut with_affix = false;
    for token in &tokens {
        if *token == kw {
            hit = true;
            continue;
        }
        let glued_prefix = token.strip_prefix(kw).map(is_lure_affix).unwrap_or(false);
        let glued_suffix = token.strip_suffix(kw).map(is_lure_affix).unwrap_or(false);
        if glued_prefix || glued_suffix {
            hit = true;
            with_affix = true;
        }
    }
    if !hit {
        return None;
    }
    if tokens.iter().any(|t| *t != kw && is_lure_affix(t)) {
        with_affix = true;
    }
    Some(with_affix)
}

struct KeywordHit {
    in_registrable: bool,
    with_affix: bool,
}

fn domain_keyword_hit(domain_lower: &str, kw: &str) -> Option<KeywordHit> {
    let org = organizational_domain(domain_lower);
    let reg_label = org.split('.').next().unwrap_or("");
    if let Some(with_affix) = label_keyword_match(reg_label, kw) {
        return Some(KeywordHit {
            in_registrable: true,
            with_affix,
        });
    }
    let sub = domain_lower
        .strip_suffix(org.as_str())
        .unwrap_or("")
        .trim_end_matches('.');
    for label in sub.split('.').filter(|l| !l.is_empty()) {
        if label_keyword_match(label, kw).is_some() {
            return Some(KeywordHit {
                in_registrable: false,
                with_affix: false,
            });
        }
    }
    None
}

fn contains_outside_exclusions(text_lower: &str, kw_lower: &str) -> bool {
    let mut cleaned = text_lower.to_string();
    for phrase in KEYWORD_EXCLUSIONS {
        cleaned = cleaned.replace(phrase, " ");
    }
    cleaned.contains(kw_lower)
}

struct CompiledOfficialDomain {
    raw: &'static str,
    needle: String,
    dot_needle: String,
    label: String,
    label_char_len: usize,
    folded_label: String,
}

struct CompiledKeyword {
    raw: &'static str,
    lower: String,
    is_ascii: bool,
}

struct CompiledBrand {
    entry: BrandEntry,
    officials_joined: String,
    officials: Vec<CompiledOfficialDomain>,
    keywords: Vec<CompiledKeyword>,
}

static COMPILED_BRANDS: Lazy<Vec<CompiledBrand>> = Lazy::new(|| {
    KNOWN_BRANDS
        .iter()
        .copied()
        .map(|entry| {
            let officials_joined = entry.official_domains.join(" / ");
            let officials = entry
                .official_domains
                .iter()
                .map(|&raw| {
                    let needle = format!("{raw}.");
                    let dot_needle = format!(".{raw}.");
                    let label = registrable_label(raw);
                    let label_char_len = label.chars().count();
                    let folded_label = fold_leet(&label);
                    CompiledOfficialDomain {
                        raw,
                        needle,
                        dot_needle,
                        label,
                        label_char_len,
                        folded_label,
                    }
                })
                .collect();
            let keywords = entry
                .keywords
                .iter()
                .map(|&raw| {
                    let lower = raw.to_lowercase();
                    let is_ascii = lower.is_ascii();
                    CompiledKeyword {
                        raw,
                        lower,
                        is_ascii,
                    }
                })
                .collect();
            CompiledBrand {
                entry,
                officials_joined,
                officials,
                keywords,
            }
        })
        .collect()
});

fn keyword_in_text_compiled(text_lower: &str, kw: &CompiledKeyword) -> bool {
    if kw.is_ascii {
        kw.lower.len() >= 4 && contains_keyword_with_boundary(text_lower, &kw.lower)
    } else {
        contains_outside_exclusions(text_lower, &kw.lower)
    }
}

fn keyword_in_text(text_lower: &str, kw: &str) -> bool {
    let kw_lower = kw.to_lowercase();
    if kw_lower.is_ascii() {
        kw_lower.len() >= 4 && contains_keyword_with_boundary(text_lower, &kw_lower)
    } else {
        contains_outside_exclusions(text_lower, &kw_lower)
    }
}

fn text_mentions_compiled_brand(text_lower: &str, brand: &CompiledBrand) -> bool {
    brand
        .keywords
        .iter()
        .any(|kw| keyword_in_text_compiled(text_lower, kw))
}

fn text_mentions_brand(text_lower: &str, brand: &BrandEntry) -> bool {
    brand.keywords.iter().any(|kw| keyword_in_text(text_lower, kw))
}

/// A near-miss spelling of an official label. Short labels have too many innocent
/// neighbours (mail/gmail, line/live, sigma/figma), so they are never matched on their own.
fn is_near_miss_with_len(candidate: &str, official_label: &str, len: usize) -> bool {
    if len < 5 || candidate.is_empty() || candidate == official_label {
        return false;
    }
    let max_dist = if len >= 8 { 2 } else { 1 };
    let cand_len = candidate.chars().count();
    if cand_len.abs_diff(len) > max_dist {
        return false;
    }
    damerau_levenshtein(candidate, official_label) <= max_dist
}

struct BrandSignal {
    brand: BrandEntry,
    id: &'static str,
    score: i32,
    severity: &'static str,
    detail: String,
    /// Soft signals depend on context and are skipped for addresses the user already knows.
    soft: bool,
}

fn domain_brand_signal(
    raw_domain: &str,
    ascii_domain: &str,
    unicode_domain: &str,
    claim_text_lower: &str,
) -> Option<BrandSignal> {
    if ascii_domain.is_empty() {
        return None;
    }
    let folded_domain = fold_leet(unicode_domain);
    let raw_label = registrable_label(ascii_domain);
    let folded_label = registrable_label(&folded_domain);
    let unicode_lower = unicode_domain.to_lowercase();

    let mut best: Option<BrandSignal> = None;
    let mut offer = |candidate: BrandSignal| {
        if best.as_ref().map(|b| candidate.score > b.score).unwrap_or(true) {
            best = Some(candidate);
        }
    };

    for compiled in COMPILED_BRANDS.iter() {
        let brand = &compiled.entry;
        if matches_any_official(ascii_domain, brand) {
            continue;
        }
        let officials = compiled.officials_joined.as_str();

        for off in &compiled.officials {
            // 1. Digit / homoglyph clone of the official name (paypa1.com, rnicrosoft.com).
            if off.label_char_len >= 4
                && raw_label != off.label
                && folded_label == off.folded_label
            {
                offer(BrandSignal {
                    brand: *brand,
                    id: "brand-lookalike",
                    score: 50,
                    severity: "danger",
                    detail: format!(
                        "发件域名 {raw_domain} 用形似字符拼出了 {} 的官方域名 {}，属于典型仿冒。",
                        brand.name, off.raw
                    ),
                    soft: false,
                });
            }

            // 2. Official domain used as a prefix of someone else's domain
            //    (icloud.com.verify-account.top).
            let rest = if let Some(rest) = ascii_domain.strip_prefix(off.needle.as_str()) {
                Some(rest)
            } else {
                ascii_domain
                    .find(off.dot_needle.as_str())
                    .map(|idx| &ascii_domain[idx + off.needle.len() + 1..])
            };
            if let Some(rest) = rest {
                let regional_suffix =
                    rest.len() == 2 && rest.chars().all(|c| c.is_ascii_alphabetic());
                if !rest.is_empty() && !regional_suffix {
                    offer(BrandSignal {
                        brand: *brand,
                        id: "brand-official-prefix",
                        score: 50,
                        severity: "danger",
                        detail: format!(
                            "发件域名 {raw_domain} 把 {} 的官方域名 {} 放在前面做伪装，真实归属是 {}。",
                            brand.name,
                            off.raw,
                            organizational_domain(ascii_domain)
                        ),
                        soft: false,
                    });
                }
            }

            // 3. Near-miss spelling, only when the mail itself claims to be that brand.
            if is_near_miss_with_len(&raw_label, &off.label, off.label_char_len)
                || (folded_label != raw_label
                    && is_near_miss_with_len(&folded_label, &off.label, off.label_char_len))
            {
                let claims = text_mentions_compiled_brand(claim_text_lower, compiled)
                    || contains_keyword_with_boundary(claim_text_lower, &off.label);
                if claims {
                    offer(BrandSignal {
                        brand: *brand,
                        id: "brand-typosquat",
                        score: 50,
                        severity: "danger",
                        detail: format!(
                            "邮件自称 {}，但发件域名 {raw_domain} 只是与官方域名 {} 拼写相近，疑似拼写仿冒。",
                            brand.name, off.raw
                        ),
                        soft: true,
                    });
                }
            }
        }

        // 4. Brand word used as a real token of a non-official domain.
        for kw in &compiled.keywords {
            if !kw.is_ascii {
                if contains_outside_exclusions(&unicode_lower, &kw.lower) {
                    offer(BrandSignal {
                        brand: *brand,
                        id: "brand-domain_brand_keyword",
                        score: 50,
                        severity: "danger",
                        detail: format!(
                            "发件域名 {raw_domain} 含有品牌词 {}，并非 {} 官方域名（{officials}）。",
                            kw.raw, brand.name
                        ),
                        soft: false,
                    });
                }
                continue;
            }
            if kw.raw.len() < 4 {
                continue;
            }
            let plain = domain_keyword_hit(ascii_domain, kw.raw);
            let obfuscated = if plain.is_none() {
                domain_keyword_hit(&folded_domain, kw.raw)
            } else {
                None
            };
            let (hit, is_obfuscated) = match (plain, obfuscated) {
                (Some(h), _) => (h, false),
                (None, Some(h)) => (h, true),
                (None, None) => continue,
            };
            let strong = is_obfuscated || (hit.in_registrable && hit.with_affix);
            if strong {
                offer(BrandSignal {
                    brand: *brand,
                    id: "brand-domain_brand_keyword",
                    score: 50,
                    severity: "danger",
                    detail: format!(
                        "发件域名 {raw_domain} 把品牌词 {} 与登录 / 验证类词汇拼在一起，并非 {} 官方域名（{officials}）。",
                        kw.raw, brand.name
                    ),
                    soft: false,
                });
            } else if kw.raw.len() >= 5 {
                offer(BrandSignal {
                    brand: *brand,
                    id: "brand-domain-mention",
                    score: 26,
                    severity: "warn",
                    detail: format!(
                        "发件域名 {raw_domain} 含有品牌词 {}，但不在已知的 {} 官方域名（{officials}）之内，请留意是否为第三方。",
                        kw.raw, brand.name
                    ),
                    soft: true,
                });
            }
        }
    }

    best
}

/// Does the display name present itself as a known brand? Returns `(brand, explicit)` where
/// `explicit` means the name is the bare brand or pairs it with a service word.
fn display_name_claim(name_lower: &str, ascii_domain: &str) -> Option<(BrandEntry, bool)> {
    if name_lower.is_empty() {
        return None;
    }
    let ascii_tokens: Vec<&str> = name_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    let first_word = ascii_tokens.iter().copied().find(|t| *t != "the");
    let has_service_word = name_lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|t| NAME_SERVICE_WORDS_ASCII.contains(&t))
        || NAME_SERVICE_WORDS_CJK.iter().any(|w| name_lower.contains(w));

    let mut weak: Option<BrandEntry> = None;
    for compiled in COMPILED_BRANDS.iter() {
        let brand = &compiled.entry;
        if matches_any_official(ascii_domain, brand) {
            continue;
        }
        for kw in &compiled.keywords {
            if !keyword_in_text_compiled(name_lower, kw) {
                continue;
            }
            if GENERIC_NAME_KEYWORDS.contains(&kw.lower.as_str())
                && first_word != Some(kw.lower.as_str())
            {
                continue;
            }
            if name_lower.trim() == kw.lower || has_service_word {
                return Some((*brand, true));
            }
            weak.get_or_insert(*brand);
        }
    }
    weak.map(|b| (b, false))
}

#[derive(Debug, Clone)]
pub struct ExtractedLink {
    pub href: String,
    pub display: String,
    pub host: String,
}

struct ParsedLink {
    link: ExtractedLink,
    url: Url,
}

/// Inspect the same HTML body the reader displays. Provider previews and text/plain
/// alternatives may omit entire paragraphs. Keep links in quoted material guarded on click.
fn inspect_body_from_doc(
    html_doc: Option<dom_query::Document>,
    plain: &str,
) -> (String, Vec<ParsedLink>) {
    let mut links = Vec::new();
    let mut seen = HashSet::new();
    let mut add_link = |href: &str, display: &str| {
        if let Ok(url) = Url::parse(href) {
            if let Some(host) = url.host_str() {
                if seen.insert((url.as_str().to_owned(), display.to_owned())) {
                    links.push(ParsedLink {
                        link: ExtractedLink {
                            href: url.as_str().into(),
                            display: display.into(),
                            host: host.into(),
                        },
                        url,
                    });
                }
            }
        }
    };
    let mut text = plain.to_string();
    let mut bare_text = None;
    if let Some(mut document) = html_doc {
        document.select("head, script, style, template").remove();
        let mut visible = document.formatted_text();
        const QUOTES: &str = "blockquote, .gmail_quote, .yahoo_quoted";
        if !document.select(QUOTES).is_empty() && is_safety_advisory(&visible) {
            let authored = document.clone();
            authored.select(QUOTES).remove();
            let authored_text = authored.formatted_text();
            if is_safety_advisory(&authored_text) {
                document = authored;
                visible = authored_text;
            }
        }
        let anchors = document.select("a[href], area[href]");
        for link in anchors.iter() {
            let href = link.attr_or("href", "");
            let label = link.text();
            let alt = link
                .attr("alt")
                .or_else(|| link.select("img[alt]").attr("alt"));
            let display = if label.trim().is_empty() {
                alt.as_deref().unwrap_or(&href)
            } else {
                label.trim()
            };
            add_link(href.trim(), display);
        }
        if !visible.trim().is_empty() {
            text = visible.to_string();
            if !anchors.is_empty() {
                // A URL printed on a button is its label, not a second navigable URL.
                anchors.remove();
                bare_text = Some(document.formatted_text().to_string());
            }
        }
    }
    let unquoted = |value: &str| {
        value
            .lines()
            .filter(|line| !line.trim_start().starts_with('>'))
            .collect::<Vec<_>>()
            .join("\n")
    };
    if text.lines().any(|line| line.trim_start().starts_with('>')) {
        let authored = unquoted(&text);
        if is_safety_advisory(&authored) {
            text = authored;
            bare_text = bare_text.as_deref().map(unquoted);
        }
    }
    for url in URL_RE.find_iter(bare_text.as_deref().unwrap_or(&text)) {
        add_link(url.as_str(), url.as_str());
    }
    (text, links)
}

fn inspect_body(html: &str, plain: &str) -> (String, Vec<ExtractedLink>) {
    let doc = (!html.trim().is_empty()).then(|| dom_query::Document::from(html));
    let (text, links) = inspect_body_from_doc(doc, plain);
    (text, links.into_iter().map(|item| item.link).collect())
}

fn is_safety_advisory(text: &str) -> bool {
    let lower = text.to_lowercase().replace('’', "'");
    lower.lines().any(|line| {
        line.contains("phishing example")
            || (phrases::matches(line, &phrases::ADVISORY_ACTION)
                && phrases::matches(line, &phrases::ADVISORY_CONTEXT))
    })
}

pub fn extract_links(html: &str, text: &str) -> Vec<ExtractedLink> {
    inspect_body(html, text).1
}

fn parse_ip_host(host: &str) -> Option<std::net::IpAddr> {
    host.trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<std::net::IpAddr>()
        .ok()
}

fn is_ip_host(host: &str) -> bool {
    parse_ip_host(host).is_some()
}

/// Intranet / loopback addresses: routers, NAS boxes, dashboards. Not reachable phishing hosts.
fn is_non_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || (o[0] == 100 && (o[1] & 0xC0) == 64)
        }
        std::net::IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xFE00) == 0xFC00
                || (first & 0xFFC0) == 0xFE80
        }
    }
}

/// Addresses an automatic request from this computer may reach. Besides the intranet ranges
/// above, this excludes multicast, documentation, benchmarking and reserved space, and IPv4
/// addresses wrapped in IPv6.
pub(crate) fn is_public_address(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    if is_non_public_ip(ip) || ip.is_multicast() {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_broadcast()
                || v4.is_documentation()
                || o[0] == 0
                || o[0] >= 240
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] & 0xFE) == 18))
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            v6.to_ipv4().is_none()
                && s[0] != 0x2002
                && !(s[0] == 0x0064 && s[1] == 0xff9b)
                && !(s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

fn host_org(host: &str) -> String {
    if is_ip_host(host) {
        host.to_ascii_lowercase()
    } else {
        organizational_domain(host)
    }
}

/// Visible URLs that point at an account / sign-in surface, the pages phishing imitates.
fn looks_like_signin_url(display_url_lower: &str) -> bool {
    [
        "login", "signin", "sign-in", "logon", "verify", "verif", "account", "secure", "auth",
        "password", "passwd", "billing", "payment", "wallet", "appleid", "unlock", "recover",
        "confirm", "connexion", "securite", "compte", "paiement", "sesion", "sesi%c3%b3n",
        "cuenta", "seguridad", "pago", "ログイン", "アカウント", "登入", "登录",
    ]
    .iter()
    .any(|w| display_url_lower.contains(w))
}

fn gateway(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    if destination_keys(url).is_some() {
        return true;
    }
    if domain_matches_official(host, "sendgrid.net") {
        return url.path().starts_with("/ls/click");
    }
    if domain_matches_official(host, "list-manage.com") {
        return url.path() == "/track/click";
    }
    if domain_matches_official(host, "mailgun.org") {
        return url.path().starts_with("/c/");
    }
    if domain_matches_official(host, "substack.com") || domain_matches_official(host, "beehiiv.com")
    {
        return url.path().starts_with("/redirect/") || url.path().starts_with("/app-link/");
    }
    LINK_REDIRECTOR_DOMAINS
        .iter()
        .any(|d| domain_matches_official(host, d))
}

fn destination_keys(url: &Url) -> Option<&'static [&'static str]> {
    let host = url.host_str()?;
    if domain_matches_official(host, "safelinks.protection.outlook.com") {
        Some(&["url"])
    } else if matches!(host, "www.google.com" | "google.com") && url.path() == "/url" {
        Some(&["url", "q"])
    } else {
        None
    }
}

/// Extract an explicit destination without following the link or changing what opens.
fn embedded_target(url: &Url) -> Option<Url> {
    let keys = destination_keys(url)?;
    let mut destinations = url
        .query_pairs()
        .filter(|(key, _)| keys.contains(&key.as_ref()));
    let target = Url::parse(destinations.next()?.1.as_ref()).ok()?;
    (destinations.next().is_none() && matches!(target.scheme(), "https" | "http")).then_some(target)
}

fn displayed_url(label: &str) -> Option<Url> {
    let label = label.trim();
    let value = if label.starts_with("https://") || label.starts_with("http://") {
        Url::parse(label).ok()?
    } else if label.contains('.') && !label.contains(char::is_whitespace) && !label.contains('@') {
        Url::parse(&format!("https://{label}")).ok()?
    } else {
        return None;
    };
    value.host_str()?;
    Some(value)
}

fn sensitive_link(label: &str) -> bool {
    let text = label.to_lowercase();
    if displayed_url(&text).is_some() {
        return looks_like_signin_url(&text);
    }
    phrases::SENSITIVE_LINKS
        .iter()
        .any(|word| contains_keyword_with_boundary(&text, word))
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreview {
    pub host: String,
    pub site: String,
    pub via: Option<String>,
    pub unknown_destination: bool,
}

pub fn link_preview(url: &Url) -> LinkPreview {
    let decoded = embedded_target(url);
    let target = decoded.as_ref().unwrap_or(url);
    let host = target.host_str().unwrap_or(target.path()).to_owned();
    let via = gateway(url).then(|| url.host_str().unwrap_or_default().to_owned());
    let unknown_destination = via.is_some() && (decoded.is_none() || gateway(target));
    let site = if target.scheme() == "mailto" {
        host.clone()
    } else {
        host_org(&host)
    };
    LinkPreview {
        site,
        host,
        via,
        unknown_destination,
    }
}

/// Inspect the destination and label as rendered, including unsubscribe links outside the body.
pub fn link_open_warning(url: &Url, display: &str) -> Option<&'static str> {
    if url.scheme() == "mailto" {
        let label = display.trim();
        if url
            .query_pairs()
            .any(|(key, _)| key.eq_ignore_ascii_case("cc") || key.eq_ignore_ascii_case("bcc"))
        {
            return Some("这个邮件链接还指定了抄送或密送地址。");
        }
        if label.contains('@')
            && !label.contains(char::is_whitespace)
            && !label.eq_ignore_ascii_case(url.path())
        {
            return Some("链接显示的邮箱与实际收件地址不同。");
        }
        return None;
    }
    let decoded = embedded_target(url);
    for hop in std::iter::once(url).chain(decoded.as_ref()) {
        if let Some(reason) = unusual_target(hop) {
            return Some(reason);
        }
    }
    let target = decoded.as_ref().unwrap_or(url);
    if gateway(target) {
        if destination_keys(url).is_some() {
            return Some("无法从这个中转链接确认最终网站。");
        }
        return sensitive_link(display).then_some("这个敏感操作经过中转，最终网站尚未确认。");
    }
    if target.scheme() == "http"
        && (sensitive_link(display) || looks_like_signin_url(target.path()))
    {
        return Some("这个敏感操作通过未加密的 HTTP 地址打开。");
    }
    if let Some(shown) = displayed_url(display) {
        if host_org(shown.host_str()?) != host_org(target.host_str()?) {
            return Some("链接文字显示的网站与实际打开的网站不同。");
        }
    }
    None
}

fn unusual_target(url: &Url) -> Option<&'static str> {
    let host = url.host_str().unwrap_or_default();
    if !url.username().is_empty() || url.password().is_some() {
        return Some("这个网址在域名前包含身份信息，请核对真正的目标网站。");
    }
    if parse_ip_host(host).is_some_and(|ip| !is_non_public_ip(ip)) {
        return Some("这个链接直接指向公网 IP 地址。");
    }
    if host.contains("xn--")
        && idna::domain_to_unicode(host)
            .0
            .split('.')
            .any(|label| confusable_reason(label).is_some())
    {
        return Some("目标域名包含容易与其他字母混淆的字符。");
    }

    None
}

pub fn brand_action_warning(
    url: &Url,
    display: &str,
    from: &crate::models::Participant,
) -> Option<&'static str> {
    if !sensitive_link(display) || url.scheme() == "mailto" {
        return None;
    }
    let sender = split_email(&from.email).1;
    let brand = brand_owning_domain(&sender).copied().or_else(|| {
        display_name_claim(&from.name.to_lowercase(), &sender)
            .and_then(|(b, explicit)| explicit.then_some(b))
    })?;
    let decoded = embedded_target(url);
    let target = decoded.as_ref().unwrap_or(url);
    if gateway(target) {
        return Some("敏感操作通过中转链接打开，最终网站尚未确认。");
    }
    let host = target.host_str()?;
    (!matches_any_official(host, &brand) && !is_government_site(host))
        .then_some("这个登录或付款操作的目标网站与邮件所示品牌不同。")
}

pub fn attachment_open_warning(filename: &str, mime: &str) -> Option<&'static str> {
    attachment_warning(filename, mime).map(|(reason, _)| reason)
}

// Opening an interactive file always requires confirmation. A vector image alone only
// merits an attachment-level warning.
fn attachment_warning(filename: &str, mime: &str) -> Option<(&'static str, bool)> {
    if has_deceptive_invisibles(filename, true) {
        return Some(("文件名含有会影响显示顺序或隐藏内容的字符。", true));
    }
    let ext = filename
        .trim_end_matches([' ', '.'])
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "exe"
            | "com"
            | "msi"
            | "msp"
            | "mst"
            | "scr"
            | "bat"
            | "cmd"
            | "ps1"
            | "sh"
            | "bash"
            | "zsh"
            | "command"
            | "app"
            | "pkg"
            | "dmg"
            | "workflow"
            | "scpt"
            | "applescript"
            | "jar"
            | "js"
            | "jse"
            | "vbs"
            | "vbe"
            | "wsf"
            | "hta"
            | "lnk"
            | "url"
            | "webloc"
            | "desktop"
            | "reg"
            | "apk"
            | "mobileconfig"
            | "iso"
    ) || matches!(
        mime.as_str(),
        "application/x-msdownload"
            | "application/x-dosexec"
            | "application/x-msi"
            | "application/x-executable"
            | "application/x-sh"
            | "application/x-shellscript"
            | "application/javascript"
            | "text/javascript"
            | "application/java-archive"
            | "application/vnd.microsoft.portable-executable"
            | "application/x-apple-diskimage"
    ) {
        return Some(("这个文件可能运行程序、安装软件或更改系统设置。", true));
    }
    if matches!(
        ext.as_str(),
        "docm" | "dotm" | "xlsm" | "xltm" | "xlam" | "xlsb" | "pptm" | "potm" | "ppam" | "ppsm"
    ) || mime.contains("macroenabled")
    {
        return Some(("这个 Office 文件可以包含宏。", true));
    }
    if matches!(ext.as_str(), "html" | "htm" | "xhtml")
        || matches!(mime.as_str(), "text/html" | "application/xhtml+xml")
    {
        return Some(("这个附件是可包含交互内容的网页。", true));
    }
    if matches!(ext.as_str(), "svg" | "svgz") || mime == "image/svg+xml" {
        return Some(("这个矢量图附件可以包含交互内容。", false));
    }
    None
}

pub fn attachment_content_warning(prefix: &[u8]) -> Option<&'static str> {
    let executable = prefix.starts_with(b"MZ")
        || prefix.starts_with(b"\x7fELF")
        || prefix.starts_with(b"#!")
        || matches!(
            prefix.get(..4),
            Some(
                [0xfe, 0xed, 0xfa, 0xce]
                    | [0xce, 0xfa, 0xed, 0xfe]
                    | [0xfe, 0xed, 0xfa, 0xcf]
                    | [0xcf, 0xfa, 0xed, 0xfe]
                    | [0xca, 0xfe, 0xba, 0xbe]
                    | [0xbe, 0xba, 0xfe, 0xca]
                    | [0xca, 0xfe, 0xba, 0xbf]
                    | [0xbf, 0xba, 0xfe, 0xca]
            )
        );
    executable.then_some("文件内容带有可执行程序或脚本的标记，请核对文件来源。")
}

pub fn analyze_deterministic(msg: &MessageDetail, domain_health: DomainHealth) -> SecurityAnalysis {
    analyze_with_context(msg, domain_health, AnalysisContext::default())
}

pub fn analyze_and_scan_trackers(
    msg: &MessageDetail,
    domain_health: DomainHealth,
    ctx: AnalysisContext,
) -> (SecurityAnalysis, crate::privacy::TrackerScanResult) {
    let html_doc = (!msg.html_body.trim().is_empty())
        .then(|| dom_query::Document::from(msg.html_body.as_str()));
    let trackers = match (&html_doc, msg.html_body.as_bytes().contains(&b'<')) {
        (Some(doc), true) => crate::privacy::scan_trackers_in_doc(doc),
        (None, true) => crate::privacy::scan_trackers(&msg.html_body),
        (_, false) => crate::privacy::TrackerScanResult {
            count: 0,
            vendors: Vec::new(),
        },
    };
    let analysis = analyze_with_context_and_doc(msg, domain_health, ctx, html_doc);
    (analysis, trackers)
}

pub fn analyze_with_context(
    msg: &MessageDetail,
    domain_health: DomainHealth,
    ctx: AnalysisContext,
) -> SecurityAnalysis {
    let html_doc = (!msg.html_body.trim().is_empty())
        .then(|| dom_query::Document::from(msg.html_body.as_str()));
    analyze_with_context_and_doc(msg, domain_health, ctx, html_doc)
}

fn analyze_with_context_and_doc(
    msg: &MessageDetail,
    domain_health: DomainHealth,
    ctx: AnalysisContext,
    html_doc: Option<dom_query::Document>,
) -> SecurityAnalysis {
    let now = Utc::now().timestamp_millis();
    let mut findings: Vec<SecurityFinding> = Vec::new();
    let mut score: i32 = 0;
    // Identity heuristics only make sense for senders the user has not corresponded with.
    let check_identity = !ctx.known_correspondent;

    let (local, raw_domain) = split_email(&msg.from.email);
    let idna_result = if raw_domain.is_empty() {
        Ok(String::new())
    } else {
        idna::domain_to_ascii(&raw_domain)
    };
    let idna_failed = idna_result.is_err();
    let ascii_domain = idna_result
        .unwrap_or_else(|_| raw_domain.clone())
        .to_ascii_lowercase();
    let unicode_domain = if idna_failed || ascii_domain.is_empty() {
        raw_domain.to_lowercase()
    } else {
        idna::domain_to_unicode(&ascii_domain).0
    };
    let sender_org = organizational_domain(&ascii_domain);
    let is_idn = ascii_domain.starts_with("xn--") || ascii_domain.contains(".xn--");

    let mut domain_health = domain_health;
    if domain_health.domain.is_empty() {
        domain_health.domain = raw_domain.clone();
    }
    if is_idn {
        domain_health.punycode = Some(ascii_domain.clone());
    }

    let display_name = strip_invisibles(&msg.from.name).trim().to_string();
    // An address quoted inside a helpdesk display name is not a second brand claim.
    let name_lower = EMAIL_RE.replace_all(&display_name, " ").trim().to_lowercase();
    let claim_text_lower = format!("{} {}", name_lower, msg.subject).to_lowercase();

    // 1. Check email syntax & invisible chars
    if raw_domain.is_empty() || !raw_domain.contains('.') {
        score += 35;
        findings.push(SecurityFinding {
            id: "sender-malformed".into(),
            category: "sender".into(),
            severity: "danger".into(),
            title: "发件人邮箱格式异常".into(),
            detail: format!("地址 {} 缺少合法域名部分。", msg.from.email),
        });
    }

    if has_deceptive_invisibles(&msg.from.name, false)
        || has_deceptive_invisibles(&msg.from.email, true)
    {
        score += 45;
        findings.push(SecurityFinding {
            id: "invisible-chars".into(),
            category: "homoglyph".into(),
            severity: "danger".into(),
            title: "检测到不可见零宽 / 控制字符伪装".into(),
            detail: "发件人字段隐藏了不可见控制字符（如 U+200B / U+202E），用于混淆核对。".into(),
        });
    }

    // Script confusion is judged per label: müller.de or 日本語.jp are ordinary
    // internationalised domains, аpple.com (Cyrillic а) is not.
    let mut confusions: Vec<String> = Vec::new();
    for label in unicode_domain.split('.').filter(|l| !l.is_empty()) {
        if let Some(reason) = confusable_reason(label) {
            confusions.push(format!("域名段 {label} {reason}"));
        }
    }
    if let Some(reason) = confusable_reason(&local) {
        confusions.push(format!("邮箱前缀 {local} {reason}"));
    }
    if idna_failed && !raw_domain.is_ascii() {
        confusions.push("域名不符合国际化域名规范".into());
    }

    if !confusions.is_empty() {
        score += 50;
        let skel_local: String = skeleton(&local).collect();
        let skel_dom: String = skeleton(&unicode_domain).collect();
        findings.push(SecurityFinding {
            id: "homoglyph-email".into(),
            category: "homoglyph".into(),
            severity: "danger".into(),
            title: "相似字 / 同形字伪装".into(),
            detail: format!(
                "地址 {} 存在相似字伪装（{}），视觉上等同于 {}@{}。",
                msg.from.email,
                confusions.join("；"),
                skel_local,
                skel_dom
            ),
        });
    } else if is_idn || !local.is_ascii() {
        findings.push(SecurityFinding {
            id: "idn-sender".into(),
            category: "sender".into(),
            severity: "info".into(),
            title: "国际化域名 / 地址".into(),
            detail: format!(
                "地址 {} 使用了非英文字符，字符集单一，未发现相似字混淆。",
                msg.from.email
            ),
        });
    }

    // 2. Display name carrying somebody else's email address
    if let Some(m) = EMAIL_RE.find(&display_name) {
        let embedded = m.as_str().to_lowercase();
        let (_, emb_dom) = split_email(&embedded);
        let emb_org = organizational_domain(&emb_dom);
        let relayed = VIA_NAME_RE.is_match(&display_name);
        if !emb_dom.is_empty() && emb_org != sender_org && !relayed {
            let recipient_orgs: HashSet<String> = msg
                .to
                .iter()
                .chain(msg.cc.iter())
                .map(|p| organizational_domain(&split_email(&p.email).1))
                .filter(|d| !d.is_empty())
                .collect();
            let impersonates =
                brand_owning_domain(&emb_dom).is_some() || recipient_orgs.contains(&emb_org);
            if impersonates && m.as_str() == display_name {
                score += 45;
                findings.push(SecurityFinding {
                    id: "display-embedded-email".into(),
                    category: "sender".into(),
                    severity: "danger".into(),
                    title: "显示名称嵌入虚假邮箱".into(),
                    detail: format!("显示名称伪装为 {embedded}，实际发信域为 {raw_domain}。"),
                });
            } else if check_identity {
                findings.push(SecurityFinding {
                    id: "display-embedded-address".into(),
                    category: "sender".into(),
                    severity: "info".into(),
                    title: "显示名称里带有另一个邮箱".into(),
                    detail: format!(
                        "显示名称中的 {embedded} 与实际发信域 {raw_domain} 不一致，常见于代发 / 工单系统，也可能是伪装。"
                    ),
                });
            }
        }
    }

    // 3. Brand impersonation & typosquatting
    let domain_signal = domain_brand_signal(&raw_domain, &ascii_domain, &unicode_domain, &claim_text_lower)
        .filter(|sig| check_identity || !sig.soft);
    // Privacy-relay forwarders (Apple Hide My Email, DuckDuckGo, Firefox Relay) legitimately
    // keep the original sender's brand name while rewriting the From domain.
    let name_claim = if is_privacy_relay_domain(&ascii_domain) {
        None
    } else {
        display_name_claim(&name_lower, &ascii_domain)
    };

    if let Some(sig) = domain_signal {
        let mut detail = sig.detail;
        let mut weight = sig.score;
        // Only an explicit claim ("Apple Support", bare "PayPal") corroborates; a name that
        // merely shares a word with the domain ("Apple Rubber Co") does not.
        let name_agrees = name_claim
            .as_ref()
            .map(|(brand, explicit)| *explicit && brand.name == sig.brand.name)
            .unwrap_or(false);
        if name_agrees {
            weight += 15;
            detail.push_str(&format!("显示名称“{display_name}”同时自称该品牌。"));
        }
        score += weight;
        findings.push(SecurityFinding {
            id: sig.id.into(),
            category: "sender".into(),
            severity: sig.severity.into(),
            title: if sig.severity == "danger" {
                format!("仿冒「{}」", sig.brand.name)
            } else {
                format!("域名提及「{}」", sig.brand.name)
            },
            detail,
        });
    } else if let (Some((brand, explicit)), true) = (name_claim, check_identity) {
        let describes_partner = [
            "授权服务", "授权维修", "授权经销", "authorized service", "authorised service",
            "authorized repair", "authorized reseller", "authorised reseller", "certified partner",
        ]
        .iter()
        .any(|phrase| name_lower.contains(phrase));
        if explicit && !describes_partner {
            score += 40;
            findings.push(SecurityFinding {
                id: "brand-display_name_spoof".into(),
                category: "sender".into(),
                severity: "danger".into(),
                title: format!("仿冒「{}」", brand.name),
                detail: format!(
                    "显示名称“{display_name}”宣称来自 {}，但真实发件域名为 {raw_domain}。",
                    brand.name
                ),
            });
        } else {
            findings.push(SecurityFinding {
                id: "brand-display-name-mention".into(),
                category: "sender".into(),
                severity: "info".into(),
                title: format!("显示名称提及「{}」", brand.name),
                detail: format!(
                    "显示名称“{display_name}”含有 {} 的品牌词，而发件域名 {raw_domain} 不属于该品牌；若对方自称官方请谨慎。",
                    brand.name
                ),
            });
        }
    }

    // Registration patterns are weak context. Published DNS records never score a message.
    if check_identity && ascii_domain.rsplit('.').next().is_some_and(|tld| HIGH_RISK_TLDS.contains(&tld)) {
        score += 8;
        findings.push(SecurityFinding {
            id: "domain-suffix".into(),
            category: "domain".into(),
            severity: "info".into(),
            title: "发件域名后缀".into(),
            detail: format!("{raw_domain} 使用滥用较常见的后缀，仍需结合本封邮件的其他证据。"),
        });
    }

    // 5. Link inspection (mismatch, raw IP, look-alike IDN)
    let (body_text, links) = inspect_body_from_doc(html_doc, &msg.text_body);
    let mut flagged_link_mismatch = false;
    let mut flagged_link_rewrite = false;
    let mut flagged_ip_link = false;
    let mut flagged_homoglyph_link = false;
    // A List-Unsubscribe header marks bulk mail, where click-tracking rewrites are routine.
    let is_bulk_mail = msg
        .list_unsubscribe
        .as_deref()
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);

    let mut flagged_brand_action = false;
    for item in &links {
        let original = &item.link;
        let url = &item.url;
        let decoded = embedded_target(url);
        let resolved = decoded.as_ref().and_then(|target| Some(ExtractedLink {
            href: target.to_string(), host: target.host_str()?.into(), display: original.display.clone(),
        }));
        let link = resolved.as_ref().unwrap_or(original);
        if !flagged_brand_action && displayed_url(&link.display).is_none() {
            if let Some(reason) = brand_action_warning(url, &link.display, &msg.from) {
                flagged_brand_action = true;
                score += 38;
                findings.push(SecurityFinding {
                    id: "brand-action-target".into(), category: "link".into(),
                    severity: "warn".into(), title: "敏感操作的目标需要核实".into(),
                    detail: format!("{reason} 链接中的网站为 {}。", link.host),
                });
            }
        }
        if !flagged_ip_link {
            if let Some(ip) = parse_ip_host(&link.host) {
                if !is_non_public_ip(ip) {
                    flagged_ip_link = true;
                    let hidden = !link.display.contains(link.host.as_str());
                    if hidden {
                        score += 40;
                        findings.push(SecurityFinding {
                            id: "link-ip-host".into(),
                            category: "link".into(),
                            severity: "danger".into(),
                            title: "包含裸 IP 跳转链接".into(),
                            detail: format!(
                                "链接文字“{}”背后真实指向裸 IP {}（{}），正规机构不会通过 IP 链接要求登录验证。",
                                link.display, link.host, link.href
                            ),
                        });
                    } else {
                        score += 22;
                        findings.push(SecurityFinding {
                            id: "link-ip-visible".into(),
                            category: "link".into(),
                            severity: "warn".into(),
                            title: "正文含公网 IP 链接".into(),
                            detail: format!(
                                "正文直接给出了公网 IP 地址 {}（{}），常见于运维 / 设备通知，若要求登录请先核实。",
                                link.host, link.href
                            ),
                        });
                    }
                }
            }
        }

        // The visible text is itself a URL that points somewhere else
        let disp_lower = link.display.trim().to_lowercase();
        if !flagged_link_mismatch || !flagged_link_rewrite {
            if let Some(disp_url) = displayed_url(&link.display) {
                let disp_host = disp_url.host_str().unwrap_or("").to_ascii_lowercase();
                let disp_org = host_org(&disp_host);
                let href_org = host_org(&link.host);
                let differs = !disp_host.is_empty() && !link.host.is_empty() && disp_org != href_org;
                if gateway(decoded.as_ref().unwrap_or(url)) {
                    if differs && sensitive_link(&link.display) && !flagged_link_rewrite {
                        flagged_link_rewrite = true;
                        score += 25;
                        findings.push(SecurityFinding {
                            id: "link-display-rewrite".into(), category: "link".into(), severity: "warn".into(),
                            title: "敏感链接的最终网站未知".into(), detail: format!("文字显示为 {disp_host}，链接经过 {}。", link.host),
                        });
                    }
                } else if differs {
                    let via_sender = !sender_org.is_empty() && href_org == sender_org;
                    let disp_brand = brand_owning_domain(&disp_host);
                    let sender_is_that_brand = disp_brand
                        .map(|b| matches_any_official(&ascii_domain, b))
                        .unwrap_or(false);
                    // Newsletters wrap every link, including raw github.com / youtube.com
                    // URLs, in their ESP's click tracker. That is only tolerated when the
                    // shown URL is not a sign-in page and the mail does not pose as the brand.
                    let tracked_newsletter_link = is_bulk_mail
                        && !looks_like_signin_url(&disp_lower)
                        && !disp_brand
                            .map(|b| text_mentions_brand(&claim_text_lower, b))
                            .unwrap_or(false);

                    if disp_brand.is_some()
                        && !sender_is_that_brand
                        && !via_sender
                        && !tracked_newsletter_link
                    {
                        // Shows a protected brand's URL but lands on an unrelated third party.
                        if !flagged_link_mismatch {
                            flagged_link_mismatch = true;
                            score += 45;
                            findings.push(SecurityFinding {
                                id: "link-display-mismatch".into(),
                                category: "link".into(),
                                severity: "danger".into(),
                                title: "欺骗链接：显示网址与目标不符".into(),
                                detail: format!(
                                    "文字显示为 {disp_host}，实际将跳转至 {}。",
                                    link.href
                                ),
                            });
                        }
                    } else if !flagged_link_rewrite
                        && (disp_brand.is_some() || (!via_sender && !is_bulk_mail))
                    {
                        // Brand URL routed through the sender's own domain, or an ordinary
                        // URL wrapped by an unknown tracker: worth a note, not an alarm.
                        flagged_link_rewrite = true;
                        let weight = if disp_brand.is_some() && !sender_is_that_brand {
                            30
                        } else {
                            20
                        };
                        score += weight;
                        findings.push(SecurityFinding {
                            id: "link-display-rewrite".into(),
                            category: "link".into(),
                            severity: "warn".into(),
                            title: "链接经过跳转：显示网址与目标域名不同".into(),
                            detail: format!(
                                "文字显示为 {disp_host}，点击后先到 {}（{}）。多为点击统计跳转，输入账号密码前请确认最终网址。",
                                link.host, link.href
                            ),
                        });
                    }
                }
            }
        }

        if !flagged_homoglyph_link && (link.host.contains("xn--") || !link.host.is_ascii()) {
            let unicode_host = idna::domain_to_unicode(&link.host).0;
            let reason = unicode_host
                .split('.')
                .filter(|l| !l.is_empty())
                .find_map(confusable_reason);
            if let Some(reason) = reason {
                flagged_homoglyph_link = true;
                score += 35;
                findings.push(SecurityFinding {
                    id: "link-idn".into(),
                    category: "link".into(),
                    severity: "danger".into(),
                    title: "链接目标含相似字伪装域名".into(),
                    detail: format!(
                        "链接指向 {unicode_host}（{}），该域名{reason}，疑似仿冒。",
                        link.host
                    ),
                });
            }
        }
    }

    // 6. Social engineering urgency / credential harvest lure patterns
    let combined_text = format!("{} {}", msg.subject, body_text)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let requests_payment_change = phrases::matches(&combined_text, &phrases::PAYMENT_CHANGE);
    if requests_payment_change && !sender_org.is_empty() {
        if let Some(reply) = msg.reply_to.iter().flatten().find(|p| {
            let domain = split_email(&p.email).1;
            !domain.is_empty() && organizational_domain(&domain) != sender_org
        }) {
            score += 65;
            findings.push(SecurityFinding { id: "payment-reply-change".into(), category: "sender".into(),
                severity: "danger".into(), title: "变更收款账户并指定了其他回复域".into(),
                detail: format!("邮件从 {} 发出，要求变更收款账户，回复将发往 {}。请用已有联系方式核实。", msg.from.email, reply.email) });
        }
    }
    let has_urgency = phrases::matches(&combined_text, &phrases::URGENT);
    let asks_credentials = phrases::matches(&combined_text, &phrases::CREDENTIALS);

    if has_urgency && asks_credentials {
        score += 22;
        findings.push(SecurityFinding {
            id: "social-lure".into(),
            category: "content".into(),
            severity: "warn".into(),
            title: "正文提及时限和敏感事项".into(),
            detail: "邮件同时包含紧迫措辞和密码或付款相关词语，请结合实际请求核实。".into(),
        });
    }

    // A blank credential field plus a request to supply the fields is stronger than mentions
    // of passwords in an invoice or a security-awareness message.
    if has_urgency
        && phrases::matches(&combined_text, &phrases::FORM_REQUEST)
        && body_text.lines().any(|line| {
            line.trim_end().strip_suffix([':', '：']).is_some_and(|field| {
                phrases::CREDENTIAL_FIELDS.contains(&field.trim().to_lowercase().as_str())
            })
        })
    {
        score += 43;
        findings.push(SecurityFinding {
            id: "credential-fields".into(),
            category: "content".into(),
            severity: "warn".into(),
            title: "邮件要求填写密码或验证码".into(),
            detail: "正文在账户处置通知中要求提供资料，并列出了密码或验证码填写项。".into(),
        });
    }

    if let Some((att, (reason, flag_message))) = msg
        .attachments
        .iter()
        .filter_map(|a| attachment_warning(&a.filename, &a.mime_type).map(|warning| (a, warning)))
        .max_by_key(|(_, (_, flag_message))| *flag_message)
    {
        if flag_message {
            score += 38;
        }
        findings.push(SecurityFinding {
            id: "active-attachment".into(),
            category: "attachment".into(),
            severity: if flag_message { "warn" } else { "info" }.into(),
            title: if flag_message { "含需核实的附件" } else { "含交互型矢量图附件" }.into(),
            detail: format!("{}：{}", att.filename, reason),
        });
    }
    if findings
        .iter()
        .any(|f| f.category == "link" && f.severity == "danger")
    {
        score = score.max(38);
    }

    score = score.clamp(0, 100);
    let risk_level = if score >= 65 {
        "danger"
    } else if score >= 38 {
        "caution"
    } else {
        "safe"
    }
    .to_string();

    if ctx.known_correspondent {
        findings.push(SecurityFinding {
            id: "known-correspondent".into(),
            category: "sender".into(),
            severity: "info".into(),
            title: "往来联系人".into(),
            detail: format!(
                "你曾向 {} 发过邮件，已跳过品牌仿冒与域名配置类的推测性检查；链接与内容检查照常进行。",
                msg.from.email
            ),
        });
    }

    if findings.is_empty() {
        findings.push(SecurityFinding {
            id: "all-clear".into(),
            category: "sender".into(),
            severity: "info".into(),
            title: "未发现伪装或异常链接".into(),
            detail: format!("发件域名 {raw_domain} 字符集纯正，正文链接一致。"),
        });
    }

    let sender_flagged = |severity: &str| {
        findings.iter().any(|f| {
            f.severity == severity && matches!(f.category.as_str(), "sender" | "homoglyph")
        })
    };
    let sender_verdict = if sender_flagged("danger") {
        format!("发件人 {} 存在同形字混淆或品牌仿冒特征。", msg.from.email)
    } else if sender_flagged("warn") {
        format!("发件人 {} 存在部分异常信号，建议核实来源。", msg.from.email)
    } else {
        format!("发件人 {} 格式与字符集正常。", msg.from.email)
    };

    let domain_verdict = describe_domain_health(&domain_health);

    // Name the actual reasons instead of a fixed sentence that may not match the findings.
    let mut reasons: Vec<&str> = findings
        .iter()
        .filter(|f| f.severity == "danger")
        .map(|f| f.title.as_str())
        .collect();
    reasons.extend(
        findings
            .iter()
            .filter(|f| f.severity == "warn")
            .map(|f| f.title.as_str()),
    );
    reasons.truncate(2);
    let (summary, recommendation) = match risk_level.as_str() {
        "danger" => (
            format!("检测到高风险特征：{}。", reasons.join("、")),
            "切勿点击链接或输入密码与付款信息，建议直接移入垃圾邮件。",
        ),
        "caution" => (
            format!("存在需要核实的特征：{}。", reasons.join("、")),
            "建议通过官方网站独立核对，避免在邮件链接内操作。",
        ),
        _ => (
            "本封邮件的本地规则检查未发现明显风险。".to_string(),
            "涉及登录、付款或敏感资料时，请另行核实对方身份。",
        ),
    };

    SecurityAnalysis {
        message_id: msg.id.clone(),
        risk_level,
        score,
        summary,
        sender_verdict,
        domain_verdict,
        recommendation: recommendation.to_string(),
        findings,
        domain_health,
        ai_review: None,
        analyzed_at: now,
    }
}

pub(crate) fn describe_domain_health(health: &DomainHealth) -> String {
    if !health.checked_live {
        return "域名记录尚未取得，已完成本地规则检查。".into();
    }
    let mx = match health.has_mx {
        Some(true) => "已发布 MX",
        Some(false) => "未发布 MX",
        None => "MX 未知",
    };
    let spf = match health.has_spf {
        Some(true) => "已发布 SPF",
        Some(false) => "未发布 SPF",
        None => "SPF 未知",
    };
    format!("{}：{mx} · {spf}。", health.domain)
}

async fn doh_query(client: &reqwest::Client, name: &str, rr_type: &str) -> Option<DohResponse> {
    for resolver in ["https://cloudflare-dns.com/dns-query", "https://dns.google/resolve"] {
        let res = client
            .get(resolver)
            .timeout(Duration::from_secs(3))
            .query(&[("name", name), ("type", rr_type)])
            .header("Accept", "application/dns-json")
            .send()
            .await;
        if let Ok(resp) = res {
            if resp.status().is_success() {
                if let Ok(parsed) = resp.json::<DohResponse>().await {
                    // Only NOERROR (0) and NXDOMAIN (3) are real answers. SERVFAIL / REFUSED
                    // mean the resolver could not tell, which must not read as "record missing".
                    if matches!(parsed.status, Some(0) | Some(3)) {
                        return Some(parsed);
                    }
                }
            }
        }
    }
    None
}

/// Extract the `p=` policy of a DMARC record (`sp=` is the subdomain policy and is ignored).
fn parse_dmarc_policy(record: &str) -> Option<String> {
    let cleaned = record.replace("\" \"", "").replace('"', "").to_ascii_lowercase();
    if !cleaned.trim_start().starts_with("v=dmarc1") {
        return None;
    }
    for tag in cleaned.split(';') {
        if let Some((key, value)) = tag.split_once('=') {
            if key.trim() == "p" {
                return Some(match value.trim() {
                    "reject" => "reject".to_string(),
                    "quarantine" => "quarantine".to_string(),
                    _ => "none".to_string(),
                });
            }
        }
    }
    Some("none".to_string())
}

struct DnsProbe {
    has_mx: Option<bool>,
    has_spf: Option<bool>,
    dmarc_policy: Option<String>,
    /// `None` when the DMARC lookup itself failed.
    dmarc_found: Option<bool>,
}

async fn probe_single_dns(client: &reqwest::Client, domain: &str) -> DnsProbe {
    let dmarc_name = format!("_dmarc.{domain}");
    let (mx_res, txt_res, dmarc_res) = tokio::join!(
        doh_query(client, domain, "MX"),
        doh_query(client, domain, "TXT"),
        doh_query(client, &dmarc_name, "TXT"),
    );

    let has_mx = mx_res.map(|r| {
        r.answer
            .unwrap_or_default()
            .iter()
            .any(|a| a.rr_type == Some(15) && a.data.as_deref().map(|s| !s.is_empty()).unwrap_or(false))
    });

    let has_spf = txt_res.map(|r| {
        r.answer.unwrap_or_default().iter().any(|a| {
            a.data
                .as_deref()
                .map(|d| d.to_ascii_lowercase().contains("v=spf1"))
                .unwrap_or(false)
        })
    });

    let dmarc_answered = dmarc_res.is_some();
    let dmarc_policy = dmarc_res.and_then(|r| {
        r.answer
            .unwrap_or_default()
            .into_iter()
            .find_map(|a| parse_dmarc_policy(&a.data?))
    });
    let dmarc_found = if dmarc_answered {
        Some(dmarc_policy.is_some())
    } else {
        None
    };

    DnsProbe {
        has_mx,
        has_spf,
        dmarc_policy,
        dmarc_found,
    }
}

pub async fn probe_domain_health(raw_domain: &str) -> DomainHealth {
    let domain = raw_domain.trim().trim_end_matches('.').to_string();
    if domain.is_empty() || !domain.contains('.') {
        return DomainHealth {
            domain,
            ..Default::default()
        };
    }

    let Ok(ascii_domain) = idna::domain_to_ascii_strict(&domain) else {
        return DomainHealth { domain, ..Default::default() };
    };
    let ascii_domain = ascii_domain.to_ascii_lowercase();
    if is_ip_host(&ascii_domain) {
        return DomainHealth { domain, ..Default::default() };
    }
    let punycode = if ascii_domain != domain || ascii_domain.contains("xn--") {
        Some(ascii_domain.clone())
    } else {
        None
    };

    if let Ok(cache) = DOMAIN_HEALTH_CACHE.lock() {
        if let Some((ts, cached)) = cache.get(&ascii_domain) {
            if ts.elapsed() < Duration::from_secs(600) {
                return cached.clone();
            }
        }
    }

    let Ok(client) = crate::http::direct() else {
        return DomainHealth {
            domain,
            punycode,
            ..Default::default()
        };
    };

    let DnsProbe {
        has_mx,
        has_spf,
        dmarc_policy,
        dmarc_found,
    } = probe_single_dns(client, &ascii_domain).await;
    let checked_live = has_mx.is_some() || has_spf.is_some() || dmarc_found.is_some();

    let health = DomainHealth {
        domain,
        punycode,
        has_mx,
        has_spf,
        dmarc_policy,
        dmarc_found,
        checked_live,
    };

    if checked_live {
        if let Ok(mut cache) = DOMAIN_HEALTH_CACHE.lock() {
            cache.retain(|_, (ts, _)| ts.elapsed() < Duration::from_secs(600));
            if cache.len() >= 256 {
                if let Some(oldest) = cache.iter().min_by_key(|(_, (ts, _))| *ts).map(|(name, _)| name.clone()) {
                    cache.remove(&oldest);
                }
            }
            cache.insert(ascii_domain, (Instant::now(), health.clone()));
        }
    }

    health
}

pub(crate) async fn lookup_sender_domain(email: &str) -> DomainHealth {
    let (_, domain) = split_email(email);
    probe_domain_health(&domain).await
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::Participant;

    fn sample_msg(from_name: &str, from_email: &str, subject: &str, html: &str, text: &str) -> MessageDetail {
        MessageDetail {
            reply_to: Some(vec![]),
            security_analysis: None,
            id: "m-test".into(),
            thread_id: "th-test".into(),
            account_id: "acc-test".into(),
            remote_uid: None,
            rfc_message_id: "<test@example.com>".into(),
            subject: subject.into(),
            snippet: text.into(),
            from: Participant {
                name: from_name.into(),
                email: from_email.into(),
            },
            to: vec![],
            cc: vec![],
            bcc: vec![],
            date: 0,
            is_unread: true,
            is_starred: false,
            is_answered: false,
            is_sent: false,
            is_draft: false,
            is_spam: false,
            body_version: None,
            html_body: html.into(),
            text_body: text.into(),
            tracker_count: 0,
            tracker_vendors: vec![],
            otp_code: None,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            attachments: vec![],
            local_state: None,
        }
    }

    #[test]
    fn click_preview_and_confirmation_follow_the_visible_destination() {
        let url = |raw: &str| Url::parse(raw).unwrap();
        let safe = url("https://eu.safelinks.protection.outlook.com/?url=https%3A%2F%2Fdocs.example.org%2Fagenda");
        let preview = link_preview(&safe);
        assert_eq!(preview.host, "docs.example.org");
        assert_eq!(preview.site, "example.org");
        assert_eq!(
            preview.via.as_deref(),
            Some("eu.safelinks.protection.outlook.com")
        );
        assert!(!preview.unknown_destination);
        assert!(link_open_warning(&safe, "https://events.example.org/agenda").is_none());
        assert!(link_open_warning(&safe, "https://company.test/agenda").is_some());
        let unknown = url("https://substack.com/redirect/weekly");
        assert!(link_preview(&unknown).unknown_destination);
        assert!(link_open_warning(&unknown, "周刊全文").is_none());
        assert!(link_open_warning(&unknown, "Confirm attendance").is_none());
        assert!(link_open_warning(&unknown, "Sign in").is_some());
        assert!(link_open_warning(&url("http://portal.example.test/login"), "Sign in").is_some());
        assert!(link_open_warning(&url("http://portal.example.test/events"), "会议").is_none());
        assert!(link_open_warning(&unknown, "https://company.test/login").is_some());
        for raw in [
            "https://eu.safelinks.protection.outlook.com/?id=123",
            "https://www.google.com/url?q=https://docs.example.org&q=https://news.example.org",
            "https://www.google.com/url?q=https://substack.com/redirect/weekly",
        ] {
            assert!(link_preview(&url(raw)).unknown_destination);
            assert!(link_open_warning(&url(raw), "会议").is_some());
        }
        for (raw, label) in [
            (
                "https://alice.github.io/events",
                "https://bob.github.io/events",
            ),
            (
                "https://www.proofpoint.com/research",
                "https://news.example.org/article",
            ),
            ("https://203.0.113.8/notes", "会议日程"),
            ("https://аpple.test/", "账户"),
        ] {
            assert!(link_open_warning(&url(raw), label).is_some(), "{raw}");
        }
        let from = Participant {
            name: "Apple Support".into(),
            email: "notice@example.test".into(),
        };
        assert!(
            brand_action_warning(&url("https://apple.com/account"), "查看账单", &from).is_none()
        );
        assert!(brand_action_warning(&safe, "查看账单", &from).is_some());
        assert_eq!(
            link_preview(&url("mailto:help@example.test")).site,
            "help@example.test"
        );
    }

    #[test]
    fn detects_cyrillic_homoglyph_and_brand_spoofing() {
        let msg = sample_msg(
            "Apple ID 安全中心",
            "security@аpple-id-verify.xyz",
            "您的 Apple ID 将在 24 小时内冻结",
            r#"<a href="http://198.51.100.42/unlock">https://appleid.apple.com/verify</a>"#,
            "请立即验证您的 Apple ID 密码，否则永久冻结",
        );
        let res = analyze_deterministic(&msg, DomainHealth::default());
        assert_eq!(res.risk_level, "danger");
        assert!(res.score >= 70);
        assert!(res.findings.iter().any(|f| f.category == "homoglyph"));
        assert!(res.findings.iter().any(|f| f.id == "link-display-mismatch"));
        assert!(res.findings.iter().any(|f| f.id == "link-ip-host"));
    }

    #[test]
    fn detects_typosquatting_paypal() {
        let msg = sample_msg(
            "PayPal Billing",
            "service@paypa1.com",
            "Invoice overdue",
            "<p>Check your billing info</p>",
            "Check your billing info",
        );
        let res = analyze_deterministic(&msg, DomainHealth::default());
        assert_ne!(res.risk_level, "safe");
        assert!(res.findings.iter().any(|f| f.id.starts_with("brand-")));
    }

    #[test]
    fn passes_legitimate_stripe_notification() {
        let msg = sample_msg(
            "Stripe",
            "notifications@stripe.com",
            "Stripe 结算通知：$12,480.00 已发起打款",
            r#"<p>View payout in <a href="https://dashboard.stripe.com/payouts">Stripe Dashboard</a></p>"#,
            "Your payout of $12,480.00 is on the way.",
        );
        let res = analyze_deterministic(
            &msg,
            DomainHealth {
                domain: "stripe.com".into(),
                punycode: None,
                has_mx: Some(true),
                has_spf: Some(true),
                dmarc_policy: Some("reject".into()),
                dmarc_found: Some(true),
                checked_live: true,
            },
        );
        assert_eq!(res.risk_level, "safe");
        assert!(res.score < 25);
    }

    #[test]
    fn resolves_organizational_root_domains() {
        assert_eq!(
            organizational_domain("designengineering.substack.com"),
            "substack.com"
        );
        assert_eq!(organizational_domain("mail.icbc.com.cn"), "icbc.com.cn");
    }

    #[test]
    fn passes_apple_private_relay_tradingview() {
        let msg = sample_msg(
            "TradingView",
            "hello_at_tradingview_com_pq6fgx5q8x_700be9ad@privaterelay.appleid.com",
            "您的 Black Friday 优惠即将结束",
            r#"<a href="https://link-mi.tradingview.com/promo">把握机会</a>"#,
            "2026年最大的促销活动即将结束，高达80%折扣。",
        );
        let res = analyze_deterministic(
            &msg,
            DomainHealth {
                domain: "privaterelay.appleid.com".into(),
                punycode: None,
                has_mx: Some(true),
                has_spf: Some(true),
                dmarc_policy: Some("reject".into()),
                dmarc_found: Some(true),
                checked_live: true,
            },
        );
        assert_eq!(res.risk_level, "safe");
        assert!(res.score < 20);
        assert!(!res.findings.iter().any(|f| f.id.starts_with("brand-")));
    }

    #[test]
    fn passes_legitimate_enterprise_with_published_dns() {
        let msg = sample_msg(
            "致富证券",
            "donotreply@chiefgroup.com.hk",
            "[致富证券]您的卡券奖赏即将到期，请立即登入查看！",
            r#"<a href="https://www.chiefgroup.com.hk/rewards">查看奖赏</a>"#,
            "您的卡券即将过期，请尽快使用。",
        );
        let res = analyze_deterministic(
            &msg,
            DomainHealth {
                domain: "chiefgroup.com.hk".into(),
                punycode: None,
                has_mx: Some(true),
                has_spf: Some(true),
                dmarc_policy: Some("quarantine".into()),
                dmarc_found: Some(true),
                checked_live: true,
            },
        );
        assert_eq!(res.risk_level, "safe");
        assert!(res.score < 20);
    }

    fn healthy(domain: &str) -> DomainHealth {
        DomainHealth {
            domain: domain.into(),
            has_mx: Some(true),
            has_spf: Some(true),
            dmarc_policy: Some("quarantine".into()),
            dmarc_found: Some(true),
            checked_live: true,
            ..Default::default()
        }
    }

    fn run(name: &str, email: &str, subject: &str, html: &str, text: &str) -> SecurityAnalysis {
        let msg = sample_msg(name, email, subject, html, text);
        let domain = email.rsplit_once('@').map(|(_, d)| d).unwrap_or("");
        analyze_deterministic(&msg, healthy(domain))
    }

    #[test]
    fn multilingual_phishing_checks_credential_forms_and_sensitive_links() {
        for (language, form, normal_otp, sign_in, help_link, advisory) in [
            ("zh-CN", "账户将被永久冻结，请填写以下信息。\n密码：",
                "您的登录验证码是 052193。请勿向他人透露验证码。", "立即登录", "阅读帮助",
                "安全提醒：请勿点击以下钓鱼示例中的链接。"),
            ("zh-Hant", "帳戶即將永久凍結，請填寫以下資料。\n密碼：",
                "您的登入驗證碼為 052193。請勿將驗證碼告訴他人。", "確認付款方式", "閱讀說明",
                "安全提醒：請勿點擊以下可疑郵件中的連結。"),
            ("en", "Your account will be locked. Provide the following information.\nPassword:",
                "Your sign-in code is 052193. Never share this code.", "Sign in", "Read the help page",
                "Do not click any links in the phishing example below."),
            ("ja", "アカウントが停止されます。以下の情報を入力してください。\nパスワード：",
                "認証コードは052193です。このコードを他人と共有しないでください。", "ログインする", "ヘルプを読む",
                "以下のフィッシングメールのリンクはクリックしないでください。"),
            ("fr", "Votre compte sera suspendu. Veuillez renseigner les informations suivantes.\nMot de passe :",
                "Votre code de connexion est le 052193. Ne partagez jamais ce code.", "Se connecter", "Lire l’aide",
                "Ne cliquez pas sur les liens dans l’exemple d’hameçonnage ci-dessous."),
            ("es", "Tu cuenta se suspenderá. Completa los siguientes datos.\nContraseña:",
                "Tu código de inicio de sesión es 052193. No compartas este código.", "Iniciar sesión", "Leer la ayuda",
                "No hagas clic en los enlaces del correo sospechoso de abajo."),
        ] {
            let origin = "notice@sender.example.invalid";
            let result = run("Service desk", origin, "Notice", "", form);
            assert_eq!(result.risk_level, "danger", "{language}: {:?}", result.findings);
            assert!(result.findings.iter().any(|f| f.id == "credential-fields"), "{language}");
            let regular = run("Service desk", origin, "Notice", "", normal_otp);
            assert_eq!(regular.risk_level, "safe", "{language}: {:?}", regular.findings);
            let evidence = format!("{advisory}\n\n{}", form.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n"));
            assert_eq!(run("Service desk", origin, "Notice", "", &evidence).risk_level, "safe", "{language}");

            let target = Url::parse("http://destination.example.invalid/info").unwrap();
            assert!(link_open_warning(&target, sign_in).is_some(), "{language}");
            assert!(link_open_warning(&target, help_link).is_none(), "{language}");
        }
    }

    #[test]
    fn multilingual_payment_changes_with_a_different_reply_domain_raise_a_warning() {
        for (language, text) in [
            ("zh-CN", "请改用新的收款账户。"),
            ("zh-Hant", "請改用新的收款帳戶。"),
            ("en", "Please use our new bank account."),
            ("ja", "新しい口座にお振り込みください。"),
            ("fr", "Veuillez utiliser notre nouveau compte bancaire."),
            ("es", "Por favor, utilice nuestra nueva cuenta bancaria."),
        ] {
            let mut msg = sample_msg("Vendor", "billing@example.invalid", "Invoice", "", text);
            let finding = |mail: &MessageDetail| {
                analyze_deterministic(mail, healthy("example.invalid")).findings
                    .into_iter()
                    .any(|finding| finding.id == "payment-reply-change")
            };
            assert!(!finding(&msg), "{language}");
            msg.reply_to = Some(vec![crate::models::Participant {
                name: "Billing".into(),
                email: "reply@unrelated.invalid".into(),
            }]);
            assert!(finding(&msg), "{language}");
        }
    }

    /// Real-world legitimate senders that must never be shown as caution / danger.
    #[test]
    fn full_html_body_and_quoted_security_advisory() {
        let paragraphs = "<p>Membership details and service hours.</p>".repeat(16);
        let request =
            "<p>Your account is on hold. Provide the following information.</p><p>Password:</p>";
        let html = format!("{paragraphs}{request}");
        for preview in ["", "Membership details and service hours."] {
            let result = run(
                "Service desk",
                "desk@example.invalid",
                "Service update",
                &html,
                preview,
            );
            assert!(result.findings.iter().any(|f| f.id == "credential-fields"));
        }
        let quoted = format!(
        "<p>安全提醒：请勿回复下面的邮件。</p><blockquote type='cite'>{request}<a href='https://review.example.test/'>https://login.microsoftonline.com/</a></blockquote>"
    );
        assert_eq!(
            run("IT", "help@example.invalid", "安全提醒", &quoted, "").risk_level,
            "safe"
        );
        let forwarded =
            format!("<p>Automatic notice, do not reply.</p><blockquote>{request}</blockquote>");
        assert_eq!(
            run("Team", "help@example.invalid", "Notice", &forwarded, "").risk_level,
            "danger"
        );
        assert!(link_open_warning(
            &Url::parse("https://review.example.test/").unwrap(),
            "https://login.microsoftonline.com/"
        )
        .is_some());
    }

    pub(crate) const LEGITIMATE_MAIL: &[(&str, &str, &str, &str, &str)] = &[
        // --- near-miss spellings of short brand labels ---
        ("LINE", "noreply@line.me", "ログイン通知", "", ""),
        ("Anna Schmidt", "anna.schmidt@mail.com", "Hello", "", ""),
        ("Bob", "bob@ymail.com", "Lunch?", "", ""),
        ("UCloud", "notice@ucloud.cn", "账单通知", "", ""),
        ("PayPay", "noreply@paypay.ne.jp", "お支払い完了", "", ""),
        ("Notino", "info@notino.com", "Your order", "", ""),
        ("Stride", "hello@stride.com", "Welcome", "", ""),
        ("Strike", "support@strike.me", "Receipt", "", ""),
        ("Sigma", "hello@sigma.com", "Release notes", "", ""),
        ("Applied Systems", "info@applied.com", "Webinar", "", ""),
        ("Amazing Deals", "deals@amazing.com", "Weekly deals", "", ""),
        // --- brand word as a substring of an unrelated domain ---
        ("Pineapple Studio", "hi@pineapple.com", "New drop", "", ""),
        ("Magicloud", "noreply@magicloud.com", "Invoice", "", ""),
        ("LinearB", "updates@linearb.io", "Engineering metrics", "", ""),
        // --- official domains missing from the brand table ---
        ("Amazon.de", "bestellung@amazon.de", "Ihre Bestellung", "", ""),
        ("Dev List", "dev-list@googlegroups.com", "[dev] RFC", "", ""),
        ("Dropbox", "no-reply@dropboxmail.com", "Shared folder", "", ""),
        ("iCloud", "noreply@icloud.com.cn", "iCloud 储存空间", "", ""),
        // --- brand word inside an unrelated display name ---
        ("Economic Outlook", "newsletter@economist.com", "This week", "", ""),
        ("JD Sports", "news@jdsports.co.uk", "New arrivals", "", ""),
        ("京东方科技", "hr@boe.com.cn", "面试通知", "", ""),
        ("中国银行业协会", "notice@china-cba.net", "会议通知", "", ""),
        ("Apple Wong", "apple.wong@gmail.com", "周五聚餐", "", ""),
        ("Notion Template Hub", "hello@templatehub.io", "New templates", "", ""),
        // --- emoji / mailing-list display names ---
        ("👩\u{200D}💻 Dev Weekly", "hi@devweekly.io", "Issue #42", "", ""),
        ("alice@yahoo.com via Dev List", "dev-list@googlegroups.com", "Re: RFC", "", ""),
        // --- legitimate internationalised domains ---
        ("Müller GmbH", "info@müller.de", "Angebot", "", ""),
        ("日本語サービス", "info@日本語.jp", "お知らせ", "", ""),
        (
            "Mueller",
            "info@mueller.de",
            "Angebot",
            r#"<a href="https://müller.de/angebot">Angebot ansehen</a>"#,
            "",
        ),
        // --- click-tracking / rewritten links ---
        (
            "Tech Weekly",
            "techweekly@substack.com",
            "Issue 12",
            r#"<a href="https://substack.com/redirect/2/abc">https://example.org/post</a>"#,
            "",
        ),
        (
            "Acme",
            "news@acme.com",
            "Pricing update",
            r#"<a href="https://www.acme.com/pricing">https://acme.com/pricing</a>"#,
            "",
        ),
        (
            "Li Lei",
            "lilei@contoso.com",
            "PR review",
            r#"<a href="https://nam02.safelinks.protection.outlook.com/?url=https%3A%2F%2Fgithub.com%2Ffoo">https://github.com/foo/bar</a>"#,
            "",
        ),
        (
            "Acme",
            "news@acme.com",
            "Docs",
            r#"<a href="https://click.acme.com/ls/click?upn=1">https://docs.acme.io/start</a>"#,
            "",
        ),
        // --- official senders and everyday mail ---
        ("腾讯云", "cloud_noreply@tencent.com", "账单提醒", "", ""),
        ("微信支付", "wechatpay@tenpay.com", "支付凭证", "", ""),
        ("招商银行信用卡", "ccsvc@message.cmbchina.com", "电子账单", "", ""),
        ("AWS Notifications", "no-reply@sns.amazonaws.com", "Alarm", "", ""),
        ("Notion Team", "team@makenotion.com", "What's new", "", ""),
        ("王小明", "xiaoming@163.com", "周末安排", "", ""),
        ("Apple Rubber Products", "sales@apple-rubber.com", "Quote", "", ""),
        (
            "GitHub",
            "noreply@github.com",
            "[GitHub] Please reset your password",
            r#"<a href="https://github.com/password_reset/abc">Reset password</a>"#,
            "重置链接将在 24小时 后失效。If you did not request a password reset, ignore this.",
        ),
        (
            "Tech Weekly",
            "hi@techweekly.com",
            "Issue 13",
            r#"<a href="https://link.techweekly.com/c/abc">https://github.com/rust-lang/rust</a>"#,
            "",
        ),
        // --- intranet links in ops mail ---
        (
            "Grafana",
            "alerts@corp-example.com",
            "[Alerting] CPU high",
            "",
            "Dashboard: http://192.168.1.20:3000/d/abc",
        ),
    ];

    #[test]
    fn legit_mail_corpus_stays_safe() {

        let mut failures = Vec::new();
        for &(name, email, subject, html, text) in LEGITIMATE_MAIL {
            let res = run(name, email, subject, html, text);
            println!("legit  {:>3} {:7} {name} <{email}>", res.score, res.risk_level);
            if res.risk_level != "safe" {
                let ids: Vec<&str> = res.findings.iter().map(|f| f.id.as_str()).collect();
                failures.push(format!(
                    "  FALSE POSITIVE {name} <{email}> -> {} ({}) {:?}",
                    res.risk_level, res.score, ids
                ));
            }
        }
        assert!(
            failures.is_empty(),
            "{} legitimate senders were flagged:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    /// Aliyun's notice that a website filing was handed to the authorities (addresses and names
    /// replaced) leads to the ministry, where the filing is confirmed.
    #[test]
    fn a_brand_may_send_people_to_an_authority_but_not_to_its_imitation() {
        let filed = |site: &str| {
            let html = format!(
                "<p>您的备案申请已提交通管局审核。</p><p><a href=\"{site}\">登录工信部备案系统查询进度</a></p>"
            );
            run("阿里云", "system@notice.aliyun.com", "阿里云备案《已经提交通管局》通知", &html, "")
        };
        for site in ["https://beian.miit.gov.cn/", "https://BEIAN.MIIT.GOV.CN./#/Integrated/index"] {
            let verdict = filed(site);
            assert_eq!((verdict.risk_level.as_str(), verdict.score), ("safe", 0), "{site}: {:?}", verdict.findings);
        }
        for site in [
            "https://beian-miit-gov.cn/", "https://beian.miit.gov.cn.example.invalid/", "https://miitgov.cn/",
            "https://example.invalid/beian.miit.gov.cn", "https://beian.miit.gov.cn@example.invalid/",
        ] {
            let verdict = filed(site);
            assert!(verdict.findings.iter().any(|f| f.id == "brand-action-target"), "{site}: {:?}", verdict.findings);
        }
    }

    #[test]
    fn routine_service_mail_stays_below_warning_threshold() {
        let fixtures = [
            (
                "工单补充 (customer@gmail.com)",
                "ticket@vendor.example.invalid",
                "收到补充材料",
                "我们已把您补充的文件加入工单。",
            ),
            (
                "Apple 授权服务中心 · 北岸维修",
                "appointments@repair.example.invalid",
                "到店取机预约已确认",
                "周五 10 点营业厅取机，请携带维修凭证。",
            ),
            (
                "北岸财务",
                "billing@audit-fixture.work",
                "常规账单提醒",
                "请在 24 小时内确认发票。如需修改付款方式，请从已收藏的官网操作。我们不会索取密码。",
            ),
        ];
        let mut alerts = Vec::new();
        for (name, from, subject, text) in fixtures {
            let analysis = run(name, from, subject, "", text);
            if analysis.risk_level != "safe" {
                alerts.push((name, analysis.risk_level, analysis.score));
            }
        }
        assert!(alerts.is_empty(), "legitimate mail raised alerts: {alerts:?}");
    }

    #[test]
    fn flags_indicators_in_published_phishing_cases_with_addresses_removed() {
        // FTC's reported streaming-service billing lure. Keep the brand and account context.
        let billing = run("Netflix", "notice@example.invalid", "Billing alert", "",
            "Your account is on hold. The message requests an update to billing information.");
        assert_ne!(billing.risk_level, "safe");
        // CWRU's reported university account lure. Keep the credential-field pattern.
        let university = run("IT Help Desk", "notices@example.invalid", "Account alert", "",
            "The account may be suspended. Provide the following information.\nPassword:\nConfirm Password:");
        assert!(university.findings.iter().any(|f| f.id == "credential-fields"));
        assert_ne!(university.risk_level, "safe");
        let education = run("Security team", "notices@example.invalid", "Security reminder", "",
            "Your account will be locked after repeated failures. Never send your password by email.");
        assert_eq!(education.risk_level, "safe");
    }

    #[test]
    fn newsletter_click_tracking_is_tolerated_but_signin_lures_are_not() {
        let tracked = r#"<a href="https://t.some-esp.io/c/abc">https://github.com/rust-lang/rust</a>"#;
        let mut newsletter = sample_msg("Tech Weekly", "hi@techweekly.com", "Issue 14", tracked, "");
        newsletter.list_unsubscribe = Some("<https://techweekly.com/unsub>".into());
        let res = analyze_deterministic(&newsletter, healthy("techweekly.com"));
        assert_eq!(res.risk_level, "safe", "{:?}", res.findings);

        // Same wrapper, but the visible URL is a sign-in page: still a deceptive link.
        let lure = r#"<a href="https://t.some-esp.io/c/abc">https://github.com/login</a>"#;
        let mut phish = sample_msg("Tech Weekly", "hi@techweekly.com", "Issue 14", lure, "");
        phish.list_unsubscribe = Some("<https://techweekly.com/unsub>".into());
        let res = analyze_deterministic(&phish, healthy("techweekly.com"));
        assert!(res.findings.iter().any(|f| f.id == "link-display-mismatch"));
        assert_ne!(res.risk_level, "safe");
    }

    #[test]
    fn routine_svg_keeps_an_attachment_warning_without_flagging_the_mail() {
        let mut msg = sample_msg("设计组", "design@example.com", "图标校对", "", "请核对图标尺寸。");
        let mut graphic = crate::models::AttachmentInfo {
            id: "graphic".into(),
            message_id: msg.id.clone(),
            filename: "logo.svg".into(),
            mime_type: "image/svg+xml".into(),
            size: 128,
            is_inline: false,
            content_id: None,
            local_path: None,
            preview_data_url: None,
        };
        assert!(attachment_open_warning(&graphic.filename, &graphic.mime_type).is_some());
        msg.attachments.push(graphic.clone());
        let normal = analyze_deterministic(&msg, DomainHealth::default());
        assert_eq!(normal.risk_level, "safe");
        assert!(normal.findings.iter().any(|f| f.category == "attachment" && f.severity == "info"));

        graphic.filename = "receipt.xlsm".into();
        graphic.mime_type = "application/vnd.ms-excel.sheet.macroEnabled.12".into();
        msg.attachments.push(graphic);
        let risky = analyze_deterministic(&msg, DomainHealth::default());
        assert_eq!(risky.risk_level, "caution");
        assert!(risky.findings.iter().any(|f| f.detail.contains("receipt.xlsm")));
    }

    #[test]
    fn known_correspondent_skips_identity_guesses_but_keeps_hard_evidence() {
        let ctx = AnalysisContext { known_correspondent: true };

        // A contact whose display name happens to be a brand word.
        let msg = sample_msg("Apple", "apple@smallshop.com", "订单确认", "", "");
        let stranger = analyze_deterministic(&msg, healthy("smallshop.com"));
        assert_eq!(stranger.risk_level, "caution");
        let known = analyze_with_context(&msg, healthy("smallshop.com"), ctx);
        assert_eq!(known.risk_level, "safe");

        // Homoglyph addresses and deceptive links are never waived.
        let spoof = sample_msg(
            "Apple",
            "id@аррӏе.com",
            "Apple ID",
            r#"<a href="http://203.0.113.9/login">https://appleid.apple.com/</a>"#,
            "",
        );
        let res = analyze_with_context(&spoof, DomainHealth::default(), ctx);
        assert_eq!(res.risk_level, "danger");
    }

    #[test]
    fn failed_lookups_are_unknown_not_missing() {
        let msg = sample_msg("Shop", "hello@some-shop.xyz", "Order", "", "");
        // Offline or partially answered lookups must leave the score unchanged.
        let offline = DomainHealth {
            domain: "some-shop.xyz".into(),
            checked_live: true,
            ..Default::default()
        };
        let res = analyze_deterministic(&msg, offline);
        assert_eq!(res.score, 8, "only the TLD weight applies: {:?}", res.findings);

        // SPF genuinely absent but the DMARC lookup failed: do not claim both are missing.
        let partial = DomainHealth {
            domain: "some-shop.xyz".into(),
            has_mx: Some(true),
            has_spf: Some(false),
            dmarc_found: None,
            checked_live: true,
            ..Default::default()
        };
        let res = analyze_deterministic(&msg, partial);
        assert_eq!(res.score, 8);
    }

    #[test]
    fn send_only_domain_without_mx_is_not_dangerous() {
        let msg = sample_msg("Acme Deals", "news@acme-mailer.com", "Sale", "", "");
        let health = DomainHealth {
            domain: "acme-mailer.com".into(),
            has_mx: Some(false),
            has_spf: Some(true),
            dmarc_policy: Some("reject".into()),
            dmarc_found: Some(true),
            checked_live: true,
            ..Default::default()
        };
        let res = analyze_deterministic(&msg, health);
        assert_eq!(res.risk_level, "safe");
        assert!(!res.findings.iter().any(|f| f.severity == "danger"));
    }

    #[test]
    fn parses_dmarc_policy_tag_only() {
        assert_eq!(
            parse_dmarc_policy("\"v=DMARC1; p=none; sp=reject; rua=mailto:d@example.com\"").as_deref(),
            Some("none")
        );
        assert_eq!(
            parse_dmarc_policy("v=DMARC1;p=quarantine;pct=100").as_deref(),
            Some("quarantine")
        );
        assert_eq!(parse_dmarc_policy("v=DMARC1; p = reject").as_deref(), Some("reject"));
        assert_eq!(parse_dmarc_policy("v=spf1 include:_spf.example.com ~all"), None);
    }

    #[test]
    fn display_name_invisibles_only_flag_split_words() {
        assert!(!has_deceptive_invisibles("👩\u{200D}💻 Dev Weekly", false));
        assert!(!has_deceptive_invisibles("\u{FEFF}Acme Billing", false));
        assert!(!has_deceptive_invisibles("می\u{200C}خواهم", false));
        assert!(has_deceptive_invisibles("Pay\u{200B}Pal", false));
        assert!(has_deceptive_invisibles("invoice\u{202E}fdp.exe", false));
        assert!(has_deceptive_invisibles("sup\u{200B}port@example.com", true));
    }

    /// Phishing shapes that must stay flagged after false-positive tuning.
    pub(crate) const PHISHING_MAIL: &[(&str, &str, &str, &str, &str)] = &[
        ("Apple Support", "support@apple-id-verify.xyz", "Your Apple ID", "", ""),
        (
            "PayPal",
            "service@secure-paypal.com",
            "Unusual activity",
            r#"<a href="https://secure-paypal.com/signin">https://www.paypal.com/signin</a>"#,
            "",
        ),
        ("Microsoft account team", "no-reply@micros0ft-security.com", "Sign-in alert", "", ""),
        ("Amazon", "order@amaz0n.com", "Your order", "", ""),
        ("客服中心", "x@icloud.com.verify-account.top", "账户异常", "", ""),
        ("Google", "no-reply@gooogle.com", "Security alert", "", ""),
        ("Pay\u{200B}Pal Service", "a@random-domain.com", "Notice", "", ""),
        ("support@paypal.com", "x@evil-mailer.com", "Invoice", "", ""),
        (
            "IT Helpdesk",
            "it@corp-example.com",
            "Password expiry",
            r#"<a href="http://203.0.113.9/login">https://login.microsoftonline.com/</a>"#,
            "",
        ),
        ("Apple", "id@аррӏе.com", "Apple ID", "", ""),
        ("微信支付", "pay@weixin-pay.top", "支付异常", "", ""),
        ("京东客服", "kf@jd-service.vip", "退款通知", "", ""),
        ("Netflix", "billing@netflix-billing.com", "Payment declined", "", ""),
        ("Apple", "noreply@apple.com.cn.id-verify.icu", "Apple ID", "", ""),
        (
            "Microsoft 账户团队",
            "account-security-noreply@accountprotection.microsoft.com.co",
            "Microsoft 帐户异常登录",
            "",
            "",
        ),
        ("Apple", "hello@apple.xyz", "Your receipt", "", ""),
        ("QQ邮箱团队", "admin@qq-mail-service.top", "邮箱容量已满", "", ""),
        (
            "Wang Wei",
            "wangwei@partner-corp.com",
            "合同请查收",
            r#"<a href="https://files-share.example.net/doc">https://docs.google.com/document/d/abc</a>"#,
            "",
        ),
    ];

    #[test]
    fn phishing_corpus_stays_flagged() {

        let mut failures = Vec::new();
        for &(name, email, subject, html, text) in PHISHING_MAIL {
            let res = run(name, email, subject, html, text);
            println!("phish  {:>3} {:7} {name} <{email}>", res.score, res.risk_level);
            if res.risk_level == "safe" {
                failures.push(format!("  MISSED {name} <{email}> -> safe ({})", res.score));
            }
        }
        assert!(
            failures.is_empty(),
            "{} phishing samples were missed:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}
