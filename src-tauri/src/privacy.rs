use once_cell::sync::Lazy;
use regex::{Regex, RegexSet};
use std::borrow::Cow;
use std::collections::BTreeSet;

#[derive(serde::Deserialize)]
struct Vendor {
    name: String,
    #[serde(with = "serde_regex")]
    host: Regex,
    #[serde(with = "serde_regex")]
    path: Regex,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackerRules {
    #[serde(with = "serde_regex")]
    tiny_dimension: Regex,
    vendors: Vec<Vendor>,
}

static RULES: Lazy<TrackerRules> = Lazy::new(|| {
    serde_json::from_str(include_str!("../../src/lib/trackerRules.json"))
        .expect("valid bundled tracker rules")
});

static HOST_SET: Lazy<RegexSet> = Lazy::new(|| {
    RegexSet::new(RULES.vendors.iter().map(|v| v.host.as_str()))
        .expect("valid vendor host regexes")
});

fn image_url(raw: &str) -> Option<url::Url> {
    let raw = raw.trim();
    let url = if raw.starts_with("//") {
        url::Url::parse(&format!("https:{raw}"))
    } else {
        url::Url::parse(raw)
    }
    .ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

#[derive(Debug, Clone)]
pub struct TrackerScanResult {
    pub count: i64,
    pub vendors: Vec<String>,
}

pub fn scan_trackers(html: &str) -> TrackerScanResult {
    if html.as_bytes().contains(&b'<') {
        let doc = dom_query::Document::from(html);
        scan_trackers_in_doc(&doc)
    } else {
        TrackerScanResult {
            count: 0,
            vendors: Vec::new(),
        }
    }
}

pub(crate) fn scan_trackers_in_doc(doc: &dom_query::Document) -> TrackerScanResult {
    let mut vendors = BTreeSet::new();
    let mut count = 0;
    for element in doc.select("img, picture source[srcset]").iter() {
        let src = element.attr_or("src", "");
        let srcset = element.attr_or("srcset", "");
        let urls = std::iter::once(src.as_ref()).chain(
            srcset
                .split(',')
                .filter_map(|c| c.split_whitespace().next()),
        );
        let mut external = false;
        let mut matched = false;
        for url in urls.filter_map(image_url) {
            external = true;
            let host = url.host_str().unwrap_or("").trim_end_matches('.');
            let host_matches = HOST_SET.matches(host);
            if host_matches.matched_any() {
                if let Some(rule) = host_matches
                    .into_iter()
                    .map(|idx| &RULES.vendors[idx])
                    .find(|r| r.path.is_match(url.path()))
                {
                    vendors.insert(rule.name.clone());
                    matched = true;
                }
            }
        }
        let tiny = ["width", "height"].iter().all(|attr| {
            RULES
                .tiny_dimension
                .is_match(&element.attr_or(attr, "").trim().to_ascii_lowercase())
        });
        if external && tiny && !matched {
            vendors.insert("微型远程图片".to_owned());
        }
        if matched || (external && tiny) {
            count += 1;
        }
    }
    TrackerScanResult {
        count,
        vendors: vendors.into_iter().collect(),
    }
}

const OTP_LABEL: &str = r"(?:
    \b(?:(?:verification|confirmation|security|auth(?:entication)?|login|log[\x20-]in|sign[\x20-]in
            |password\s+reset|one[\x20-]time|2fa|two[\x20-]factor(?:\s+authentication)?)\s+(?:code|pin)
        | otp(?:\s+code)? | pass\s?code | one[\x20-]time\s+password)\b
    | (?:验证|驗證|校验|校驗|动态|動態|安全|登录|登錄|登入|认证|認證|确认|確認)(?:代)?[码碼]
    | 一次性(?:密|代)?[码碼]
    | (?:認証|確認|検証|ログイン|セキュリティ|ワンタイム)コード | ワンタイムパスワード | パスコード
    | \b(?:code\s+(?:de\s+(?:v[ée]rification|s[ée]curit[ée]|connexion)|d['’]authentification|[àa]\s+usage\s+unique)
          |mot\s+de\s+passe\s+[àa]\s+usage\s+unique)\b
    | \b(?:c[oó]digo\s+(?:de\s+(?:verificaci[oó]n|autenticaci[oó]n|inicio\s+de\s+sesi[oó]n|seguridad|un\s+solo\s+uso)|temporal)
          |contrase[nñ]a\s+de\s+un\s+solo\s+uso)\b
)";
const OTP_VERIFY_REQUEST: &str = r"(?:
      \b(?:verify|confirm)\s+(?:your|this)\s+(?:email(?:\s+address)?|account|identity|device|request)\b
    | \b(?:v[ée]rifiez|confirmez|validez)\s+votre\s+(?:adresse\s+(?:e-?mail|[ée]lectronique)|compte|identit[ée])\b
    | \b(?:verific[ae]|confirm[ae]|valid[ae])\s+(?:tu|su)\s+(?:correo(?:\s+electr[oó]nico)?|cuenta|identidad)\b
    | メールアドレス(?:を|の)(?:確認|認証)
    | (?:验证|驗證|确认|確認)(?:您|你)的(?:邮箱|郵箱|電子郵件|电子邮件|身份|身分)
)";
const OTP_CONNECTOR: &str = r"(?:is\b|est\b(?:\s+(?:le|la)\b)?|es\b|为|為|是|は)";
// ASCII boundaries allow a code to directly touch Chinese text.
const OTP_NUMBER: &str = r"(?-u:\b)[0-9]{4,8}(?-u:\b)";

static OTP_IGNORED_TEXT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?ix)
        (?:https?://|www\.|mailto:)[^\s<>()\[\]{}"'“”]+
        | [a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}
        | \p{Sc}[\t\p{Zs}]*[0-9][0-9.,]*
        | [0-9]+(?:[.,:：‐‑–−－-][0-9]+)+
        | [0-9]+[\t\p{Zs}]*[%％]
        | [+＋][0-9]+
        | (?-u:\b)[0-9]{3,4}[\t\p{Zs}]+[0-9]{4}(?-u:\b)
        "#,
    )
    .unwrap()
});

static OTP_INLINE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"(?ix)
        {OTP_LABEL}[\t\p{{Zs}}\]】)）]*
            (?:{OTP_CONNECTOR}|for\b[^.!?。:：]{{1,52}}\bis\b
               |[^.!?。！？:：]{{0,36}}(?:验证|驗證)[:：])?
            [\t\p{{Zs}}:：\[【(（]* ({OTP_NUMBER})
        | ({OTP_NUMBER}) [\t\p{{Zs}}\]】)）]*
            (?:(?:(?:is|est|es)\s+(?:(?:your|the|votre|le|tu|su|el)\s+(?:[\w&.-]+\s+){{0,3}})?|[はが]\s*)?{OTP_LABEL}
               |(?:是|为|為)\s*(?:您的|你的)[^.!?。，,！？;；:：]{{0,28}}密[码碼])
        | {OTP_VERIFY_REQUEST}[^.!?。！？:：]{{0,64}}[.。:：]
            [\t\p{{Zs}}]* ({OTP_NUMBER}) [\t\p{{Zs}}.。]*$",
    ))
    .unwrap()
});

static OTP_PROMPT_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"(?ix)
        {OTP_LABEL}[\t\p{{Zs}}\]】)）]*{OTP_CONNECTOR}?[\t\p{{Zs}}:：]*$
        | {OTP_VERIFY_REQUEST}
        | (?:请|請)[^。！？]{{0,40}}{OTP_LABEL}",
    ))
    .unwrap()
});

static OTP_USE_CODE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?ix)
        \b(?:enter|use|type)\b[^.!?]{0,48}\b(?:code|pin|otp)\b
        | \b(?:saisissez|entrez|utilisez)\b[^.!?]{0,48}\bcode\b
        | \b(?:introduce|introduzca|ingresa|ingrese|escribe|escriba|utiliza|utilice)\b[^.!?]{0,48}\bc[oó]digo\b
        | コードを[^。！？]{0,20}(?:入力|使用)",
    )
    .unwrap()
});

static OTP_STANDALONE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"^[\[【(（]?\s*({OTP_NUMBER})\s*[\]】)）]?[.。]?$",
    ))
    .unwrap()
});

static OTP_CONTEXTUAL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(&format!(
        r"(?ix)
        \b(?:your\s+(?:code|pin)|votre\s+code|(?:tu|su)\s+c[oó]digo)\b\s*
            {OTP_CONNECTOR}?[\t\p{{Zs}}:：\[【(（]* ({OTP_NUMBER})
        | [:：]\s*({OTP_NUMBER})\s*[(（]?\s*
            (?:valid\s+for\b|expires?\s+in\b|valable\s+(?:pendant\s+)?[0-9]|valide\s+pendant\b
              |v[aá]lido\s+(?:por|durante)\b|caduca\s+en\b
              |[0-9]{{1,3}}\s*(?:秒|分钟|分鐘)\s*(?:内|內)?\s*(?:有效|失效|过期|過期)
              |[0-9]{{1,3}}\s*(?:秒|分)間有効)",
    ))
    .unwrap()
});

static OTP_STREET_SUFFIX_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"(?ix)^(?:[\t\p{Zs}]*[号號]|[\t\p{Zs}]+(?:[a-z][a-z.'’-]*[\t\p{Zs}]+){1,3}
        (?:st(?:reet)?|rd|road|ave(?:nue)?|blvd|boulevard|dr|drive|ln|lane)\b
        |[\t\p{Zs}]+(?:rue|boulevard|avenida|calle)\b)",
    )
    .unwrap()
});

fn normalize_fullwidth_digits(text: &str) -> Cow<'_, str> {
    if !text.contains(|ch| ('０'..='９').contains(&ch)) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|ch| match ch {
                '０'..='９' => (b'0' + (ch as u32 - '０' as u32) as u8) as char,
                _ => ch,
            })
            .collect(),
    )
}

pub fn extract_otp_code(subject: &str, text_body: &str) -> Option<String> {
    let digit_count = subject
        .chars()
        .chain(text_body.chars())
        .filter(|&c| c.is_ascii_digit() || ('\u{FF10}'..='\u{FF19}').contains(&c))
        .take(4)
        .count();
    if digit_count < 4 {
        return None;
    }
    // A placeholder keeps unrelated text from joining a label to the next number.
    let subject = normalize_fullwidth_digits(subject);
    let body = normalize_fullwidth_digits(text_body);
    let subject = OTP_IGNORED_TEXT_RE.replace_all(&subject, " … ");
    let body = OTP_IGNORED_TEXT_RE.replace_all(&body, " … ");
    let subject_prompts = OTP_PROMPT_RE.is_match(&subject);
    let mut previous_line = "";
    let mut fallback = None;

    for line in subject
        .lines()
        .chain(body.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let is_not_street_number =
            |code: &regex::Match<'_>| !OTP_STREET_SUFFIX_RE.is_match(&line[code.end()..]);
        if let Some(code) = OTP_INLINE_RE.captures_iter(line).find_map(|captures| {
            captures
                .get(1)
                .filter(is_not_street_number)
                .or_else(|| captures.get(2))
                .or_else(|| captures.get(3))
        }) {
            return Some(code.as_str().to_owned());
        }
        if fallback.is_none() {
            let previous_prompts = OTP_PROMPT_RE.is_match(previous_line);
            // An isolated number needs a neighboring prompt.
            if previous_prompts || (subject_prompts && OTP_USE_CODE_RE.is_match(previous_line)) {
                fallback = OTP_STANDALONE_RE.captures(line).and_then(|captures| captures.get(1));
            }
            if fallback.is_none() && (subject_prompts || previous_prompts) {
                fallback = OTP_CONTEXTUAL_RE.captures_iter(line).find_map(|captures| {
                    captures
                        .get(1)
                        .or_else(|| captures.get(2))
                        .filter(is_not_street_number)
                });
            }
        }
        previous_line = line;
    }
    fallback.map(|code| code.as_str().to_owned())
}

pub(crate) fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

/// Expands text with CJK character bigrams & unigrams so SQLite FTS5 `unicode61`
/// matches Chinese substrings accurately alongside Latin prefix search.
pub fn tokenize_for_fts(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 64);
    out.push_str(input);

    let mut cjk_run: Vec<char> = Vec::new();
    let flush_cjk = |run: &mut Vec<char>, buf: &mut String| {
        if run.is_empty() {
            return;
        }
        buf.push(' ');
        if run.len() == 1 {
            buf.push(run[0]);
        } else {
            for w in run.windows(2) {
                buf.push(w[0]);
                buf.push(w[1]);
                buf.push(' ');
            }
        }
        run.clear();
    };

    for ch in input.chars() {
        if is_cjk(ch) {
            cjk_run.push(ch);
        } else {
            flush_cjk(&mut cjk_run, &mut out);
        }
    }
    flush_cjk(&mut cjk_run, &mut out);
    out
}

/// Formats an FTS5 MATCH query with CJK bigram expansion & prefix matching for Latin tokens.
pub fn build_fts_query(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut clauses: Vec<String> = Vec::new();
    let mut ascii_buf = String::new();
    let mut cjk_run: Vec<char> = Vec::new();

    let flush_ascii = |buf: &mut String, out: &mut Vec<String>| {
        if !buf.is_empty() {
            let clean: String = buf
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == '@' || *c == '.')
                .collect();
            if !clean.is_empty() {
                if clean.contains('@') || clean.contains('.') || clean.contains('-') {
                    out.push(format!("\"{}\"", clean.replace('"', "")));
                } else {
                    out.push(format!("{clean}*"));
                }
            }
            buf.clear();
        }
    };

    let flush_cjk = |run: &mut Vec<char>, out: &mut Vec<String>| {
        if run.is_empty() {
            return;
        }
        if run.len() == 1 {
            out.push(run[0].to_string());
        } else {
            for w in run.windows(2) {
                let mut bigram = String::new();
                bigram.push(w[0]);
                bigram.push(w[1]);
                out.push(bigram);
            }
        }
        run.clear();
    };

    for ch in trimmed.chars() {
        if is_cjk(ch) {
            flush_ascii(&mut ascii_buf, &mut clauses);
            cjk_run.push(ch);
        } else if ch.is_whitespace() {
            flush_ascii(&mut ascii_buf, &mut clauses);
            flush_cjk(&mut cjk_run, &mut clauses);
        } else {
            flush_cjk(&mut cjk_run, &mut clauses);
            ascii_buf.push(ch);
        }
    }
    flush_ascii(&mut ascii_buf, &mut clauses);
    flush_cjk(&mut cjk_run, &mut clauses);

    clauses.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_images_and_tracking_links_do_not_count_as_pixels() {
        let html = r#"<img src="https://cdn.example.invalid/logo.png" width="160" height="40">
            <img src="https://cdn.example.invalid/banner.jpg" width="600" height="120">
            <img src="https://cdn.example.invalid/divider" width="1" height="60">
            <img src="https://cdn.example.invalid/chart" width="1%" height="1%">
            <a href="https://awstrack.me/news">Newsletter</a>"#;
        assert_eq!(scan_trackers(html).count, 0);
        assert_eq!(scan_trackers("<img src='https://img.example.invalid/p' width='1' height='1'>").count, 1);
    }

    #[test]
    fn detects_multiple_tracker_vendors() {
        let html = r#"
            <html><body>
              <img src="https://t.hubspotemail.net/e2t/o/abc" width="1" height="1" />
              <img src="https://email.mg1.substack.com/o/def" />
              <img src="https://example.com/pixel.png" width="1" height="1" />
              <img src="https://cdn.example.com/hero.jpg" width="600" height="300" />
            </body></html>
        "#;
        let res = scan_trackers(html);
        assert_eq!(res.count, 3);
        assert!(res.vendors.contains(&"HubSpot".to_string()));
        assert!(res.vendors.contains(&"Substack".to_string()));
        assert!(res.vendors.contains(&"微型远程图片".to_string()));
    }

    #[test]
    fn extracts_english_and_chinese_otp() {
        assert_eq!(
            extract_otp_code(
                "Your GitHub verification code",
                "Your one-time verification code is 492817."
            ),
            Some("492817".to_string())
        );
        assert_eq!(
            extract_otp_code(
                "【waftmail】登录验证码",
                "您正在登录，验证码为：849201，5分钟内有效。"
            ),
            Some("849201".to_string())
        );
        assert_eq!(
            extract_otp_code("2026 Q4 Roadmap", "Meeting at 14:00 in room 302."),
            None
        );
    }

    #[test]
    fn otp_ignores_addresses_phone_numbers_timestamps_and_amounts() {
        for (subject, body) in [
            (
                "两步验证已开启",
                "帮助：https://example.invalid/setup/two-factor-authentication\n4711 Example Street",
            ),
            (
                "Account statement",
                "Contact support at +852 2678 5678. Never share your one-time password.",
            ),
            (
                "New sign-in",
                "Time: 2026-10-30 12:34:56 +0000\nYou have enabled two-factor authentication.",
            ),
            (
                "Deposit rates",
                "$120,0001.2% APR. Verify the current rates online.",
            ),
            (
                "Verification settings",
                "Help: https://example.invalid/verify/731950",
            ),
            (
                "Verification settings",
                "Your recovery email is 731950@example.invalid.",
            ),
            ("Your verification code", "Contact support:\n\n2678 5678"),
            ("Your verification code: 2678-5678", ""),
            ("Your verification code: 4711 Example Street", ""),
            ("您的验证码：2678 5678", ""),
            ("Member offer", "Your code is: 736411."),
            ("Member offer", "Use the voucher code:\n\n736411"),
        ] {
            assert_eq!(extract_otp_code(subject, body), None, "{subject}");
        }
    }

    #[test]
    fn otp_keeps_explicit_and_separately_formatted_codes() {
        for (subject, body, code) in [
            (
                "Your login code",
                "Here is your login code:\r\n\r\n052193",
                "052193",
            ),
            ("OTP code: 054321", "", "054321"),
            ("492817 is your Example verification code", "", "492817"),
            (
                "058196 is your Main Street Bank verification code",
                "",
                "058196",
            ),
            (
                "045681 是您的範例密碼",
                "密碼將在 1 分鐘後過期。",
                "045681",
            ),
            ("Verify your email address", "\n\n649314\n", "649314"),
            ("Confirm your email", "Your code is: [712581].", "712581"),
            (
                "Your authentication code",
                "Please use the code below:\n\n536172",
                "536172",
            ),
            (
                "Password reset request",
                "Your password reset code (OTP):\n\n012843",
                "012843",
            ),
            (
                "Verify your email address",
                "Please verify your email address to finish registering. 649314\nYour code expires in 5 minutes.",
                "649314",
            ),
            (
                "登录提醒",
                "客服热线：+852 2678 5678。您的登录验证码为：2026，5分钟内有效。",
                "2026",
            ),
            ("Your authentication code", "【01239584】", "01239584"),
            (
                "Confirm your email",
                "Your one-time password for email address verification is 056812. Valid for 120 seconds.",
                "056812",
            ),
            (
                "邮箱验证码",
                "请使用以下验证码验证您的账号： 036194验证码5分钟内有效。",
                "036194",
            ),
            (
                "注册通知",
                "请输入以下验证码完成验证：843921 安全提醒",
                "843921",
            ),
            (
                "邮箱验证码登录",
                "以下是您的验证码，请在 5 分钟内完成验证： 842976",
                "842976",
            ),
            (
                "交易验证码",
                "编号：135891。您的本次交易校验值： 042346 (120秒内有效)",
                "042346",
            ),
        ] {
            assert_eq!(
                extract_otp_code(subject, body).as_deref(),
                Some(code),
                "{subject}",
            );
        }
    }

    #[test]
    fn multilingual_otp_accepts_codes_and_ignores_notification_numbers() {
        for (language, subject, body, notice) in [
            ("zh-CN", "验证码", "您的验证码为：052193。", "两步验证已开启。地址：4711 示例路。"),
            ("zh-Hant", "電子郵件驗證", "您的驗證碼為：052193。", "兩步驟驗證已啟用。聯絡電話：2678 5678。"),
            ("en", "Verify your email", "Your verification code is 052193.", "Two-factor authentication is enabled. Time: 14:32:59 +0000."),
            ("ja", "メールアドレスの確認", "確認コードは０５２１９３です。", "二段階認証が有効になりました。お問い合わせ：0120-123-456。"),
            ("fr", "Vérifiez votre adresse e-mail", "Votre code de vérification est le 052193.", "La validation en deux étapes est activée. 4711 rue Exemple."),
            ("es", "Verifica tu correo electrónico", "Tu código de verificación es: 052193.", "La verificación en dos pasos está activada. Hora: 14:32:59 +0200."),
        ] {
            assert_eq!(extract_otp_code(subject, body).as_deref(), Some("052193"), "{language}");
            assert_eq!(extract_otp_code("Notification", notice), None, "{language}");
        }

        for (subject, body) in [
            ("ワンタイムパスワード（OTP）：", "【052193】"),
            ("Vérifiez votre adresse e-mail", "Saisissez le code ci-dessous :\n\n052193"),
            ("Confirma tu correo electrónico", "Introduce el código a continuación:\n\n052193"),
            ("052193 est votre code de sécurité", ""),
            ("052193 es tu código de inicio de sesión", ""),
        ] {
            assert_eq!(extract_otp_code(subject, body).as_deref(), Some("052193"), "{subject}");
        }
    }
}
