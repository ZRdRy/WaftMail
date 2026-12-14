//! How DesktopUpdateCard.tsx draws: the sidebar card (发现新版 Waft …, 更新内容, its main
//! button and 稍后 / 前往下载), the icon it folds to in a collapsed sidebar or after 稍后, and
//! the notes dialog (ModalDialog: a blurred backdrop, the panel coming in on SPRING_GENTLE).
//! Also the clear layer that keeps the window inert while an update installs.

use std::time::{Duration, Instant};

use gpui::{
    deferred, div, percentage, prelude::*, px, Animation, AnimationExt, AnyElement, Context, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, Rgba, SharedString, Transformation, Window,
};

use super::notes::{update_history, update_note_points, History};
use super::{language_tag, Phase, WaftApp};
use crate::app::mail::controls::{press_button, Size, Variant};
use crate::app::mail::probe::probe;
use crate::compose::exact::text_width;
use crate::motion::{Spring, Transition, SPRING_GENTLE, TRANSITION_FAST};
use crate::theme::{shadows, Theme};
use crate::widgets::{icon, tabular_nums};

/// `bg-black/35`, the dialog's backdrop.
const SCRIM: Rgba = Rgba { r: 0., g: 0., b: 0., a: 0.35 };
/// `POINT`: 13px at `leading-[1.65]`.
const POINT_SIZE: f32 = 13.;
const POINT_LINE: f32 = 13. * 1.65;

/// `--waftmail-modal-bg`.
fn modal_bg(t: &Theme) -> Rgba {
    if t.dark { gpui::rgb(0x181a1f) } else { gpui::rgb(0xf8f9fb) }
}

/// The backdrop's fade (TRANSITION_FAST), and the panel's opacity and rise (8px → 0) on
/// SPRING_GENTLE; the panel's scale (0.96 → 1) is `motion::modal_scale`. Whether
/// it is still moving. Under Reduce Motion the rise jumps (a positional spring) and the
/// opacities still move, as framer keeps animating opacity then.
fn entrance(opened: Instant, now: Instant) -> (f32, f32, f32, bool) {
    let mut fade = Transition::at_rest(TRANSITION_FAST, 0.);
    fade.animate(1., opened);
    let (backdrop, faded) = fade.sample(now);
    let mut opacity = Spring::at_rest(SPRING_GENTLE, 0.).fading();
    opacity.retarget(1., opened);
    let mut rise = Spring::at_rest(SPRING_GENTLE, 8.);
    rise.retarget(0., opened);
    let (o, _, o_done) = opacity.sample(now);
    let (y, _, y_done) = rise.sample(now);
    (backdrop, o.clamp(0., 1.), y, !(faded && o_done && y_done))
}

/// `LoaderCircle animate-spin` (stopped with Reduce Motion, `motion-reduce:animate-none`), or
/// `RotateCw`.
fn action_icon(id: &'static str, busy: bool, still: bool, color: Rgba) -> AnyElement {
    if !busy {
        return icon("rotate-cw", 14., color).flex_none().into_any_element();
    }
    let svg = icon("loader-circle", 14., color).flex_none();
    if crate::motion::reduced_motion() {
        return svg.into_any_element();
    }
    // The screenshot demos: 0.3 s into the turn.
    if still {
        return svg.with_transformation(Transformation::rotate(percentage(0.3))).into_any_element();
    }
    svg.with_animation(id, Animation::new(Duration::from_secs(1)).repeat(), |svg, delta| {
        svg.with_transformation(Transformation::rotate(percentage(delta)))
    })
    .into_any_element()
}

impl WaftApp {
    /// What the card and the dialog say now: the main button's words, whether it is busy.
    pub(super) fn update_action(&self) -> Option<(String, bool, bool, bool)> {
        let notice = self.updater.notice.as_ref()?;
        let lang = self.lang;
        let installing = self.updater.installing;
        let downloading = notice.phase == Phase::Downloading;
        let failed = notice.phase == Phase::DownloadFailed;
        let busy = installing || downloading;
        let action = lang.t(if installing {
            "正在重启更新…"
        } else if downloading {
            "正在下载更新…"
        } else if failed {
            "重新下载"
        } else {
            "重启更新"
        });
        Some((action, busy, failed, notice.phase == Phase::Ready))
    }

    /// DesktopUpdateCard in the sidebar, between the folders and the footer.
    pub(in crate::app) fn render_update_card(&self, collapsed: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let notice = self.updater.notice.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let title = lang.tf("发现新版 Waft {0}", &[&notice.version]);
        let (action, busy, failed, ready) = self.update_action()?;
        let (installing, checking) = (self.updater.installing, self.updater.checking);

        if collapsed || self.updater.deferred_version.as_deref() == Some(notice.version.as_str()) {
            let border = t.border;
            return Some(
                div()
                    .flex_none()
                    .flex()
                    .justify_center()
                    .mb(px(8.))
                    .child(
                        div()
                            .id("update-collapsed")
                            .relative()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(t.wash)
                            .hover(move |s| s.bg(border))
                            .child(icon("arrow-down-to-line", 14., t.accent))
                            .children(probe("update-collapsed"))
                            .tooltip(crate::compose::tooltip::tip(SharedString::from(title), t, t.dark))
                            .tooltip_show_delay(crate::compose::tooltip::DELAY)
                            .on_click(cx.listener(|app, _, _, cx| app.open_update_notes(cx))),
                    )
                    .into_any_element(),
            );
        }

        let (wash, ink, border) = (t.wash, t.ink, t.border);
        let title_row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .line_height(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.ink)
            .child(icon("arrow-down-to-line", 14., t.accent).flex_none())
            .child(div().min_w_0().break_words().child(title));
        // `mt-0.5 inline-flex min-h-6` in a line of the card's 16px text: the line is a little
        // taller than the button, which sits on its baseline; the button's 2px margin is inside
        // the line.
        let notes_link = div().h(px(25.6)).pt(px(1.6)).ml(px(-6.)).flex().child(
            div()
                .id("update-notes-link")
                .relative()
                .h(px(24.))
                .flex()
                .items_center()
                .gap(px(2.))
                .rounded(px(6.))
                .px(px(6.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .text_color(t.ink_2)
                .hover(move |s| s.bg(wash).text_color(ink))
                .child(lang.t("更新内容"))
                .child(icon("chevron-right", 12., t.ink_2).flex_none())
                .children(probe("update-notes-link"))
                .on_click(cx.listener(|app, _, _, cx| app.open_update_notes(cx))),
        );
        let main = div()
            .id("update-action")
            .relative()
            .min_h(px(28.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded(px(6.))
            .bg(t.wash)
            .px(px(8.))
            .py(px(4.))
            .text_size(px(11.5))
            .line_height(px(11.5 * 1.25))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.accent)
            .when(!(busy || checking), move |d| d.hover(move |s| s.bg(border)))
            .when(busy || checking, |d| d.opacity(0.75))
            .child(action_icon("update-card-spin", busy, self.updater.still_spin, t.accent))
            .child(action)
            .children(probe("update-action"))
            .on_click(cx.listener(move |app, _, window, cx| {
                if busy || app.updater.checking {
                    return;
                }
                if ready {
                    app.open_update_notes(cx);
                } else {
                    app.run_update_action(window, cx);
                }
            }));
        let secondary = div()
            .id("update-secondary")
            .relative()
            .h(px(28.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .px(px(6.))
            .text_size(px(11.))
            .line_height(px(16.5))
            .text_color(t.ink_2)
            .when(!installing, move |d| d.hover(move |s| s.bg(wash)))
            .when(installing, |d| d.opacity(0.6))
            .child(lang.t(if failed { "前往下载" } else { "稍后" }))
            .children(probe("update-secondary"))
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.updater.installing {
                    return;
                }
                if failed {
                    app.open_releases(cx);
                } else {
                    app.defer_update(cx);
                }
            }));
        Some(
            div()
                .id("update-card")
                .relative()
                .flex_none()
                .mx(px(10.))
                .mb(px(8.))
                .rounded(px(12.))
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .px(px(12.))
                .py(px(10.))
                .flex()
                .flex_col()
                .child(title_row)
                .when(failed, |d| {
                    d.child(
                        div()
                            .mt(px(4.))
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .text_color(t.ink_2)
                            .child(lang.t("下载或验证失败，可以重新下载")),
                    )
                })
                .child(notes_link)
                .child(div().mt(px(6.)).flex().flex_wrap().items_center().gap(px(6.)).child(main).child(secondary))
                .children(probe("update-card"))
                .into_any_element(),
        )
    }

    /// The notes dialog (`ModalDialog`), over everything but the toasts.
    pub(in crate::app) fn render_update_notes(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.updater.notes.as_ref()?;
        let notice = self.updater.notice.as_ref()?;
        let (action, busy, failed, _) = self.update_action()?;
        let t = self.theme();
        let lang = self.lang;
        let (installing, checking) = (self.updater.installing, self.updater.checking);
        let now = Instant::now();
        let (backdrop, opacity, rise, moving) = entrance(dialog.opened, now);
        let (scale, scaling) = crate::motion::modal_scale(dialog.opened, now);
        let moving = moving || scaling;
        if moving {
            window.request_animation_frame();
        }
        if !dialog.focus.contains_focused(window, cx) && !dialog.focus.is_focused(window) {
            let focus = dialog.focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        }
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 32.).min(560.);
        let max_height = f32::from(viewport.height) * 0.8;
        let history = update_history(&notice.history, Some(&notice.from), &notice.version, language_tag(lang));
        let (wash, ink) = (t.wash, t.ink);

        let header = div()
            .flex_none()
            .min_h(px(48.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .border_b_1()
            .border_color(t.border_subtle)
            .py(px(8.))
            .pl(px(20.))
            .pr(px(12.))
            .child(
                // `items-baseline`: 自 … 以来 sits on the title's baseline.
                div()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_x(px(10.))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(20.25))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child(lang.tf("更新到 Waft {0}", &[&notice.version])),
                    )
                    .when(history.is_some(), |d| {
                        d.child(
                            div()
                                .mt(px(1.67))
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .text_color(t.ink_2)
                                .child(lang.tf("自 {0} 以来的更新内容", &[&notice.from])),
                        )
                    }),
            )
            .child(
                div()
                    .id("update-notes-close")
                    .relative()
                    .flex_none()
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .text_color(t.ink_2)
                    .hover(move |s| s.bg(wash).text_color(ink))
                    .child(icon("x", 16., t.ink_2))
                    .children(probe("update-notes-close"))
                    .on_click(cx.listener(|app, _, _, cx| app.close_update_notes(cx))),
            );

        // The points' text column: the panel less its border, `px-5` and the point's `pl-4`.
        let text_width_px = width - 2. - 40. - 16.;
        let body_content: Vec<AnyElement> = match &history {
            Some(history) => self.history_sections(history, text_width_px, window),
            None => {
                let points = update_note_points(notice.notes.as_deref());
                if points.is_empty() {
                    let accent = t.accent;
                    // `inline-flex min-h-6` on the baseline of a line of the panel's 16px text:
                    // the line is about a pixel taller than the button, which sits that much
                    // lower (measured against WebKit's render).
                    vec![div()
                        .h(px(25.))
                        .pt(px(1.))
                        .flex()
                        .child(
                            div()
                                .id("update-releases-link")
                                .min_h(px(24.))
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .rounded(px(6.))
                                .text_size(px(13.))
                                .line_height(px(19.5))
                                .text_color(accent)
                                .hover(|s| s.underline())
                                .child(lang.t("更新内容见发布页"))
                                .child(icon("chevron-right", 14., accent).flex_none())
                                .on_click(cx.listener(|app, _, _, cx| app.open_releases(cx))),
                        )
                        .into_any_element()]
                } else {
                    vec![div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .children(points.iter().map(|p| self.note_point(p, None, text_width_px, window)))
                        .into_any_element()]
                }
            }
        };
        let body = div()
            .id("update-notes-body")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&dialog.scroll)
            .px(px(20.))
            .py(px(16.))
            .flex()
            .flex_col()
            .children(body_content);

        let later = (!failed).then(|| {
            press_button(t, "update-notes-later", lang.t("稍后"), None, Variant::Ghost, Size::Md, false, None, installing)
                .relative()
                .children(probe("update-notes-later"))
                .on_click(cx.listener(|app, _, _, cx| {
                    if !app.updater.installing {
                        app.defer_update(cx);
                    }
                }))
        });
        let disabled = busy || checking;
        let primary = press_button(
            t,
            "update-notes-action",
            action,
            Some(action_icon("update-dialog-spin", busy, self.updater.still_spin, gpui::white().into())),
            Variant::Primary,
            Size::Md,
            false,
            None,
            disabled,
        )
        .relative()
        .children(probe("update-notes-action"))
        .on_click(cx.listener(|app, _, window, cx| {
            if !(app.updater.installing || app.updater.checking || app.updater.notice.as_ref().is_some_and(|n| n.phase == Phase::Downloading)) {
                app.run_update_action(window, cx);
            }
        }));
        let footer = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .border_t_1()
            .border_color(t.border_subtle)
            .px(px(16.))
            .py(px(12.))
            .children(later)
            .child(primary);

        let panel = div()
            .id("update-notes")
            .relative()
            .top(px(rise))
            .opacity(opacity)
            .w(px(width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(t.border)
            .bg(modal_bg(t))
            .shadow(shadows(&t.modal_shadow))
            .text_color(t.ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body)
            .child(footer);
        Some(
            deferred(
                div()
                    .id("update-notes-layer")
                    .key_context("UpdateNotes")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(16.))
                    .opacity(backdrop)
                    .bg(SCRIM)
                    .backdrop_blur(px(4.))
                    .occlude()
                    .track_focus(&dialog.focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            app.close_update_notes(cx);
                        }
                    }))
                    // A press beside the dialog closes it (Radix's outside press).
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _: &MouseDownEvent, _, cx| app.close_update_notes(cx)))
                    .child(gpui::scaled(scale, panel)),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }

    /// The history's versions line and its groups: 新功能, 改进, 修复, each with its count.
    fn history_sections(&self, history: &History, text_width_px: f32, window: &Window) -> Vec<AnyElement> {
        let t = self.theme();
        let lang = self.lang;
        let several = history.versions.len() > 1;
        let mut out = Vec::new();
        if several {
            out.push(
                div()
                    .mb(px(12.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.ink_2)
                    .child(lang.tf(
                        "{0} 个版本 · {1} – {2}",
                        &[&history.versions.len().to_string(), history.versions.last().unwrap(), &history.versions[0]],
                    ))
                    .into_any_element(),
            );
        }
        let count = history.groups.len();
        for (ix, group) in history.groups.iter().enumerate() {
            out.push(
                div()
                    .when(ix + 1 < count, |d| d.mb(px(16.)))
                    .child(
                        // `items-baseline`: the count on the heading's baseline.
                        div()
                            .mb(px(6.))
                            .flex()
                            .items_start()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(19.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.ink)
                                    .child(lang.t(group.kind.label())),
                            )
                            .child(
                                div()
                                    .mt(px(0.95))
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(t.ink_3)
                                    .child(group.notes.len().to_string()),
                            ),
                    )
                    .child(div().flex().flex_col().gap(px(8.)).children(group.notes.iter().map(|note| {
                        self.note_point(&note.text, several.then_some(note.version.as_str()), text_width_px, window)
                    })))
                    .into_any_element(),
            );
        }
        out
    }

    /// `POINT`: a 4px dot, the text, and (for several versions) the version it shipped in at
    /// the end of its last line, `ml-2`, or on a line of its own when it does not fit there.
    fn note_point(&self, text: &str, version: Option<&str>, width: f32, window: &Window) -> AnyElement {
        let t = self.theme();
        let tag = version.map(|version| {
            let tag_width = tabular_text_width(window, version, 11.5);
            let (end_x, end_y, lines) = last_line_end(window, text, width);
            let (x, y, lines) = if end_x + 8. + tag_width <= width + 0.5 {
                (end_x + 8., end_y, lines)
            } else {
                (0., end_y + POINT_LINE, lines + 1)
            };
            (version.to_owned(), x, y, lines)
        });
        let height = tag.as_ref().map(|(_, _, _, lines)| *lines as f32 * POINT_LINE);
        div()
            .relative()
            .pl(px(16.))
            .break_words()
            .text_size(px(POINT_SIZE))
            .line_height(px(POINT_LINE))
            .text_color(t.ink)
            .child(div().absolute().left_0().top(px(POINT_SIZE * 0.72)).size(px(4.)).rounded(px(9999.)).bg(t.ink_3))
            .child(div().when_some(height, |d, h| d.min_h(px(h))).child(text.to_owned()))
            .children(tag.map(|(version, x, y, _)| {
                // On the text's baseline: 11.5px in a 21.45px line sits half a pixel lower
                // than centred.
                div()
                    .absolute()
                    .left(px(16. + x))
                    .top(px(y + 0.53))
                    .whitespace_nowrap()
                    .text_size(px(11.5))
                    .line_height(px(POINT_LINE))
                    .font_features(tabular_nums())
                    .text_color(t.ink_3)
                    .child(version)
            }))
            .into_any_element()
    }

    /// `inert` while an update installs: a clear layer over the window takes the pointer
    /// (the notes dialog and the toasts stay above it).
    pub(in crate::app) fn render_install_shield(&self) -> Option<AnyElement> {
        if !self.updater.installing {
            return None;
        }
        Some(deferred(div().id("update-install-shield").absolute().size_full().occlude()).with_priority(2).into_any_element())
    }
}

/// Where the text of a point ends when wrapped at `width`: x and y of its end, and its lines.
fn last_line_end(window: &Window, text: &str, width: f32) -> (f32, f32, usize) {
    let run = gpui::TextRun {
        len: text.len(),
        font: gpui::font(".SystemUIFont"),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
        letter_spacing: Default::default(),
    };
    // `break-words`, as the point is drawn.
    let options = gpui::WrapOptions { overflow_wrap: gpui::OverflowWrap::BreakWord, ..Default::default() };
    let Ok(lines) = window.text_system().shape_text_with_options(text.to_owned().into(), px(POINT_SIZE), &[run], Some(px(width)), None, options) else {
        return (text_width(window, text, POINT_SIZE, FontWeight::NORMAL), 0., 1);
    };
    let Some(line) = lines.last() else { return (0., 0., 1) };
    let count = lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>();
    let end = line.position_for_index(line.len(), px(POINT_LINE)).map_or((0., 0.), |p| (f32::from(p.x), f32::from(p.y)));
    let before: usize = lines.iter().take(lines.len() - 1).map(|l| l.wrap_boundaries().len() + 1).sum();
    (end.0, end.1 + before as f32 * POINT_LINE, count)
}

/// The width of `text` in tabular figures.
fn tabular_text_width(window: &Window, text: &str, size: f32) -> f32 {
    let mut font = gpui::font(".SystemUIFont");
    font.features = tabular_nums();
    let run = gpui::TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
        letter_spacing: Default::default(),
    };
    f32::from(window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None).width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_reduce_motion_the_panel_fades_in_without_rising() {
        // ModalDialog under `reducedMotion="user"`: `y` and `scale` jump; the backdrop's and the
        // panel's opacities still run.
        crate::motion::with_reduced_motion(true, || {
            let opened = Instant::now();
            let (backdrop, opacity, rise, moving) = entrance(opened, opened + Duration::from_millis(60));
            assert!(backdrop > 0. && backdrop < 1., "{backdrop}");
            assert!(opacity > 0. && opacity < 1., "{opacity}");
            assert_eq!(rise, 0.);
            assert!(moving);
            let (backdrop, opacity, rise, moving) = entrance(opened, opened + Duration::from_secs(3));
            assert_eq!((backdrop, opacity, rise, moving), (1., 1., 0., false));
        });
        crate::motion::with_reduced_motion(false, || {
            let opened = Instant::now();
            let (_, _, rise, _) = entrance(opened, opened + Duration::from_millis(60));
            assert!(rise > 0., "{rise}");
        });
    }
}
