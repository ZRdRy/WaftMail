//! Enable the dom to participate in styling by servo
//!

mod device;
mod dom;
mod prefs;
mod presentational_hints;
#[cfg(feature = "svg")]
mod svg_attrs;
mod traversal;
mod user_agent;

pub(crate) use device::{DeviceChanges, make_device, make_media_data};
pub(crate) use dom::BlitzNode;
pub(crate) use prefs::init_stylo_prefs;
pub(crate) use presentational_hints::PresentationalHints;
pub use user_agent::UserAgentStylesheet;

// Recorded geometry belongs to the WebKit version that wrote it. The test
// reader lays out on the calling thread. Never change another test's policy,
// including when an assertion unwinds or a reference is nested.
#[cfg(feature = "webkit-reference")]
std::thread_local! {
    static REFERENCE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(feature = "webkit-reference")]
fn with_metrics<T>(whole: bool, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            REFERENCE.set(self.0);
        }
    }
    let _restore = Restore(REFERENCE.replace(Some(whole)));
    run()
}

/// Compare with captured macOS 26 measurements, including on a newer host.
#[cfg(feature = "webkit-reference")]
pub fn with_webkit_26_metrics<T>(run: impl FnOnce() -> T) -> T {
    with_metrics(true, run)
}

/// Use only for static references captured on macOS 27, never live WebKit.
#[cfg(feature = "webkit-reference")]
pub fn with_webkit_27_metrics<T>(run: impl FnOnce() -> T) -> T {
    with_metrics(false, run)
}

/// WebKit 21624 uses whole CSS pixels for explicit line spacing and the
/// minimum border width of fitted mail. WebKit 22625 retains fractions.
#[inline]
pub(crate) fn whole_css_metrics() -> bool {
    #[cfg(feature = "webkit-reference")]
    if let Some(whole) = REFERENCE.get() {
        return whole;
    }
    #[cfg(target_os = "macos")]
    {
        objc2::available!(macos = 26.0) && !objc2::available!(macos = 27.0)
    }
    #[cfg(not(target_os = "macos"))]
    false
}

use crate::BaseDocument;
use selectors::matching::QuirksMode;
use style::parser::ParserContext;
use style::stylesheets::{CssRuleType, Origin, UrlExtraData};
use style_traits::ParsingMode;

/// A `ParserContext` for parsing author CSS outside of a stylesheet (style
/// attributes, CSSOM setters, `media` attributes, ...).
pub(crate) fn author_parser_context(
    url_data: &UrlExtraData,
    rule_type: CssRuleType,
    quirks_mode: QuirksMode,
) -> ParserContext<'_> {
    ParserContext::new(
        Origin::Author,
        url_data,
        Some(rule_type),
        ParsingMode::DEFAULT,
        quirks_mode,
        /* namespaces = */ Default::default(),
        /* error_reporter = */ None,
        /* use_counters = */ None,
        /* attr_taint = */ Default::default(),
    )
}

impl BaseDocument {
    /// A `ParserContext` for parsing author CSS against this document's URL
    /// and quirks mode.
    pub(crate) fn stylo_parser_context(&self, rule_type: CssRuleType) -> ParserContext<'_> {
        author_parser_context(self.url.url_data(), rule_type, self.stylist.quirks_mode())
    }
}
