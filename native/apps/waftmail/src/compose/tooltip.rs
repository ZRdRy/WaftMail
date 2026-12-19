//! `PressButton`'s tooltip (`src/components/motion/PressButton.tsx`): a Radix tooltip after
//! 380ms, `rounded-md border-strong surface-elevated px-2 py-1 text-[11px] font-medium
//! shadow-md`. GPUI places tooltips by the pointer rather than 6px above the button.

use std::time::Duration;

use gpui::{div, prelude::*, px, AnyView, App, Context, FontWeight, Rgba, SharedString, Window};

use crate::theme::{shadows, Shadow, Theme};

pub(crate) const DELAY: Duration = Duration::from_millis(380);

struct Tip {
    text: SharedString,
    theme: &'static Theme,
    dark: bool,
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

/// `--waftmail-shadow-md` (index.css).
fn shadow_md(dark: bool) -> [Shadow; 2] {
    if dark {
        [Shadow(0., 10., 28., 0., rgba(0, 0, 0, 0.40), false), Shadow(0., 0., 0., 0.5, rgba(255, 255, 255, 0.08), true)]
    } else {
        [Shadow(0., 8., 24., 0., rgba(15, 18, 28, 0.08), false), Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.06), false)]
    }
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .font_family(".SystemUIFont")
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .px(px(8.))
            .py(px(4.))
            .text_size(px(11.))
            .line_height(px(16.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.ink)
            // GPUI sizes a tooltip to its min-content width, where Chinese breaks after every
            // character: one line, as the app's `whitespace-nowrap`.
            .whitespace_nowrap()
            .shadow(shadows(&shadow_md(self.dark)))
            .child(self.text.clone())
    }
}

/// The builder `.tooltip(…)` takes.
pub(crate) fn tip(text: impl Into<SharedString>, theme: &'static Theme, dark: bool) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip { text: text.clone(), theme, dark }).into()
}
