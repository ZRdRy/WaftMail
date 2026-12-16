//! WAFTMAIL: font features every font is resolved with, for an interface whose stylesheet sets
//! `font-feature-settings` on its root. CSS inherits the property into every element of the
//! document, form controls included (Tailwind's preflight says `font-feature-settings:
//! inherit` for them), and an element's own features such as `font-variant-numeric:
//! tabular-nums` add to it. GPUI has no inheritance from the document root for fonts made in
//! code (`gpui::font(".SystemUIFont")` to measure a label), so the defaults are merged in where
//! every font is resolved instead: measuring and painting agree.
//!
//! WaftMail's stylesheet asks for `"cv02", "cv03", "cv04", "cv11"`. In San Francisco they are
//! the open "4", another "J", another ":" and another "+": without them every time, count and
//! code in the interface had a different "4" and ":" than WebKit's, and text after a "4" sat
//! half a pixel further right (a 13px "4" is 7.79px wide with cv02, 8.29px without).
//!
//! Content that doesn't inherit the interface's stylesheet (mail, which WebKit draws in a frame
//! of its own) is laid out and painted inside [`without_default_font_features`].
//!
//! GPUI isn't a member of WaftMail's workspace, so this is tested through the public API in
//! apps/waftmail/tests/interface_font_features.rs.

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
    /// Puts the previous state back however `f` ends.
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            OFF.with(|off| off.set(self.0));
        }
    }
    let _restore = Restore(OFF.with(|off| off.replace(true)));
    f()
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
