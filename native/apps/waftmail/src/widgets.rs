//! Small building blocks shared by the panes: icons, the "liquid" pill buttons, avatars and
//! hairlines, sized as in the current interface (docs/native-rewrite/02-design-tokens.md).

use gpui::{
    div, prelude::*, px, svg, AbsoluteLength, Div, FontWeight, Hsla, Pixels, Rgba, SharedString,
    Styled, Window,
};

use crate::theme::{avatar_tone, shadows, Theme, LIGHT};

pub fn hsla(c: Rgba) -> Hsla {
    Hsla::from(c)
}

/// A lucide icon from `assets/icons`, drawn in `color`.
pub fn icon(name: &str, size: f32, color: Rgba) -> gpui::Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// Border widths below 1px (0.5px hairlines) and per-side widths.
pub trait Hairline: Styled + Sized {
    fn border_w(mut self, w: f32) -> Self {
        let w: AbsoluteLength = px(w).into();
        let b = &mut self.style().border_widths;
        b.top = Some(w);
        b.right = Some(w);
        b.bottom = Some(w);
        b.left = Some(w);
        self
    }
    fn border_b_w(mut self, w: f32) -> Self {
        self.style().border_widths.bottom = Some(px(w).into());
        self
    }
    fn border_t_w(mut self, w: f32) -> Self {
        self.style().border_widths.top = Some(px(w).into());
        self
    }
    fn border_r_w(mut self, w: f32) -> Self {
        self.style().border_widths.right = Some(px(w).into());
        self
    }
}

impl<T: Styled> Hairline for T {}

/// `.waftmail-liquid-pill`: 32px tall, fully rounded, translucent with a 0.5px edge and a top
/// highlight. Hovering only changes the text colour (index.css wins over the hover classes).
/// `under` is the colour the pill sits on. The pill is filled with its translucent fill
/// already composited over it: WebKit draws an outer box-shadow only outside the border box,
/// GPUI under the whole box, where it showed through the 76% white as a grey tint.
pub fn liquid_pill(t: &Theme, under: Rgba) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(32.))
        .rounded(px(9999.))
        .bg(Theme::over(t.liquid_bg, under))
        .border_w(0.5)
        .border_color(t.liquid_border)
        .shadow(shadows(&t.liquid_shadow))
}

/// A round 32x32 pill holding one icon (sidebar toggle, compose, more).
pub fn icon_pill(t: &Theme, under: Rgba, id: impl Into<gpui::ElementId>, name: &str) -> gpui::Stateful<Div> {
    let (ink2, ink) = (t.ink_2, t.ink);
    liquid_pill(t, under)
        .id(id)
        .w(px(32.))
        .justify_center()
        .text_color(ink2)
        .hover(move |s| s.text_color(ink))
        .child(icon(name, 15., ink2))
}

/// `.waftmail-liquid-seg`: one 34x31 segment inside a pill.
pub fn seg(t: &Theme, id: impl Into<gpui::ElementId>, child: impl IntoElement) -> gpui::Stateful<Div> {
    let (hover_bg, ink) = (t.liquid_hover, t.ink);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(31.))
        .min_w(px(34.))
        .px(px(9.))
        .rounded(px(9999.))
        .text_color(t.ink_2)
        .hover(move |s| s.bg(hover_bg).text_color(ink))
        .child(child)
}

/// `.waftmail-liquid-divider`: 0.5 x 15, border-strong at 65%.
pub fn seg_divider(t: &Theme) -> Div {
    div().w(px(0.5)).h(px(15.)).flex_none().bg(Theme::alpha(t.border_strong, 0.65))
}

/// The monogram avatar (`getAvatarStyle`): a tinted circle with the first letter of the name.
pub fn avatar(t: &Theme, name: &str, email: &str, size: f32, font: f32) -> Div {
    let seed = if email.is_empty() { name } else { email };
    let (bg, fg) = avatar_tone(seed, t.dark);
    let letter: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(9999.))
        .bg(bg)
        .text_color(fg)
        .text_size(px(font))
        .line_height(px(font * 1.5))
        .font_weight(FontWeight::SEMIBOLD)
        .shadow(shadows(&[crate::theme::Shadow(0., 0., 0., 0.5, gpui::Rgba { r: 0., g: 0., b: 0., a: if size >= 36. { 0.08 } else { 0.06 } }, true)]))
        .child(letter)
}

/// The widest of `labels` on one line, as a whole number of pixels: text widths have fractions,
/// and columns that share those out come out a pixel apart on the screen.
pub fn labels_width(window: &Window, labels: &[&str], size: f32, weight: FontWeight) -> f32 {
    let widest = labels.iter().map(|l| crate::compose::exact::text_width(window, l, size, weight)).fold(0., f32::max);
    (widest + 1. / 64.).ceil()
}

/// A row of `count` buttons that are all as wide as the widest of them, so that a longer word
/// on one doesn't make the other look like a smaller button. Where the row has no room for
/// that (long labels in some languages), each keeps at least the width of its own label.
pub fn equal_buttons(count: u16, gap: f32) -> Div {
    div().min_w_0().grid().grid_cols_min_content(count).gap(px(gap))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DialogButton {
    Cancel,
    Main,
    Danger,
}

/// A button under a dialog's question, for `equal_buttons`: 34px tall whatever its kind, its
/// label in the middle. `ring`: reached with the keyboard, drawn over the button so that Tab
/// changes no sizes.
pub fn dialog_button(t: &Theme, id: &'static str, label: String, kind: DialogButton, ring: bool, window: &Window) -> gpui::Stateful<Div> {
    let wash = t.wash;
    let ring_color = if kind == DialogButton::Cancel { t.accent } else { t.ink };
    div()
        .id(id)
        .relative()
        .h(px(34.))
        // Reserve the same space for the outlined cancel button and the filled action.
        .min_w(px(labels_width(window, &[&label], 14., FontWeight::NORMAL) + 26.))
        .px(px(12.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .text_size(px(14.))
        .line_height(px(20.))
        .whitespace_nowrap()
        .map(|d| match kind {
            DialogButton::Cancel => d.hover(move |s| s.bg(wash)),
            // Solid fills behind white labels use the same contrast in both themes.
            DialogButton::Main => d.bg(LIGHT.accent).text_color(gpui::white()),
            DialogButton::Danger => d.bg(LIGHT.red).text_color(gpui::white()),
        })
        .child(label)
        .children(crate::app::probe::probe(id))
        .when(ring || kind == DialogButton::Cancel, |d| {
            let outline = div().absolute().inset_0().rounded(px(8.));
            d.child(if ring { outline.border_2().border_color(ring_color) } else { outline.border_1().border_color(t.border) })
        })
}

/// Text with the given size and the line height the web build inherits (1.5x unless set).
pub fn text(s: impl Into<SharedString>, size: f32, color: Rgba) -> Div {
    div().text_size(px(size)).line_height(px(size * 1.5)).text_color(color).child(s.into())
}

pub fn px_f(v: f32) -> Pixels {
    px(v)
}

/// The interface's `font-feature-settings` (src/styles/index.css, `html, body, #root`), which every
/// element of the document inherits, form controls too (Tailwind's preflight). In San
/// Francisco: the open "4", another "J", ":" and "+". `main` makes them every font's default
/// (`gpui::set_default_font_features`); mail is drawn without them (`Smoothed`), and so is the
/// compose editor, where TipTap's `font-feature-settings: "liga" 0` replaces them (rich-text's
/// fonts name them off). Preflight resets them on `code`, `kbd`, `samp` and `pre`, all in SF
/// Mono here, which has none of them.
pub fn interface_font_features() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(["cv02", "cv03", "cv04", "cv11"].map(|tag| (tag.into(), 1)).to_vec()))
}

/// `tabular-nums`: figures of one width (with the interface's features, which fonts get by
/// default).
pub fn tabular_nums() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

/// Draws its child with macOS font smoothing on, for mail: the reader's frame sets
/// `-webkit-font-smoothing: auto` (SandboxedEmailFrame.tsx) where the rest of the interface
/// is `antialiased` (see `gpui::set_font_smoothing` in main). The frame is a document of its
/// own, so mail doesn't inherit the interface's `font-feature-settings` either: its fonts are
/// resolved without them while it is laid out and drawn.
pub struct Smoothed(pub gpui::AnyElement);

impl gpui::Element for Smoothed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, ()) {
        (gpui::without_default_font_features(|| self.0.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        gpui::without_default_font_features(|| self.0.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        gpui::without_default_font_features(|| gpui::with_font_smoothing(true, || self.0.paint(window, cx)));
    }
}

#[cfg(test)]
mod tests {
    /// `interface_font_features` is the stylesheet's list, which is set once, on the document.
    #[test]
    fn interface_font_features_are_the_stylesheets() {
        // A Windows checkout has CRLF line ends outside native/ (CI run 49243933301).
        let css = include_str!("../../../../src/styles/index.css").replace("\r\n", "\n");
        assert_eq!(css.matches("font-feature-settings").count(), 1, "the stylesheet sets features in more places");
        let document = css.split("html,\nbody,\n#root {").nth(1).expect("the html, body, #root rule");
        let rule = &document[..document.find('}').expect("the rule's end")];
        let line = rule.lines().find(|line| line.contains("font-feature-settings:")).expect("font-feature-settings on the document");
        let tags: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        let ours = super::interface_font_features();
        let ours: Vec<(&str, u32)> = ours.tag_value_list().iter().map(|(tag, value)| (tag.as_str(), *value)).collect();
        assert_eq!(ours, tags.iter().map(|tag| (*tag, 1)).collect::<Vec<_>>());
    }
}
