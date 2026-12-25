//! What the account dialogs are built from: `PressButton` (motion/PressButton.tsx) in its
//! sizes and variants, the spinning `Loader2`, the text fields of the forms, and the
//! height-and-opacity reveal motion's `AnimatePresence` gives the panels that open inside a
//! card (`initial={{ opacity: 0, height: 0 }} animate={{ opacity: 1, height: "auto" }}`).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, percentage, prelude::*, px, Animation, AnimationExt, AnyElement, Div, ElementId, FontWeight, Rgba,
    SharedString, Stateful, Transformation,
};

use crate::compose::input::InputStyle;
use crate::theme::{shadows, Theme};
use crate::widgets::icon;

/// `EASE_APPLE` (src/lib/motion.ts): cubic-bezier(0.22, 1, 0.36, 1).
pub(crate) fn ease_apple(t: f32) -> f32 {
    bezier(t, 0.22, 1., 0.36, 1.)
}

/// A CSS cubic-bezier timing function at `t`.
pub(crate) fn bezier(t: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let curve = |u: f32, a: f32, b: f32| 3. * a * u * (1. - u).powi(2) + 3. * b * u.powi(2) * (1. - u) + u.powi(3);
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..28 {
        let mid = (lo + hi) / 2.;
        if curve(mid, x1, x2) < t { lo = mid } else { hi = mid }
    }
    curve((lo + hi) / 2., y1, y2)
}

/// `PressButton`'s variants.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Variant {
    Ghost,
    Subtle,
    Primary,
    Danger,
}

/// The buttons' sizes: 32px tall with 13px text, and 34px with 14px, as a dialog's
/// (`widgets::dialog_button`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Size {
    Sm,
    Md,
}

/// The colours of `bg-[rgba(229,72,77,0.1)]`, the danger button's hover.
const DANGER_HOVER: Rgba = Rgba { r: 229. / 255., g: 72. / 255., b: 77. / 255., a: 0.1 };

/// A `PressButton` with text: `inline-flex items-center gap-1.5 rounded-lg font-medium`, the
/// variant's colours, `disabled:opacity-45`. `leading` is drawn before the text (a spinner,
/// an icon). `full` rounds it fully (`rounded-full`), `pad` replaces the size's side padding
/// (`px-5`, `px-3.5`). The caller adds the click when it is enabled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn press_button(
    t: &'static Theme,
    id: impl Into<ElementId>,
    label: String,
    leading: Option<AnyElement>,
    variant: Variant,
    size: Size,
    full: bool,
    pad: Option<f32>,
    disabled: bool,
) -> Stateful<Div> {
    let (height, side, text, line) = match size {
        Size::Sm => (32., 12., 13., 19.5),
        Size::Md => (34., 14., 14., 21.),
    };
    let side = pad.unwrap_or(side);
    div()
        .id(id)
        .flex_none()
        .h(px(height))
        .px(px(side))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .rounded(px(if full { 999. } else { 8. }))
        .text_size(px(text))
        .line_height(px(line))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .when(variant == Variant::Ghost, |d| {
            d.text_color(t.ink_2).when(!disabled, |d| d.hover(|s| s.bg(t.wash).text_color(t.ink)))
        })
        .when(variant == Variant::Subtle, |d| {
            d.border_1().border_color(t.border_subtle).bg(t.wash).text_color(t.ink).when(!disabled, |d| d.hover(|s| s.bg(t.wash_strong)))
        })
        .when(variant == Variant::Primary, |d| d.bg(t.accent).text_color(gpui::white()).shadow(shadows(&t.shadow_sm)))
        .when(variant == Variant::Danger, |d| d.text_color(t.red).when(!disabled, |d| d.hover(|s| s.bg(DANGER_HOVER))))
        .when(disabled, |d| d.opacity(0.45))
        .children(leading)
        .child(label)
}

/// A button that is only an icon: a 32px square, ghost unless `color` says otherwise, with the
/// tooltip that also names it.
pub(crate) fn icon_button(
    t: &'static Theme,
    id: impl Into<ElementId>,
    glyph: &str,
    glyph_size: f32,
    tooltip: String,
    danger: bool,
    tint: Option<Rgba>,
    disabled: bool,
) -> Stateful<Div> {
    let color = tint.unwrap_or(if danger { t.red } else { t.ink_2 });
    div()
        .id(id)
        .flex_none()
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .when(!disabled && !danger, |d| d.hover(|s| s.bg(t.wash)))
        .when(!disabled && danger, |d| d.hover(|s| s.bg(DANGER_HOVER)))
        .when(disabled, |d| d.opacity(0.45))
        .child(icon(glyph, glyph_size, color))
        .tooltip(crate::compose::tooltip::tip(SharedString::from(tooltip), t, t.dark))
        .tooltip_show_delay(crate::compose::tooltip::DELAY)
}

/// `Loader2 animate-spin`. Under Reduce Motion it stands still, as index.css's
/// `prefers-reduced-motion` rule leaves every CSS animation at its start.
pub(crate) fn spinner(id: impl Into<SharedString>, size: f32, color: Rgba) -> AnyElement {
    if crate::motion::reduced_motion() {
        return icon("loader2", size, color).into_any_element();
    }
    icon("loader2", size, color)
        .with_animation(
            ElementId::Name(id.into()),
            Animation::new(Duration::from_secs(1)).repeat(),
            |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
        )
        .into_any_element()
}

/// The text of the forms' fields: `size`px in ink, the placeholder at half its colour
/// (Tailwind's `::placeholder`), and the system's selection colours.
pub(crate) fn field_style(t: &Theme, size: f32, line_height: f32) -> InputStyle {
    let (selection, selection_inactive) = if t.dark {
        (gpui::rgb(0x3f638b).into(), gpui::rgb(0x464646).into())
    } else {
        (gpui::rgb(0xb3d7ff).into(), gpui::rgb(0xdcdcdc).into())
    };
    InputStyle {
        size,
        line_height,
        weight: FontWeight::NORMAL,
        color: t.ink,
        placeholder: Theme::alpha(t.ink, 0.5),
        selection,
        selection_inactive,
    }
}

/// A panel that opens and closes with motion's height reveal: its height eases between 0 and
/// the content's (measured as it is drawn) and its opacity with it, over `duration`.
/// `WAFT_MOTION_TRACE` set: each frame of a reveal prints `[motion] <id> <ms> <height> <opacity>`,
/// ms on `motion_clock` (the "strip-motion" demos time them against the app's, ui-reference's
/// "motion-" demos).
pub(crate) fn motion_trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WAFT_MOTION_TRACE").is_some())
}

/// Milliseconds since the first call, for the motion traces.
pub(crate) fn motion_clock() -> f64 {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

/// How much later than the opacity the height starts to move: framer-motion measures an
/// `auto` height in the first frame and animates it from the next, one 60 Hz frame later
/// (the app's reveals traced in WebKit: opacity from 2-7 ms after the change, the height from
/// 17-23 ms, both over the 0.16 s `EASE_APPLE` curve).
pub(crate) const HEIGHT_LAG: Duration = Duration::from_micros(16_667);

pub(crate) struct Reveal {
    pub shown: bool,
    since: Option<Instant>,
    generation: u64,
    measured: Rc<Cell<f32>>,
}

impl Reveal {
    /// Already open (or closed), without motion (`initial={false}`).
    pub fn new(shown: bool) -> Self {
        Reveal { shown, since: None, generation: 0, measured: Rc::new(Cell::new(0.)) }
    }

    /// Opens or closes it, moving from where it is.
    pub fn set(&mut self, shown: bool) {
        if shown != self.shown {
            self.shown = shown;
            self.since = Some(Instant::now());
            self.generation += 1;
        }
    }

    /// At the end of its motion now (the screenshots draw the settled state).
    pub fn settle(&mut self) {
        self.since = None;
    }

    /// Whether its motion is over (its height moves `HEIGHT_LAG` after its opacity).
    pub fn settled(&self, duration: Duration) -> bool {
        self.since.is_none_or(|s| s.elapsed() >= duration + HEIGHT_LAG)
    }

    /// The panel: `content` (what is shown, or was shown while closing) at its height, or
    /// `None` once closed. `id` names the motion; each opening or closing starts its own.
    pub fn render(&self, id: &str, content: AnyElement, duration: Duration) -> Option<AnyElement> {
        let done = self.settled(duration);
        if !self.shown && done {
            return None;
        }
        let measured = self.measured.clone();
        let measure = canvas(move |bounds, _, _| measured.set(f32::from(bounds.size.height)), |_, _, _, _| {}).absolute().top_0().left_0().size_full();
        if self.shown && done {
            return Some(div().relative().child(content).child(measure).into_any_element());
        }
        let (measured, shown) = (self.measured.clone(), self.shown);
        let trace = motion_trace().then(|| id.to_owned());
        let (length, lag) = (duration.as_secs_f32(), HEIGHT_LAG.as_secs_f32());
        // Under Reduce Motion framer jumps the height (a positional key) and still fades.
        let reduce = crate::motion::reduced_motion();
        Some(
            div()
                .relative()
                .overflow_hidden()
                .child(div().absolute().top_0().left_0().right_0().child(content).child(measure))
                .with_animation(
                    ElementId::Name(SharedString::from(format!("{id}-{}", self.generation))),
                    Animation::new(duration + HEIGHT_LAG),
                    move |d, delta| {
                        // Seconds in; the opacity moves from now, the height a frame later.
                        let t = delta * (length + lag);
                        let progress = |t: f32| ease_apple((t / length).clamp(0., 1.));
                        let (opacity, height) = (progress(t), if reduce { 1. } else { progress(t - lag) });
                        let (opacity, height) = if shown { (opacity, height) } else { (1. - opacity, 1. - height) };
                        if let Some(id) = &trace {
                            // The height and opacity drawn in this frame.
                            println!("[motion] {id} {:.1} {:.2} {opacity:.3}", motion_clock(), measured.get() * height);
                        }
                        d.h(px(measured.get() * height)).opacity(opacity)
                    },
                )
                .into_any_element(),
        )
    }
}

/// The 立即同步-style text link of the strip and the dialogs: medium, accent text,
/// underlined on hover.
pub(crate) fn text_link(t: &Theme, id: impl Into<ElementId>, label: String) -> Stateful<Div> {
    let accent = t.accent_text;
    div().id(id).flex_none().font_weight(FontWeight::MEDIUM).text_color(accent).hover(|s| s.underline()).child(waftmail_mail_view::skip_ink_text(label))
}
