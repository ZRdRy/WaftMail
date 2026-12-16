//! Interface text. The catalogs are the current app's own (`src/i18n/messages/*.json`), keyed by
//! the Simplified Chinese source text, so both clients always show the same words.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    ZhCn,
    ZhHant,
    En,
    Ja,
    Fr,
    Es,
}

impl Lang {
    pub fn parse(tag: &str) -> Lang {
        match tag {
            "zh-Hant" => Lang::ZhHant,
            "en" => Lang::En,
            "ja" => Lang::Ja,
            "fr" => Lang::Fr,
            "es" => Lang::Es,
            _ => Lang::ZhCn,
        }
    }

    /// The document's `lang` (src/i18n/index.ts), which WebKit picks the system font's
    /// fallbacks and line breaking for; the native text system is given the same
    /// (`TextSystem::set_language`).
    pub fn tag(self) -> &'static str {
        match self {
            Lang::ZhCn => "zh-CN",
            Lang::ZhHant => "zh-Hant",
            Lang::En => "en",
            Lang::Ja => "ja",
            Lang::Fr => "fr",
            Lang::Es => "es",
        }
    }

    fn catalog(self) -> Option<&'static HashMap<String, String>> {
        static CATALOGS: OnceLock<HashMap<&'static str, HashMap<String, String>>> = OnceLock::new();
        let catalogs = CATALOGS.get_or_init(|| {
            let sources = [
                ("zh-Hant", include_str!("../../../../src/i18n/messages/zh-Hant.json")),
                ("en", include_str!("../../../../src/i18n/messages/en.json")),
                ("ja", include_str!("../../../../src/i18n/messages/ja.json")),
                ("fr", include_str!("../../../../src/i18n/messages/fr.json")),
                ("es", include_str!("../../../../src/i18n/messages/es.json")),
            ];
            sources
                .into_iter()
                .map(|(tag, json)| (tag, serde_json::from_str(json).unwrap_or_default()))
                .collect()
        });
        let tag = match self {
            Lang::ZhCn => return None,
            Lang::ZhHant => "zh-Hant",
            Lang::En => "en",
            Lang::Ja => "ja",
            Lang::Fr => "fr",
            Lang::Es => "es",
        };
        catalogs.get(tag)
    }

    /// `uiText(source)`: the translation, or the source text when there is none.
    pub fn t(self, source: &str) -> String {
        self.catalog()
            .and_then(|c| c.get(source))
            .cloned()
            .unwrap_or_else(|| source.to_owned())
    }

    /// `uiDiagnostic`: a message from the mail core, translated whole, as one of the
    /// catalog's texts with values (`连接成功（模型：{0}）`, each value translated in turn), or
    /// after a heading ("标题：detail" or an address before the colon).
    pub fn diagnostic(self, source: &str) -> String {
        if self == Lang::ZhCn || !source.chars().any(is_han) {
            return source.to_owned();
        }
        let exact = self.t(source);
        if exact != source {
            return exact;
        }
        for (key, pattern, indexes) in diagnostic_patterns() {
            if let Some(found) = pattern.captures(source) {
                let mut values = vec![String::new(); indexes.iter().max().map_or(0, |m| m + 1)];
                for (position, index) in indexes.iter().enumerate() {
                    values[*index] = self.diagnostic(&found[position + 1]);
                }
                let values: Vec<&str> = values.iter().map(String::as_str).collect();
                return self.tf(key, &values);
            }
        }
        let Some(at) = source.find([':', '：']) else { return source.to_owned() };
        let (heading, rest) = source.split_at(at);
        let rest = rest.trim_start_matches([':', '：']).trim_start();
        if !heading.chars().any(is_han) {
            return format!("{heading}: {}", self.diagnostic(rest));
        }
        let translated = self.t(heading);
        if translated == heading { source.to_owned() } else { format!("{translated} · {rest}") }
    }

    /// `uiText(source, ...values)` with `{0}`, `{1}` placeholders.
    pub fn tf(self, source: &str, values: &[&str]) -> String {
        let mut text = self.t(source);
        for (i, v) in values.iter().enumerate() {
            text = text.replace(&format!("{{{i}}}"), v);
        }
        text
    }

    pub fn is_cjk(self) -> bool {
        matches!(self, Lang::ZhCn | Lang::ZhHant | Lang::Ja)
    }
}

/// `getDiagnosticPatterns`: every text of the English catalog with values, in the catalog's
/// order, as an expression matching the source text with any values (`(.+?)` each, the
/// whole text), and which value each group is.
fn diagnostic_patterns() -> &'static [(String, regex::Regex, Vec<usize>)] {
    static PATTERNS: OnceLock<Vec<(String, regex::Regex, Vec<usize>)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        let placeholder = regex::Regex::new(r"\{(\d+)\}").unwrap();
        ordered_keys(include_str!("../../../../src/i18n/messages/en.json"))
            .into_iter()
            .filter(|key| placeholder.is_match(key))
            .filter_map(|key| {
                let mut source = String::from("(?s)^");
                let mut indexes = Vec::new();
                let mut last = 0;
                for found in placeholder.captures_iter(&key) {
                    let whole = found.get(0).unwrap();
                    // `prefix`: a text that starts with a value is never matched.
                    if whole.start() == 0 {
                        return None;
                    }
                    source.push_str(&regex::escape(&key[last..whole.start()]));
                    source.push_str("(.+?)");
                    indexes.push(found[1].parse().ok()?);
                    last = whole.end();
                }
                source.push_str(&regex::escape(&key[last..]));
                source.push('$');
                Some((key.clone(), regex::Regex::new(&source).ok()?, indexes))
            })
            .collect()
    })
}

/// The keys of a catalog file, in its order (`Object.keys`).
fn ordered_keys(json: &str) -> Vec<String> {
    struct Keys(Vec<String>);
    impl<'de> serde::Deserialize<'de> for Keys {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct Visit;
            impl<'de> serde::de::Visitor<'de> for Visit {
                type Value = Keys;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("an object of texts")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Keys, A::Error> {
                    let mut keys = Vec::new();
                    while let Some((key, _)) = map.next_entry::<String, serde::de::IgnoredAny>()? {
                        keys.push(key);
                    }
                    Ok(Keys(keys))
                }
            }
            d.deserialize_map(Visit)
        }
    }
    serde_json::from_str::<Keys>(json).map(|k| k.0).unwrap_or_default()
}

/// `\p{Script=Han}` for the characters messages use.
fn is_han(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x2FDF | 0x3005 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303B | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x323AF)
}

#[cfg(test)]
mod tests {
    use super::Lang;

    #[test]
    fn messages_with_values_are_translated_as_the_app_translates_them() {
        assert_eq!(Lang::En.diagnostic("连接成功（模型：deepseek-flash）"), "Connected (model: deepseek-flash)");
        assert_eq!(Lang::Ja.diagnostic("连接成功（模型：deepseek-flash）"), "接続しました（モデル: deepseek-flash）");
        assert_eq!(Lang::En.diagnostic("AI 服务暂时出错（503），请稍后重试"), "The AI service is having trouble (503). Try again later.");
        assert_eq!(Lang::ZhCn.diagnostic("连接成功（模型：deepseek-flash）"), "连接成功（模型：deepseek-flash）");
        // Neither a text of the catalog nor one with a heading it knows: as it came.
        assert_eq!(Lang::En.diagnostic("完全未知的错误"), "完全未知的错误");
    }
}
