//! WAFTMAIL: font features every font is resolved with, for an interface whose stylesheet sets
//! `font-feature-settings` on its root. CSS inherits the property into every element of the
//! document, form controls included (Tailwind's preflight says `font-feature-settings:
//! inherit` for them), and an element's own features such as `font-variant-numeric:
//! tabular-nums` add to it. GPUI has no inheritance from the document root for fonts made in
//! code (`gpui::font(".SystemUIFont")` to measure a label), so the defaults are merged in where
//! every font is resolved instead: measuring and painting agree.
//!
//! WaftMail's stylesheet asks for `"cv02", "cv03", "cv04", "cv11"`. In San Francisco they are
//! the open "4" (0.04em narrower), another "J", another ":" and another "+": without them every
//! time, count and code in the interface had a different "4" and ":" than WebKit's, and text
//! after a "4" sat 0.43px further right at 13px.
//!
//! Content that doesn't inherit the interface's stylesheet (mail, which WebKit draws in a frame
//! of its own) is laid out and painted inside [`without_default_font_features`].

use std::{borrow::Cow, cell::Cell, sync::Arc, sync::RwLock};

use crate::{Font, FontFeatures};

static DEFAULTS: RwLock<Option<FontFeatures>> = RwLock::new(None);

thread_local! {
    static OFF: Cell<bool> = const { Cell::new(false) };
}

/// Sets the features every font is resolved with (see the module documentation), as
/// `font-feature-settings` on a document's root. A font's own setting of a feature wins, so a
/// feature can be turned off for one font with value 0. Call it before the first frame:
/// fonts already resolved keep their features.
pub fn set_default_font_features(features: FontFeatures) {
    let features = (!features.tag_value_list().is_empty()).then_some(features);
    *DEFAULTS.write().unwrap_or_else(|e| e.into_inner()) = features;
}

/// Runs `f` with fonts resolved without the default features, for content that doesn't
/// inherit the interface's stylesheet (see [`set_default_font_features`]).
pub fn without_default_font_features<R>(f: impl FnOnce() -> R) -> R {
    let previous = OFF.with(|off| off.replace(true));
    let result = f();
    OFF.with(|off| off.set(previous));
    result
}

/// Whether fonts are being resolved without the default features right now.
pub(crate) fn default_font_features_off() -> bool {
    OFF.with(|off| off.get())
}

/// `font` with the default features it doesn't set itself, unless they are off right now.
pub(crate) fn with_default_font_features(font: &Font) -> Cow<'_, Font> {
    if default_font_features_off() {
        return Cow::Borrowed(font);
    }
    let defaults = DEFAULTS.read().unwrap_or_else(|e| e.into_inner());
    merge(font, defaults.as_ref())
}

fn merge<'a>(font: &'a Font, defaults: Option<&FontFeatures>) -> Cow<'a, Font> {
    let Some(defaults) = defaults else {
        return Cow::Borrowed(font);
    };
    let own = font.features.tag_value_list();
    let missing = defaults
        .tag_value_list()
        .iter()
        .filter(|(tag, _)| !own.iter().any(|(own_tag, _)| own_tag == tag));
    let features: Vec<(String, u32)> = own.iter().cloned().chain(missing.cloned()).collect();
    if features.len() == own.len() {
        return Cow::Borrowed(font);
    }
    let mut font = font.clone();
    font.features = FontFeatures(Arc::new(features));
    Cow::Owned(font)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features(list: &[(&str, u32)]) -> FontFeatures {
        FontFeatures(Arc::new(list.iter().map(|(tag, value)| (tag.to_string(), *value)).collect()))
    }

    #[test]
    fn defaults_add_to_a_fonts_own_features() {
        let defaults = features(&[("cv02", 1), ("cv04", 1)]);
        let plain = crate::font(".SystemUIFont");
        assert!(matches!(merge(&plain, None), Cow::Borrowed(_)));
        assert_eq!(merge(&plain, Some(&defaults)).features.tag_value_list(), defaults.tag_value_list());

        // `tabular-nums` adds to the inherited features.
        let mut numbers = plain.clone();
        numbers.features = features(&[("tnum", 1)]);
        assert_eq!(
            merge(&numbers, Some(&defaults)).features.tag_value_list(),
            features(&[("tnum", 1), ("cv02", 1), ("cv04", 1)]).tag_value_list()
        );

        // A font's own value wins, so 0 turns a default off.
        let mut closed_four = plain.clone();
        closed_four.features = features(&[("cv02", 0)]);
        assert_eq!(
            merge(&closed_four, Some(&defaults)).features.tag_value_list(),
            features(&[("cv02", 0), ("cv04", 1)]).tag_value_list()
        );

        // Nothing to add: the font itself.
        let mut both = plain.clone();
        both.features = features(&[("cv04", 1), ("cv02", 1)]);
        assert!(matches!(merge(&both, Some(&defaults)), Cow::Borrowed(_)));
    }

    #[test]
    fn mail_is_resolved_without_the_defaults() {
        assert!(!default_font_features_off());
        without_default_font_features(|| {
            assert!(default_font_features_off());
            let plain = crate::font(".SystemUIFont");
            assert!(matches!(with_default_font_features(&plain), Cow::Borrowed(_)));
        });
        assert!(!default_font_features_off());
    }
}
