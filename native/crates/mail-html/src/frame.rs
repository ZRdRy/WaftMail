//! The reader's mail document: the same `srcdoc` template `SandboxedEmailFrame.tsx` builds,
//! so a mail is laid out with exactly the cascade the WebView reader used.

/// How the reader shows a mail body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameTheme {
    /// Light app theme.
    Light,
    /// Dark app theme with "dim mail" on (the default in dark mode): the body is transformed
    /// for dark mode and drawn on the reader's dark background.
    DarkDimmed,
    /// Dark app theme with "dim mail" off: the mail is shown on a white sheet.
    DarkPaper,
}

impl FrameTheme {
    pub fn color_scheme(self) -> &'static str {
        match self {
            FrameTheme::DarkDimmed => "dark",
            FrameTheme::Light | FrameTheme::DarkPaper => "light",
        }
    }
    fn body_padding(self) -> &'static str {
        match self {
            FrameTheme::DarkPaper => "18px 20px",
            _ => "2px 0",
        }
    }
    fn body_bg(self) -> &'static str {
        match self {
            FrameTheme::DarkPaper => "#ffffff",
            _ => "transparent",
        }
    }
    fn text_color(self) -> &'static str {
        match self {
            FrameTheme::DarkDimmed => "#eceef2",
            _ => "#18181c",
        }
    }
    fn link_color(self) -> &'static str {
        match self {
            FrameTheme::DarkDimmed => "#7cb3ff",
            _ => "#1d4ed8",
        }
    }
    fn selection(self) -> &'static str {
        match self {
            FrameTheme::DarkDimmed => "rgba(89,143,255,0.40)",
            _ => "rgba(59,130,246,0.25)",
        }
    }
    /// Text selection colour as RGBA (0-255 channels, alpha 0-1).
    pub fn selection_rgba(self) -> (u8, u8, u8, f32) {
        match self {
            FrameTheme::DarkDimmed => (89, 143, 255, 0.40),
            _ => (59, 130, 246, 0.25),
        }
    }
}

/// `Math.round(14.5 * textZoom * 10) / 10`, formatted like JavaScript numbers.
fn font_size(text_zoom: f32) -> String {
    let v = (14.5 * text_zoom as f64 * 10.0).round() / 10.0;
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// The reader document around a prepared (sanitized, and for `DarkDimmed` dark-transformed)
/// mail body. Mirrors `SandboxedEmailFrame.tsx` line for line; the CSP meta is kept for
/// fidelity, while the native resource loader enforces its rules, except that it also loads
/// `http:` pictures, trying them over `https` first (net.rs).
pub fn frame_document(prepared_html: &str, theme: FrameTheme, text_zoom: f32, allow_remote_images: bool) -> String {
    let color_scheme = theme.color_scheme();
    let remote = if allow_remote_images { "https:" } else { "" };
    format!(
        r#"<!doctype html>
<html style="color-scheme: {color_scheme} !important;">
<head>
<meta charset="utf-8">
<meta name="referrer" content="no-referrer">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data: blob: {remote}; font-src data:; media-src 'none'; frame-src 'none'; form-action 'none';">
<base target="_blank">
<style>
  html, body {{
    margin: 0;
    padding: {padding};
    height: auto !important;
    min-height: 0 !important;
    background: {bg};
    color: {text};
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", sans-serif;
    font-size: {size}px;
    line-height: 1.7;
    word-wrap: break-word;
    -webkit-font-smoothing: auto;
  }}
  html {{ overflow-x: auto !important; overflow-y: hidden !important; }}
  body {{ overflow: visible !important; }}
  ::selection {{ background-color: {selection}; }}
  font.waftmail-tr {{ font: inherit; color: inherit; }}
  table {{ max-width: 100%; }}
  img {{ max-width: 100%; border-radius: 6px; }}
  img:not([height]) {{ height: auto; }}
  a {{ color: {link}; text-decoration: none; }}
  [data-waftmail-link] {{ cursor: pointer; }}
  a:hover {{ text-decoration: underline; }}
  pre, code {{ font-family: ui-monospace, SFMono-Regular, Menlo, monospace; }}
  .waftmail-quote-block {{ display: none; }}
  html.waftmail-quotes-open .waftmail-quote-block {{ display: block; margin-top: 12px; }}
</style>
</head>
<body>{prepared_html}</body>
</html>"#,
        padding = theme.body_padding(),
        bg = theme.body_bg(),
        text = theme.text_color(),
        size = font_size(text_zoom),
        selection = theme.selection(),
        link = theme.link_color(),
    )
}

/// HTML presentational behaviour browsers implement and Blitz does not yet: applied as an
/// extra user-agent sheet (lowest precedence, like presentational hints), so mail CSS still
/// overrides it. Each rule names the browser behaviour it reproduces.
pub const PRESENTATIONAL_SUPPLEMENT: &str = r#"
/* WebKit's html.css lets the row groups and rows pass the table's border colour (its
   bordercolor attribute, or the text colour) down to the cells, whose
   `border-color: inherit` comes from the table's presentational hints. The table's own
   border colour is the text colour, not gray: measured against WebKit, an outset
   `border="4"` table in #336 text draws (93,93,186) and (9,9,18), shaded from #336. */
thead, tbody, tfoot, tr { border-color: inherit; }

/* WebKit's HTMLHRElement: `noshade` without `color` draws the rule solid in dark gray (128)
   whatever the text colour, where Blitz's default sheet follows `currentcolor`. An `<hr>` with
   `color` trades it for `data-waftmail-hr-color` (src/parity.rs). */
hr[noshade]:not([data-waftmail-hr-color]) { border-color: rgb(128, 128, 128); background-color: rgb(128, 128, 128); }
"#;

/// The reader document for a sanitized mail, as `SandboxedEmailFrame.tsx` builds it: for
/// [`FrameTheme::DarkDimmed`] the body first goes through dark layer 1
/// ([`crate::dark::transform_html_for_dark_mode_cached`]; where the app's code throws, the body
/// is used unchanged). For the dark-dimmed theme, then call
/// [`crate::MailDocument::apply_dark_luminance_inversion`] on the document made from it.
pub fn mail_frame_document(
    sanitized: &crate::SanitizedEmail,
    theme: FrameTheme,
    text_zoom: f32,
    allow_remote_images: bool,
) -> String {
    let body = match theme {
        FrameTheme::DarkDimmed => {
            crate::perf::time("waft:dark-layer1", || {
                crate::dark::transform_html_for_dark_mode_cached(&sanitized.html, sanitized.declares_dark_scheme)
            })
        }
        FrameTheme::Light | FrameTheme::DarkPaper => sanitized.html.clone(),
    };
    frame_document(&body, theme, text_zoom, allow_remote_images)
}
