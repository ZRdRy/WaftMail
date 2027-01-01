use crate::ai::{chat_completion_with_options, parse_json_value};
use crate::credentials::{ai_endpoint, load_ai_api_key, load_translation_api_key, local_ai};
use crate::db::Database;
use crate::models::{
    effective_translation_target, AiConfig, TranslateSegmentsRequest, TranslateSegmentsResponse,
    TranslationConfig, TranslationTestResult,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

pub fn provider_display_name(provider: &str) -> &'static str {
    match provider {
        "ai" => "AI 助手",
        "deepl" => "DeepL",
        "microsoft" | "bing" => "微软翻译",
        "custom_llm" => "自定义 AI 翻译",
        _ => "Google 翻译",
    }
}

fn google_target_code(code: &str) -> &str {
    match code {
        "zh-CN" | "zh" | "zh-Hans" => "zh-CN",
        "zh-TW" | "zh-Hant" => "zh-TW",
        other => other,
    }
}

pub(crate) fn deepl_target_code(code: &str) -> String {
    match code {
        "zh-CN" | "zh" | "zh-Hans" => "ZH-HANS".to_string(),
        "zh-TW" | "zh-Hant" => "ZH-HANT".to_string(),
        "en" | "en-US" => "EN-US".to_string(),
        "en-GB" => "EN-GB".to_string(),
        "pt" | "pt-PT" => "PT-PT".to_string(),
        "pt-BR" => "PT-BR".to_string(),
        other => other.split('-').next().unwrap_or(other).to_ascii_uppercase(),
    }
}

pub(crate) fn microsoft_target_code(code: &str) -> &str {
    match code {
        "zh-CN" | "zh" => "zh-Hans",
        "zh-TW" => "zh-Hant",
        other => other,
    }
}

pub(crate) fn target_language_prompt_name(code: &str) -> &'static str {
    match code {
        "zh-CN" | "zh" | "zh-Hans" => "简体中文 (Simplified Chinese)",
        "zh-TW" | "zh-Hant" => "繁體中文 (Traditional Chinese)",
        "en" => "English",
        "ja" => "日本語 (Japanese)",
        "ko" => "한국어 (Korean)",
        "fr" => "Français (French)",
        "de" => "Deutsch (German)",
        "es" => "Español (Spanish)",
        "pt" => "Português (Portuguese)",
        "ru" => "Русский (Russian)",
        "it" => "Italiano (Italian)",
        "nl" => "Nederlands (Dutch)",
        "pl" => "Polski (Polish)",
        "ar" => "العربية (Arabic)",
        "uk" => "Українська (Ukrainian)",
        "id" => "Bahasa Indonesia",
        "ca" => "Català (Catalan)",
        _ => "简体中文",
    }
}

fn compute_cache_key(
    provider: &str,
    model_or_variant: &str,
    target_lang: &str,
    segments: &[String],
) -> String {
    let seg_json = serde_json::to_string(segments).unwrap_or_default();
    let payload = format!("{provider}\n{model_or_variant}\n{target_lang}\n{seg_json}");
    format!("tr:{:x}", Sha256::digest(payload.as_bytes()))
}

pub(crate) fn parse_google_t_response(
    raw: &str,
    expected_len: usize,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("解析 Google 翻译响应失败: {e}"))?;

    if let Some(s) = val.as_str() {
        if expected_len == 1 {
            return Ok((vec![Some(s.to_string())], None));
        }
    }

    let arr = val
        .as_array()
        .ok_or_else(|| "Google 翻译返回格式异常".to_string())?;

    let mut translations = Vec::with_capacity(expected_len);
    let mut detected: Option<String> = None;

    for item in arr {
        match item {
            Value::String(s) => translations.push(Some(s.clone())),
            Value::Array(pair) => {
                let text = pair.first().and_then(|v| v.as_str()).map(|s| s.to_string());
                if detected.is_none() {
                    detected = pair
                        .get(1)
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string());
                }
                translations.push(text);
            }
            _ => translations.push(None),
        }
    }

    if translations.len() != expected_len {
        return Err(format!(
            "Google 翻译返回段数不一致（期望 {expected_len}，收到 {}）",
            translations.len()
        ));
    }

    Ok((translations, detected))
}

fn parse_google_single_response(raw: &str) -> Result<(String, Option<String>), String> {
    let val: Value =
        serde_json::from_str(raw).map_err(|e| format!("解析 Google 备用响应失败: {e}"))?;
    let outer = val
        .as_array()
        .ok_or_else(|| "Google 备用响应格式异常".to_string())?;
    let mut joined = String::new();
    if let Some(sentences) = outer.first().and_then(|v| v.as_array()) {
        for s in sentences {
            if let Some(part) = s.as_array().and_then(|a| a.first()).and_then(|v| v.as_str()) {
                joined.push_str(part);
            }
        }
    }
    let detected = outer
        .get(2)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    if joined.is_empty() {
        return Err("Google 备用接口返回空内容".into());
    }
    Ok((joined, detected))
}

async fn translate_google(
    segments: &[String],
    target_lang: &str,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    // The shared client keeps its connection between batches; each request keeps the
    // 20 second limit the per-call client used to carry.
    let client = crate::http::following()?;
    let limit = Duration::from_secs(20);
    let tl = google_target_code(target_lang);

    let url = format!(
        "https://translate.googleapis.com/translate_a/t?client=dict-chrome-ex&sl=auto&tl={tl}"
    );
    let form: Vec<(&str, &str)> = segments.iter().map(|s| ("q", s.as_str())).collect();

    let resp = client
        .post(&url)
        .header(
            reqwest::header::USER_AGENT,
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        )
        .form(&form)
        .timeout(limit)
        .send()
        .await;

    if let Ok(r) = resp {
        if r.status().is_success() {
            if let Ok(text) = r.text().await {
                if let Ok(parsed) = parse_google_t_response(&text, segments.len()) {
                    return Ok(parsed);
                }
            }
        }
    }

    // Fallback to translate_a/single per segment when /translate_a/t rejects batch or format
    let mut translations = Vec::with_capacity(segments.len());
    let mut detected = None;
    for seg in segments {
        let single_res = client
            .get("https://translate.googleapis.com/translate_a/single")
            .query(&[
                ("client", "gtx"),
                ("sl", "auto"),
                ("tl", tl),
                ("dt", "t"),
                ("q", seg.as_str()),
            ])
            .header(
                reqwest::header::USER_AGENT,
                "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .timeout(limit)
            .send()
            .await;
        match single_res {
            Ok(r) if r.status().is_success() => {
                let text = r.text().await.unwrap_or_default();
                match parse_google_single_response(&text) {
                    Ok((tr, src)) => {
                        if detected.is_none() {
                            detected = src;
                        }
                        translations.push(Some(tr));
                    }
                    Err(_) => translations.push(None),
                }
            }
            _ => translations.push(None),
        }
    }

    if translations.iter().all(|t| t.is_none()) {
        return Err("无法连接 Google 翻译服务，请检查网络或在「设置 → 翻译」切换为 AI / DeepL 等引擎".into());
    }

    Ok((translations, detected))
}

async fn translate_deepl(
    cfg: &TranslationConfig,
    api_key_override: Option<&str>,
    segments: &[String],
    target_lang: &str,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let api_key = api_key_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| load_translation_api_key("deepl"))
        .ok_or_else(|| "请先在「设置 → 翻译」中填写 DeepL API Key".to_string())?;

    let endpoint = if !cfg.deepl_endpoint.trim().is_empty() {
        ai_endpoint(&cfg.deepl_endpoint)?;
        cfg.deepl_endpoint.trim().to_string()
    } else if api_key.ends_with(":fx") {
        "https://api-free.deepl.com/v2/translate".to_string()
    } else {
        "https://api.deepl.com/v2/translate".to_string()
    };

    let client = crate::http::following()?;

    let body = json!({
        "text": segments,
        "target_lang": deepl_target_code(target_lang),
        "tag_handling": "html",
    });

    let resp = client
        .post(&endpoint)
        .header(reqwest::header::AUTHORIZATION, format!("DeepL-Auth-Key {api_key}"))
        .json(&body)
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|e| format!("无法连接 DeepL: {e}"))?;

    let status = resp.status();
    let raw = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "DeepL 接口返回错误 ({status}): {}",
            raw.chars().take(240).collect::<String>()
        ));
    }

    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("解析 DeepL 响应失败: {e}"))?;
    let items = v
        .get("translations")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "DeepL 响应缺少 translations 字段".to_string())?;

    let mut detected = None;
    let mut out = Vec::with_capacity(segments.len());
    for item in items {
        if detected.is_none() {
            detected = item
                .get("detected_source_language")
                .and_then(|s| s.as_str())
                .map(|s| s.to_ascii_lowercase());
        }
        out.push(item.get("text").and_then(|s| s.as_str()).map(|s| s.to_string()));
    }
    while out.len() < segments.len() {
        out.push(None);
    }
    Ok((out, detected))
}

async fn translate_microsoft(
    cfg: &TranslationConfig,
    api_key_override: Option<&str>,
    segments: &[String],
    target_lang: &str,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let api_key = api_key_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| load_translation_api_key("microsoft"))
        .ok_or_else(|| "请先在「设置 → 翻译」中填写微软翻译 Subscription Key".to_string())?;

    let client = crate::http::following()?;

    let mut req = client
        .post("https://api.cognitive.microsofttranslator.com/translate")
        .timeout(Duration::from_secs(25))
        .query(&[
            ("api-version", "3.0"),
            ("to", microsoft_target_code(target_lang)),
            ("textType", "html"),
        ])
        .header("Ocp-Apim-Subscription-Key", api_key);

    let region = cfg.microsoft_region.trim();
    if !region.is_empty() && !region.eq_ignore_ascii_case("global") {
        req = req.header("Ocp-Apim-Subscription-Region", region);
    }

    let payload: Vec<Value> = segments.iter().map(|s| json!({ "Text": s })).collect();
    let resp = req
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("无法连接微软翻译: {e}"))?;

    let status = resp.status();
    let raw = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "微软翻译接口返回错误 ({status}): {}",
            raw.chars().take(240).collect::<String>()
        ));
    }

    let arr: Vec<Value> =
        serde_json::from_str(&raw).map_err(|e| format!("解析微软翻译响应失败: {e}"))?;
    let mut detected = None;
    let mut out = Vec::with_capacity(segments.len());
    for item in arr {
        if detected.is_none() {
            detected = item
                .get("detectedLanguage")
                .and_then(|d| d.get("language"))
                .and_then(|l| l.as_str())
                .map(|s| s.to_string());
        }
        let text = item
            .get("translations")
            .and_then(|t| t.as_array())
            .and_then(|t| t.first())
            .and_then(|t| t.get("text"))
            .and_then(|s| s.as_str())
            .map(|s| s.to_string());
        out.push(text);
    }
    while out.len() < segments.len() {
        out.push(None);
    }
    Ok((out, detected))
}

/// The page translation of Microsoft Edge, which needs no key (the engine `bing`).
const EDGE_TRANSLATE: &str = "https://edge.microsoft.com/translate/translatetext";
const EDGE_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
/// What one request carries at most: texts, and their characters together.
const EDGE_BATCH_TEXTS: usize = 50;
const EDGE_BATCH_CHARS: usize = 5_000;

/// A piece of a segment: text as the reader sees it (entities read), or one of its tags as
/// written (`<a i="0">`, `</a>`, `<br i="4">`).
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    Tag(String),
}

/// How a tag is named to the service, which translates plain text: `<x3>`, `</x3>`, `<x3/>`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Open(usize),
    Close(usize),
    Void(usize),
}

fn read_entity(rest: &str) -> Option<(char, usize)> {
    let end = rest.bytes().take(12).position(|b| b == b';')?;
    let name = &rest[1..end];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((c, end + 1))
}

fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

/// Whether `tag` (from `<` to `>`) is one of a segment's tags: a name, at most the `i`
/// attribute the reader numbers it with, and nothing else.
fn is_segment_tag(tag: &str) -> bool {
    let inner = tag[1..tag.len() - 1].trim_end_matches('/').trim();
    let inner = inner.strip_prefix('/').unwrap_or(inner);
    let mut parts = inner.split_whitespace();
    let name_ok = parts.next().is_some_and(|n| {
        n.starts_with(|c: char| c.is_ascii_alphabetic()) && n.chars().all(|c| c.is_ascii_alphanumeric())
    });
    let attribute_ok = match parts.next() {
        None => true,
        Some(a) => a
            .strip_prefix("i=\"")
            .and_then(|a| a.strip_suffix('"'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())),
    };
    name_ok && attribute_ok && parts.next().is_none()
}

fn segment_pieces(segment: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let mut rest = segment;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            if let Some(end) = rest.find('>') {
                if is_segment_tag(&rest[..=end]) {
                    if !text.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(Piece::Tag(rest[..=end].to_string()));
                    rest = &rest[end + 1..];
                    continue;
                }
            }
        } else if c == '&' {
            if let Some((read, len)) = read_entity(rest) {
                text.push(read);
                rest = &rest[len..];
                continue;
            }
        }
        text.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    pieces
}

/// The marks of a segment's tags, in order: a closing tag takes the number of the tag it
/// closes, and a tag nothing closes stands alone.
fn segment_marks(pieces: &[Piece]) -> Vec<Mark> {
    let tags: Vec<&str> = pieces
        .iter()
        .filter_map(|p| match p {
            Piece::Tag(t) => Some(t.as_str()),
            Piece::Text(_) => None,
        })
        .collect();
    let name = |tag: &str| {
        tag.trim_start_matches(['<', '/'])
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    let mut marks: Vec<Mark> = (0..tags.len()).map(Mark::Void).collect();
    let mut open: Vec<usize> = Vec::new();
    for (k, tag) in tags.iter().enumerate() {
        if tag.starts_with("</") {
            if let Some(at) = open.iter().rposition(|&o| name(tags[o]) == name(tag)) {
                let o = open[at];
                open.truncate(at);
                marks[o] = Mark::Open(o);
                marks[k] = Mark::Close(o);
            }
        } else if !tag.ends_with("/>") {
            open.push(k);
        }
    }
    marks
}

fn write_mark(mark: Mark, out: &mut String) {
    match mark {
        Mark::Open(n) => out.push_str(&format!("<x{n}>")),
        Mark::Close(n) => out.push_str(&format!("</x{n}>")),
        Mark::Void(n) => out.push_str(&format!("<x{n}/>")),
    }
}

/// The segment as plain text with its tags marked.
fn marked_text(pieces: &[Piece], marks: &[Mark]) -> String {
    let mut out = String::new();
    let mut k = 0;
    for piece in pieces {
        match piece {
            Piece::Text(t) => out.push_str(t),
            Piece::Tag(_) => {
                write_mark(marks[k], &mut out);
                k += 1;
            }
        }
    }
    out
}

/// Reads a mark at the start of `rest` (the service may put spaces inside it).
fn read_mark(rest: &str) -> Option<(Mark, usize)> {
    let end = rest.bytes().take(16).position(|b| b == b'>')?;
    let inner: String = rest[1..end].chars().filter(|c| !c.is_whitespace()).collect();
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(i) => (true, i),
        None => (false, inner.as_str()),
    };
    let (void, inner) = match inner.strip_suffix('/') {
        Some(i) => (true, i),
        None => (false, inner),
    };
    let digits = inner.strip_prefix(['x', 'X'])?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) || (closing && void) {
        return None;
    }
    let n = digits.parse().ok()?;
    Some((if closing { Mark::Close(n) } else if void { Mark::Void(n) } else { Mark::Open(n) }, end + 1))
}

/// The translated segment with its tags put back, when the service kept every mark: each
/// once, the pairs opening before they close and nested as tags are. Otherwise nothing, and
/// the segment's texts are translated one by one instead.
fn restore_marked(translated: &str, pieces: &[Piece], marks: &[Mark]) -> Option<String> {
    let tags: Vec<&str> = pieces
        .iter()
        .filter_map(|p| match p {
            Piece::Tag(t) => Some(t.as_str()),
            Piece::Text(_) => None,
        })
        .collect();
    let mut out = String::new();
    if tags.is_empty() {
        // Nothing was marked, so nothing in the answer is a mark.
        escape_text(translated, &mut out);
        return Some(out);
    }
    let mut text = String::new();
    let mut seen = vec![false; tags.len()];
    let mut open: Vec<usize> = Vec::new();
    let mut rest = translated;
    while let Some(c) = rest.chars().next() {
        if c == '<' {
            if let Some((mark, len)) = read_mark(rest) {
                let k = match mark {
                    Mark::Open(n) => {
                        open.push(n);
                        n
                    }
                    Mark::Void(n) => n,
                    Mark::Close(n) => {
                        if open.pop() != Some(n) {
                            return None;
                        }
                        marks.iter().position(|m| *m == Mark::Close(n))?
                    }
                };
                if marks.get(k) != Some(&mark) || std::mem::replace(seen.get_mut(k)?, true) {
                    return None;
                }
                escape_text(&text, &mut out);
                text.clear();
                out.push_str(tags[k]);
                rest = &rest[len..];
                continue;
            }
        }
        text.push(c);
        rest = &rest[c.len_utf8()..];
    }
    escape_text(&text, &mut out);
    (open.is_empty() && seen.iter().all(|s| *s)).then_some(out)
}

/// One request to Edge's translation: a translation for each text, and the language found.
async fn edge_request(
    client: &reqwest::Client,
    texts: &[&str],
    target_lang: &str,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let resp = client
        .post(EDGE_TRANSLATE)
        .timeout(Duration::from_secs(25))
        .query(&[("from", ""), ("to", microsoft_target_code(target_lang)), ("isEnterpriseClient", "false")])
        .header(reqwest::header::USER_AGENT, EDGE_USER_AGENT)
        .json(&texts)
        .send()
        .await
        .map_err(|e| format!("无法连接微软翻译: {e}"))?;
    let status = resp.status();
    let raw = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "微软翻译接口返回错误 ({status}): {}",
            raw.chars().take(240).collect::<String>()
        ));
    }
    let arr: Vec<Value> =
        serde_json::from_str(&raw).map_err(|e| format!("解析微软翻译响应失败: {e}"))?;
    let mut detected = None;
    let mut out = Vec::with_capacity(texts.len());
    for item in arr {
        if detected.is_none() {
            detected = item
                .get("detectedLanguage")
                .and_then(|d| d.get("language"))
                .and_then(|l| l.as_str())
                .map(|s| s.to_string());
        }
        out.push(
            item.get("translations")
                .and_then(|t| t.as_array())
                .and_then(|t| t.first())
                .and_then(|t| t.get("text"))
                .and_then(|s| s.as_str())
                .map(|s| s.to_string()),
        );
    }
    out.resize(texts.len(), None);
    Ok((out, detected))
}

/// `texts` translated in as many requests as their size takes, one after another.
async fn edge_translate(
    client: &reqwest::Client,
    texts: &[String],
    target_lang: &str,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let mut out = Vec::with_capacity(texts.len());
    let mut detected = None;
    let mut start = 0;
    while start < texts.len() {
        let mut end = start;
        let mut chars = 0;
        while end < texts.len() && end - start < EDGE_BATCH_TEXTS {
            let n = texts[end].chars().count();
            if end > start && chars + n > EDGE_BATCH_CHARS {
                break;
            }
            chars += n;
            end += 1;
        }
        let batch: Vec<&str> = texts[start..end].iter().map(String::as_str).collect();
        let (translated, found) = edge_request(client, &batch, target_lang).await?;
        out.extend(translated);
        detected = detected.or(found);
        start = end;
    }
    Ok((out, detected))
}

/// Microsoft's translation without a key. The service reads plain text, so a segment's tags
/// go as marks and come back in their places; where it did not keep them, the texts between
/// the tags are translated one by one and the tags stay where they were.
async fn translate_bing(
    segments: &[String],
    target_lang: &str,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let client = crate::http::following()?;
    let parsed: Vec<(Vec<Piece>, Vec<Mark>)> = segments
        .iter()
        .map(|s| {
            let pieces = segment_pieces(s);
            let marks = segment_marks(&pieces);
            (pieces, marks)
        })
        .collect();
    let texts: Vec<String> = parsed.iter().map(|(p, m)| marked_text(p, m)).collect();
    let (translated, detected) = edge_translate(client, &texts, target_lang).await?;

    let mut out: Vec<Option<String>> = Vec::with_capacity(segments.len());
    // Segments whose marks did not come back whole: (segment, its texts' places in `runs`).
    let mut again: Vec<usize> = Vec::new();
    let mut runs: Vec<String> = Vec::new();
    for (i, translation) in translated.into_iter().enumerate() {
        let (pieces, marks) = &parsed[i];
        let restored = translation.as_deref().and_then(|t| restore_marked(t, pieces, marks));
        if restored.is_none() && translation.is_some() && !marks.is_empty() {
            again.push(i);
            runs.extend(pieces.iter().filter_map(|p| match p {
                Piece::Text(t) if !t.trim().is_empty() => Some(t.trim().to_string()),
                _ => None,
            }));
        }
        out.push(restored);
    }
    if !again.is_empty() {
        let (translated, _) = edge_translate(client, &runs, target_lang).await?;
        let mut translated = translated.into_iter();
        for i in again {
            let mut whole = String::new();
            let mut complete = true;
            for piece in &parsed[i].0 {
                match piece {
                    Piece::Tag(tag) => whole.push_str(tag),
                    Piece::Text(text) if text.trim().is_empty() => escape_text(text, &mut whole),
                    Piece::Text(text) => match translated.next().flatten() {
                        Some(t) => {
                            // The spaces around the text stay as the letter has them.
                            let lead = &text[..text.len() - text.trim_start().len()];
                            let tail = &text[text.trim_end().len()..];
                            escape_text(lead, &mut whole);
                            escape_text(t.trim(), &mut whole);
                            escape_text(tail, &mut whole);
                        }
                        None => complete = false,
                    },
                }
            }
            out[i] = complete.then_some(whole);
        }
    }
    Ok((out, detected))
}

async fn translate_llm(
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
    segments: &[String],
    target_lang: &str,
    options: crate::ai::ChatOptions<'_>,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    let target_name = target_language_prompt_name(target_lang);
    let system_prompt = format!(
        r#"你是 Waft 的专业邮件翻译引擎。请将输入的 segments 数组逐项精准、地道地翻译为 {target_name}。

严格规则：
1. 返回的 JSON 中 "translations" 数组长度必须与输入 segments 完全一致，且顺序一一对应。
2. 每个片段中带编号 `i` 的 HTML 占位标签（例如 `<a i="0">...</a>`、`<b i="1">...</b>`、`<i i="2">...</i>`、`<span i="3">...</span>`、`<br i="4">`、`<img i="5">`）必须原封不动保留标签名与 `i` 属性编号，只翻译标签包裹的文本，绝不可改写属性或丢弃 `<img i="...">` / `<br i="...">`。
3. 专有名词、品牌名、人名、邮箱、URL、代码、金额与验证码保留原貌或按习惯准确表达。
4. 如果某一段已经是目标语言或无需翻译，请原样保留该段（含占位标签）。
5. 仅返回严格 JSON（不要 markdown 代码块）：
{{
  "detectedLanguage": "检测到的主要源语言代码，如 en / ja / zh",
  "translations": ["对应第0段译文", "对应第1段译文"]
}}"#
    );

    let payload = json!({
        "targetLanguage": target_lang,
        "segments": segments,
    });

    let raw = chat_completion_with_options(
        base_url,
        api_key,
        model,
        &system_prompt,
        &serde_json::to_string(&payload).unwrap_or_default(),
        true,
        options,
    )
    .await?;

    let v = parse_json_value(&raw)?;
    let arr = v
        .get("translations")
        .and_then(|x| x.as_array())
        .ok_or_else(|| "AI 翻译未返回 translations 数组".to_string())?;

    if arr.len() != segments.len() {
        return Err(format!(
            "AI 翻译返回段数不匹配（期望 {}，收到 {}）",
            segments.len(),
            arr.len()
        ));
    }

    let detected = v
        .get("detectedLanguage")
        .and_then(|s| s.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_string());

    let out = arr
        .iter()
        .map(|item| item.as_str().map(|s| s.to_string()))
        .collect();
    Ok((out, detected))
}

async fn run_engine(
    cfg: &TranslationConfig,
    ai_cfg: &AiConfig,
    api_key_override: Option<&str>,
    segments: &[String],
    target_lang: &str,
) -> Result<(Vec<Option<String>>, Option<String>), String> {
    match cfg.provider.as_str() {
        "ai" => {
            let key = load_ai_api_key(&ai_cfg.provider_preset, &ai_cfg.base_url);
            let is_local = local_ai(&ai_cfg.base_url);
            if !ai_cfg.enabled || (key.is_none() && !is_local) {
                return Err("请先在「设置 → AI 与安全」中启用 AI 助手并配置 API Key".into());
            }
            translate_llm(
                &ai_cfg.base_url,
                key.as_deref(),
                &ai_cfg.model,
                segments,
                target_lang,
                ai_cfg.into(),
            )
            .await
        }
        "custom_llm" => {
            if cfg.custom_base_url.trim().is_empty() || cfg.custom_model.trim().is_empty() {
                return Err("请先在「设置 → 翻译」中填写自定义 AI 翻译的 Base URL 与模型名称".into());
            }
            ai_endpoint(&cfg.custom_base_url)?;
            let key = api_key_override
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .or_else(|| load_translation_api_key("custom_llm"));
            if key.is_none() && !local_ai(&cfg.custom_base_url) {
                return Err("请先在「设置 → 翻译」中填写自定义 AI 翻译的 API Key".into());
            }
            translate_llm(
                &cfg.custom_base_url,
                key.as_deref(),
                &cfg.custom_model,
                segments,
                target_lang,
                Default::default(),
            )
            .await
        }
        "deepl" => translate_deepl(cfg, api_key_override, segments, target_lang).await,
        "microsoft" => translate_microsoft(cfg, api_key_override, segments, target_lang).await,
        "bing" => translate_bing(segments, target_lang).await,
        _ => translate_google(segments, target_lang).await,
    }
}

pub async fn translate_batch(
    cfg: &TranslationConfig,
    ai_cfg: &AiConfig,
    db: &Database,
    req: &TranslateSegmentsRequest,
) -> Result<TranslateSegmentsResponse, String> {
    let ui_language = db.get_settings().map(|s| s.language).unwrap_or_default();
    let target_lang = effective_translation_target(
        if req.target_lang.trim().is_empty() {
            &cfg.target_language
        } else {
            &req.target_lang
        },
        &ui_language,
    );
    let target_lang = target_lang.as_str();
    let provider_label = provider_display_name(&cfg.provider).to_string();

    if req.segments.is_empty() {
        return Ok(TranslateSegmentsResponse {
            translations: vec![],
            detected_language: None,
            provider: cfg.provider.clone(),
            provider_label,
            from_cache: false,
        });
    }

    let model_variant = match cfg.provider.as_str() {
        "ai" => ai_cfg.model.as_str(),
        "custom_llm" => cfg.custom_model.as_str(),
        _ => "",
    };
    let cache_key = compute_cache_key(&cfg.provider, model_variant, target_lang, &req.segments);

    if !req.force_refresh {
        if let Ok(Some((cached, source_lang))) = db.get_translation_cache(&cache_key) {
            if cached.len() == req.segments.len() {
                return Ok(TranslateSegmentsResponse {
                    translations: cached,
                    detected_language: source_lang,
                    provider: cfg.provider.clone(),
                    provider_label,
                    from_cache: true,
                });
            }
        }
    }

    let (translations, detected_language) =
        run_engine(cfg, ai_cfg, None, &req.segments, target_lang).await?;

    if translations.iter().any(|t| t.is_some()) {
        let _ = db.put_translation_cache(
            &cache_key,
            &req.message_id,
            target_lang,
            &cfg.provider,
            detected_language.as_deref(),
            &translations,
        );
    }

    Ok(TranslateSegmentsResponse {
        translations,
        detected_language,
        provider: cfg.provider.clone(),
        provider_label,
        from_cache: false,
    })
}

pub async fn test_translation_engine(
    cfg: &TranslationConfig,
    ai_cfg: &AiConfig,
    api_key_override: Option<&str>,
) -> TranslationTestResult {
    let started = Instant::now();
    let sample = vec!["Hello, your monthly invoice is ready to review.".to_string()];
    match run_engine(cfg, ai_cfg, api_key_override, &sample, &cfg.target_language).await {
        Ok((translations, detected)) => {
            let sample_out = translations
                .into_iter()
                .next()
                .flatten()
                .unwrap_or_default();
            if sample_out.trim().is_empty() {
                TranslationTestResult {
                    ok: false,
                    translated_sample: String::new(),
                    detected_language: detected,
                    message: "翻译服务返回空文本".into(),
                    latency_ms: started.elapsed().as_millis() as u64,
                }
            } else {
                TranslationTestResult {
                    ok: true,
                    translated_sample: sample_out,
                    detected_language: detected,
                    message: format!("{} 连接成功", provider_display_name(&cfg.provider)),
                    latency_ms: started.elapsed().as_millis() as u64,
                }
            }
        }
        Err(err) => TranslationTestResult {
            ok: false,
            translated_sample: String::new(),
            detected_language: None,
            message: err,
            latency_ms: started.elapsed().as_millis() as u64,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(segment: &str) -> (Vec<Piece>, Vec<Mark>, String) {
        let pieces = segment_pieces(segment);
        let marks = segment_marks(&pieces);
        let text = marked_text(&pieces, &marks);
        (pieces, marks, text)
    }

    #[test]
    fn a_segment_goes_to_the_keyless_engine_as_text_with_its_tags_marked() {
        let (_, _, text) = marked(r#"Hello, your <b i="0">invoice</b> is ready.<br i="1">Tom &amp; Ann &lt;3 &#20320;&nbsp;x <img i="2">"#);
        assert_eq!(text, "Hello, your <x0>invoice</x0> is ready.<x2/>Tom & Ann <3 你\u{a0}x <x3/>");
        // What is not one of the reader's tags is text, and an entity it does not know stays.
        let (pieces, marks, text) = marked(r#"a < b, <script>x</script> <a href="x">y</a> &unknown; 5>4"#);
        assert_eq!(text, "a < b, <x0>x</x0> <a href=\"x\">y<x2/> &unknown; 5>4");
        assert_eq!(marks, vec![Mark::Open(0), Mark::Close(0), Mark::Void(2)]);
        assert_eq!(pieces.iter().filter(|p| matches!(p, Piece::Tag(_))).count(), 3);
        // Nested tags close in their own order, and a tag nothing closes stands alone.
        let (_, marks, _) = marked(r#"<span i="0">a<i i="1">b</i><br i="2"></span></u>"#);
        assert_eq!(marks, vec![Mark::Open(0), Mark::Open(1), Mark::Close(1), Mark::Void(3), Mark::Close(0), Mark::Void(5)]);
    }

    #[test]
    fn the_keyless_engine_s_marks_become_the_tags_again_only_when_all_came_back() {
        let (pieces, marks, _) = marked(r#"See <a i="0">the <b i="1">portal</b></a> now<br i="2">A &amp; B"#);
        let back = |t: &str| restore_marked(t, &pieces, &marks);
        // Moved, spaced, and with text that needs escaping.
        assert_eq!(
            back("现在< x4 / >请看 <x0>这个<x1>门户</ x1></x0> A & B < C").as_deref(),
            Some(r#"现在<br i="2">请看 <a i="0">这个<b i="1">门户</b></a> A &amp; B &lt; C"#)
        );
        for broken in [
            "请看 <x0>门户</x0> A & B",                    // marks missing
            "<x0><x1>门户</x0></x1><x4/>",                // crossed
            "</x0><x1>门户</x1><x0><x4/>",                // closed before it opened
            "<x0><x1>门户</x1></x0><x4/><x4/>",           // one twice
            "<x0><x1>门户</x1></x0><x4/><x9/>",           // one that never went
            "<x0><x1>门户</x1></x0><x4>",                 // a lone tag as an opening one
        ] {
            assert_eq!(back(broken), None, "{broken}");
        }
        // No tags: the text comes back escaped.
        let (pieces, marks, _) = marked("5 &lt; 6");
        assert_eq!(restore_marked("5 < 6 <x0>", &pieces, &marks).as_deref(), Some("5 &lt; 6 &lt;x0&gt;"));
    }

    #[test]
    fn parses_google_nested_and_flat_arrays() {
        let nested = r#"[["你好世界","en"],["第二段","en"]]"#;
        let (rows, lang) = parse_google_t_response(nested, 2).expect("nested");
        assert_eq!(rows, vec![Some("你好世界".into()), Some("第二段".into())]);
        assert_eq!(lang.as_deref(), Some("en"));

        let flat = r#"["你好世界","第二段"]"#;
        let (rows2, lang2) = parse_google_t_response(flat, 2).expect("flat");
        assert_eq!(rows2, vec![Some("你好世界".into()), Some("第二段".into())]);
        assert_eq!(lang2, None);

        let single = r#""你好""#;
        let (rows3, _) = parse_google_t_response(single, 1).expect("single");
        assert_eq!(rows3, vec![Some("你好".into())]);
    }

    #[test]
    fn maps_deepl_and_microsoft_language_codes() {
        assert_eq!(deepl_target_code("zh-CN"), "ZH-HANS");
        assert_eq!(deepl_target_code("zh-TW"), "ZH-HANT");
        assert_eq!(deepl_target_code("en"), "EN-US");
        assert_eq!(deepl_target_code("ja"), "JA");

        assert_eq!(microsoft_target_code("zh-CN"), "zh-Hans");
        assert_eq!(microsoft_target_code("zh-TW"), "zh-Hant");
        assert_eq!(microsoft_target_code("ja"), "ja");
    }

    #[test]
    fn sqlite_translation_cache_roundtrip_and_clear() {
        let db = Database::open_in_memory().expect("open");
        let segs = vec!["Hello <a i=\"0\">World</a>".to_string()];
        let key = compute_cache_key("google", "", "zh-CN", &segs);

        assert!(db.get_translation_cache(&key).expect("miss").is_none());

        let tr = vec![Some("你好 <a i=\"0\">世界</a>".to_string())];
        db.put_translation_cache(&key, "m1", "zh-CN", "google", Some("en"), &tr)
            .expect("put");

        let hit = db
            .get_translation_cache(&key)
            .expect("get")
            .expect("expected hit");
        assert_eq!(hit.0, tr);
        assert_eq!(hit.1.as_deref(), Some("en"));

        let removed = db.clear_translation_cache().expect("clear");
        assert_eq!(removed, 1);
        assert!(db.get_translation_cache(&key).expect("after clear").is_none());
    }
}
