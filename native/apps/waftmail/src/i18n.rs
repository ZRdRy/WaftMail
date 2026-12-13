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

    /// `uiDiagnostic`: a message from the mail core, translated whole, or after a heading
    /// ("标题：detail" or an address before the colon). The catalog's placeholder patterns
    /// aren't matched yet, so such a message stays in Chinese.
    pub fn diagnostic(self, source: &str) -> String {
        if self == Lang::ZhCn || !source.chars().any(is_han) {
            return source.to_owned();
        }
        let exact = self.t(source);
        if exact != source {
            return exact;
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

/// `\p{Script=Han}` for the characters messages use.
fn is_han(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x2FDF | 0x3005 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303B | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x323AF)
}
