//! How the dialog is drawn: `SettingsModal`'s panel (820×590, the page list on the left, the
//! page on the right) and the rows of `SettingsRows.tsx`, at WebKit's sizes. Lengths WebKit
//! keeps fractional (0.5px hairlines, kbd keys as wide as their text, the label lines of the
//! signature editor) are measured boxes (`compose::exact`), as GPUI rounds stated lengths.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, deferred, div, img, prelude::*, px, AnyElement, App, Context, Div, FontWeight, Image, ImageFormat, KeyDownEvent,
    MouseButton, MouseDownEvent, RenderImage, Rgba, SharedString, Window,
};

use super::field::FieldStyle;
use super::values::{self, Change, Page};
use super::{SelectPopup, WaftApp};
use crate::app::mail::controls::text_link;

thread_local! {
    /// The selects drawn in the frame being made: with the fields, the dialog's Tab stops.
    static DRAWN_SELECTS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Their choices and values, for opening one from the keyboard.
    static SELECT_CHOICES: std::cell::RefCell<Vec<(&'static str, Vec<(String, String)>, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}
use crate::compose::exact::{exact_box, text_width};
use crate::i18n::Lang;
use crate::motion::{Spring, Transition, Tween, EASE_TAILWIND, SPRING_GENTLE, TRANSITION_FAST};
use crate::scrollbar::{page_scrollbar, GUTTER};
use crate::theme::{shadows, Shadow, Theme};
use crate::widgets::{icon, tabular_nums};

mod ai_page;
mod decision_page;
mod translation_page;

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

const fn hex(v: u32) -> Rgba {
    rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 1.)
}

/// The `--waftmail-settings-*` colours (index.css).
pub struct Palette {
    pub sidebar: Rgba,
    pub bg: Rgba,
    pub card: Rgba,
    pub card_shadow: [Shadow; 2],
    pub nav_active: Rgba,
    pub control: Rgba,
    pub control_hover: Rgba,
}

pub const LIGHT: Palette = Palette {
    sidebar: rgba(244, 245, 248, 0.88),
    bg: hex(0xf5f5f7),
    card: hex(0xffffff),
    card_shadow: [
        Shadow(0., 1., 2., 0., rgba(15, 18, 28, 0.035), false),
        Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.06), false),
    ],
    nav_active: rgba(15, 18, 28, 0.075),
    control: rgba(15, 18, 28, 0.055),
    control_hover: rgba(15, 18, 28, 0.09),
};

pub const DARK: Palette = Palette {
    sidebar: rgba(28, 29, 34, 0.88),
    bg: hex(0x16171b),
    card: hex(0x202127),
    card_shadow: [
        Shadow(0., 1., 0., 0., rgba(255, 255, 255, 0.055), true),
        Shadow(0., 1., 3., 0., rgba(0, 0, 0, 0.28), false),
    ],
    nav_active: rgba(255, 255, 255, 0.105),
    control: rgba(255, 255, 255, 0.085),
    control_hover: rgba(255, 255, 255, 0.13),
};

/// The switch's checked colour (`bg-[#007AFF]`).
const SWITCH_ON: Rgba = hex(0x007aff);
/// `bg-black/32` behind the dialog.
const SCRIM: Rgba = rgba(0, 0, 0, 0.32);

/// The 文字大小 preview's `transition-[font-size] duration-150` (Tailwind's default curve).
const PREVIEW_TWEEN: Tween = Tween { duration: Duration::from_millis(150), ease: EASE_TAILWIND };

/// ModalDialog's entrance: the backdrop fades in over `TRANSITION_FAST`, the panel comes in on
/// `SPRING_GENTLE` (opacity 0 → 1, 8px up; its scale 0.96 → 1 is `motion::modal_scale`).
/// Whether it is still moving. Under Reduce Motion the rise jumps (a positional
/// spring) and the opacities still move, as framer keeps animating opacity then.
pub(super) fn entrance(opened: Instant, now: Instant) -> (f32, f32, f32, bool) {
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

/// A page's entrance (`initial={{ opacity: 0.92, y: 4 }}`, `{ duration: 0.14, ease:
/// EASE_APPLE }`): its opacity, how far below its place it is, and whether it still moves.
/// Under Reduce Motion it is in place at once and only the opacity moves.
pub(super) fn page_entrance(shown: Instant, now: Instant) -> (f32, f32, bool) {
    let mut tween = Transition::at_rest(TRANSITION_FAST, 0.);
    tween.animate(1., shown);
    let (p, done) = tween.sample(now);
    let rise = if crate::motion::reduced_motion() { 0. } else { 4. * (1. - p) };
    (0.92 + 0.08 * p, rise, !done)
}

/// The preview's size at `now` as it moves to `size`, from where `last` had it: a CSS
/// transition over 150 ms (0.01 ms under Reduce Motion, index.css), set off afresh by each new
/// size. Whether it still moves.
pub(super) fn preview_step(last: Option<Transition>, size: f32, now: Instant) -> (Transition, f32, bool) {
    let at_rest = || Transition::at_rest(PREVIEW_TWEEN, size).with_distinct_endpoints();
    let mut tween = last.unwrap_or_else(at_rest);
    if tween.target() != size {
        if crate::motion::reduced_motion() {
            tween = at_rest();
        } else {
            tween.animate(size, now);
        }
    }
    let (shown, done) = tween.sample(now);
    (tween, shown, !done)
}

/// The signature editor's text: 13px ink, the placeholder at half its colour (Tailwind's
/// `::placeholder`), and the system's selection colours.
pub fn field_style(t: &Theme) -> FieldStyle {
    let (selection, selection_inactive) = if t.dark {
        (gpui::rgb(0x3f638b).into(), gpui::rgb(0x464646).into())
    } else {
        (gpui::rgb(0xb3d7ff).into(), gpui::rgb(0xdcdcdc).into())
    };
    FieldStyle { size: 13., line_height: 19.5, color: t.ink, placeholder: Theme::alpha(t.ink, 0.5), selection, selection_inactive }
}

/// The text of a page the native client hasn't got yet.
pub fn not_ported(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhCn => "原生版暂未移植这一页。请在 Waft 桌面版中修改这些设置。",
        Lang::ZhHant => "原生版暫未移植這一頁。請在 Waft 桌面版中修改這些設定。",
        Lang::En => "The native client doesn’t have this page yet. Change these settings in the Waft desktop app.",
        Lang::Ja => "ネイティブ版にはまだこのページがありません。Waft デスクトップ版で設定を変更してください。",
        Lang::Fr => "Le client natif n’a pas encore cette page. Modifiez ces réglages dans l’app de bureau Waft.",
        Lang::Es => "El cliente nativo aún no tiene esta página. Cambia estos ajustes en la app de escritorio de Waft.",
    }
}

/// The app icon of 关于 (`src/assets/providers/waft.png`), decoded once so it is drawn in the
/// first frame the page is shown (an `Image` source is decoded in the background, and shows
/// a frame later).
fn waft_icon(cx: &App) -> Option<Arc<RenderImage>> {
    thread_local! {
        static ICON: std::cell::OnceCell<Option<Arc<RenderImage>>> = const { std::cell::OnceCell::new() };
    }
    ICON.with(|icon| {
        icon.get_or_init(|| {
            Image::from_bytes(ImageFormat::Png, include_bytes!("../../../../../../src/assets/providers/waft.png").to_vec())
                .to_image_data(cx.svg_renderer())
                .ok()
        })
        .clone()
    })
}

/// The shaped width of `text` in `ui-monospace` (the `<kbd>` keys).
fn mono_width(window: &Window, text: &str, size: f32) -> f32 {
    shaped_width(window, text, size, gpui::font(crate::app::MONO))
}

/// The shaped width of `text` in the system font with tabular digits (关于's numbers).
fn tabular_width(window: &Window, text: &str, size: f32) -> f32 {
    let mut font = gpui::font(".SystemUIFont");
    font.features = tabular_nums();
    shaped_width(window, text, size, font)
}

fn shaped_width(window: &Window, text: &str, size: f32, font: gpui::Font) -> f32 {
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

/// A row of a select's list, and the list's padding around its rows.
pub(crate) const SELECT_ITEM: f32 = 22.;
pub(crate) const SELECT_PAD: f32 = 5.;

/// Where a select's list opens: the row of the value it has over the select, as the system's
/// pop-up menu opens, kept 6px inside the window. It stays there while the pointer and the
/// arrow keys move the highlight. (Placed by the highlighted row, the list moved a row under
/// the pointer each time the pointer reached another row, and no row could be clicked.)
pub(crate) fn select_list_top(anchor_top: f32, anchor_height: f32, chosen: usize, list_height: f32, viewport_height: f32) -> f32 {
    let top = anchor_top + (anchor_height - SELECT_ITEM) / 2. - SELECT_PAD - chosen as f32 * SELECT_ITEM;
    top.min(viewport_height - list_height - 6.).max(6.)
}

/// A select's width: its widest choice plus `pl-3 pr-7` (WebKit sizes a `<select>` to fit
/// every option).
fn select_width(window: &Window, labels: &[String]) -> f32 {
    labels.iter().map(|l| text_width(window, l, 13., FontWeight::NORMAL)).fold(0., f32::max).ceil() + 40.
}

/// The 0.5px line between a card's rows (`mx-4 h-[0.5px] bg-border`).
pub(super) fn hairline(t: &Theme) -> Div {
    div().mx(px(16.)).bg(t.border).child(exact_box(0., 0.5))
}

/// `SettingsCard`: its rows with a hairline between each (a row that draws nothing still
/// gets its line, as `NotificationPermissionRow` does in the app).
pub(super) fn card(t: &Theme, p: &Palette, rows: Vec<Option<AnyElement>>) -> Div {
    let mut d = div().flex().flex_col().rounded(px(14.)).bg(p.card).shadow(shadows(&p.card_shadow)).overflow_hidden();
    for (ix, row) in rows.into_iter().enumerate() {
        if ix > 0 {
            d = d.child(hairline(t));
        }
        if let Some(row) = row {
            d = d.child(row);
        }
    }
    d
}

/// The title and description of a row (`text-[13px] leading-snug`, `text-[11px] mt-0.5`).
pub(super) fn row_text(t: &Theme, title: String, description: Option<String>) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().text_size(px(13.)).line_height(px(17.875)).text_color(t.ink).child(title))
        .when_some(description, |d, text| {
            d.child(div().mt(px(2.)).text_size(px(12.)).line_height(px(16.5)).text_color(t.ink_3).child(text))
        })
}

/// The second line of a conversation in the list at 紧凑单行 density (`MessageList.tsx`,
/// `isCompact`): `subject — snippet` in 11.5px, the subject in ink-2 medium, cut at the edge.
pub fn compact_row_line(t: &Theme, subject: &str, snippet: &str) -> AnyElement {
    let text = format!("{subject} — {snippet}");
    let subject_style = gpui::HighlightStyle { color: Some(t.ink_2.into()), font_weight: Some(FontWeight::MEDIUM), ..Default::default() };
    div()
        .mt(px(2.))
        .truncate()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(t.ink_3)
        .child(gpui::StyledText::new(text).with_highlights([(0..subject.len(), subject_style)]))
        .into_any_element()
}

/// `PressButton`'s variants.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    Primary,
    Subtle,
    /// The default: no border or background until hovered.
    Ghost,
}

impl WaftApp {
    pub(super) fn settings_palette(&self) -> &'static Palette {
        if self.theme().dark { &DARK } else { &LIGHT }
    }

    /// `SettingsToggleRow`. The title is the switch's label: clicking it switches too.
    pub(super) fn toggle_row(
        &self,
        id: &'static str,
        title: &str,
        description: Option<&str>,
        on: bool,
        change: impl Fn(&mut WaftApp, bool, &mut Context<WaftApp>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let flip = change.clone();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(12.))
            .min_h(px(46.))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-label")))
                    .min_w_0()
                    .child(row_text(t, lang.t(title), description.map(|d| lang.t(d))))
                    .on_click(cx.listener(move |app, _, _, cx| flip(app, !on, cx))),
            )
            .child(
                div()
                    .id(id)
                    .relative()
                    .flex_none()
                    .w(px(38.))
                    .h(px(22.))
                    .rounded_full()
                    .bg(if on { SWITCH_ON } else { p.control_hover })
                    .child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .left(px(if on { 18. } else { 2. }))
                            .size(px(18.))
                            .rounded_full()
                            .bg(gpui::white())
                            .shadow(shadows(&[Shadow(0., 1., 3., 0., rgba(0, 0, 0, 0.28), false)])),
                    )
                    .children(crate::app::mail::probe::probe(id))
                    .on_click(cx.listener(move |app, _, _, cx| change(app, !on, cx))),
            )
            .into_any_element()
    }

    /// The `<select>` of a row: the chosen label, the up-down chevrons, and the list on click.
    pub(super) fn select_box(&self, id: &'static str, choices: Vec<(String, String)>, current: &str, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let p = self.settings_palette();
        let labels: Vec<String> = choices.iter().map(|(_, l)| l.clone()).collect();
        let width = select_width(window, &labels);
        // A value none of the choices has shows the first, as a `<select>` does.
        let index = choices.iter().position(|(v, _)| v == current).unwrap_or(0);
        let shown = labels.get(index).cloned().unwrap_or_default();
        let bounds = self.settings.select_bounds.clone();
        DRAWN_SELECTS.with(|d| {
            let mut d = d.borrow_mut();
            if !d.contains(&id) {
                d.push(id);
                SELECT_CHOICES.with(|c| c.borrow_mut().push((id, choices.clone(), current.to_string())));
            }
        });
        // `focus-visible:outline-2 outline-offset-2 outline-[var(--waftmail-accent)]`, the
        // outline following the 7px corners out by its offset.
        let ring = self.settings.tab_select == Some((id, true)) && self.settings.focus.as_ref().is_some_and(|f| f.is_focused(window));
        div().flex_none().child(
            div()
                .id(id)
                .relative()
                .when(ring, |d| {
                    d.child(div().absolute().top(px(-4.)).left(px(-4.)).right(px(-4.)).bottom(px(-4.)).rounded(px(11.)).border_2().border_color(t.accent))
                })
                .w(px(width))
                .h(px(32.))
                .rounded(px(7.))
                .bg(p.control)
                .hover(|s| s.bg(p.control_hover))
                .flex()
                .items_center()
                .pl(px(12.))
                .text_size(px(13.))
                .text_color(t.ink)
                .child(div().line_height(px(18.75)).whitespace_nowrap().child(shown))
                .child(div().absolute().right(px(8.)).top(px(9.)).child(icon("chevrons-up-down", 14., t.ink_3)))
                .child(
                    canvas(move |b, _, _| { bounds.borrow_mut().insert(id, b); }, |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                )
                .children(crate::app::mail::probe::probe(id))
                .on_click(cx.listener(move |app, _, window, cx| {
                    let anchor = app.settings.select_bounds.borrow().get(id).copied().unwrap_or_default();
                    let current = choices.get(index).map(|(v, _)| v.clone()).unwrap_or_default();
                    app.settings.select = Some(SelectPopup { id, choices: choices.clone(), current, highlighted: index, anchor });
                    // A click gives the select focus without the ring.
                    app.settings.tab_select = Some((id, false));
                    if let Some(focus) = &app.settings.focus {
                        window.focus(focus, cx);
                    }
                    cx.notify();
                })),
        )
    }

    /// `SettingsSelectRow`. `choices` hold source texts, shown translated.
    pub(super) fn select_row(
        &self,
        id: &'static str,
        title: &str,
        description: Option<&str>,
        choices: Vec<(String, String)>,
        current: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let choices: Vec<(String, String)> = choices.into_iter().map(|(v, l)| (v, lang.t(&l))).collect();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(10.))
            .min_h(px(46.))
            .child(div().flex_1().min_w_0().child(row_text(t, lang.t(title), description.map(|d| lang.t(d)))))
            .child(self.select_box(id, choices, current, window, cx))
            .into_any_element()
    }

    /// The page's button: 32px tall, 12px either side of its 13px medium text; primary
    /// or `subtle`.
    pub(super) fn press_button(&self, id: &'static str, label: String, primary: bool, disabled: bool, window: &Window) -> gpui::Stateful<Div> {
        let variant = if primary { Press::Primary } else { Press::Subtle };
        self.press_button_as(id, label, variant, disabled, window)
    }

    pub(super) fn press_button_as(&self, id: &'static str, label: String, variant: Press, disabled: bool, window: &Window) -> gpui::Stateful<Div> {
        self.press_button_wide(id, label, variant, disabled, 0., window)
    }

    /// `press_button_as` with room for a text `widest` wide (`labels_width`), its own in the
    /// middle: two of them side by side are the same size, whatever they say. 0: its own only.
    pub(super) fn press_button_wide(&self, id: &'static str, label: String, variant: Press, disabled: bool, widest: f32, window: &Window) -> gpui::Stateful<Div> {
        let t = self.theme();
        let own = text_width(window, &label, 13., FontWeight::MEDIUM);
        let border = if variant == Press::Subtle { 1. } else { 0. };
        // The same outside, with a border or without.
        let inside = if widest > 0. { widest.max(own) + 26. - 2. * border } else { own + 24. };
        div()
            .id(id)
            .relative()
            .flex_none()
            .rounded(px(8.))
            .when(variant == Press::Primary, |d| d.bg(t.accent).text_color(gpui::white()).shadow(shadows(&t.shadow_sm)))
            .when(variant == Press::Subtle, |d| {
                d.border_1().border_color(t.border_subtle).bg(t.wash).text_color(t.ink).hover(|s| s.bg(t.wash_strong))
            })
            .when(variant == Press::Ghost, |d| d.text_color(t.ink_2).hover(|s| s.bg(t.wash).text_color(t.ink)))
            .when(disabled, |d| d.opacity(0.45))
            // The border goes round this box: 12px either side of the text inside it.
            .child(exact_box(inside, 32. - 2. * border))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px((inside - own) / 2.))
                    .flex()
                    .items_center()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .child(label),
            )
    }

    fn general_page(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let v = &self.settings.values;
        let languages = values::UI_LANGUAGES.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect::<Vec<_>>();
        // UI_LANGUAGES names each language in itself: not translated.
        let language = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(10.))
            .min_h(px(46.))
            .child(div().flex_1().min_w_0().child(row_text(t, self.lang.t("界面语言"), None)))
            .child(self.select_box("language", languages, values::lang_tag(self.lang), window, cx))
            .into_any_element();
        // `menuBarRoom`: whether macOS found room for the menu bar item (src/system/shell.rs).
        let menu_bar_room = cx.try_global::<crate::system::System>().and_then(|s| s.menu_bar_room);
        let badge_state = cx.try_global::<crate::system::System>().and_then(|s| s.badge_state);
        let explorer_menu = self.settings.explorer_demo.or_else(|| cx.try_global::<crate::system::System>().and_then(|s| s.explorer_menu));
        let close_text = values::background_description(v.menu_bar_mode && menu_bar_room != Some(false));
        vec![
            card(
                t,
                p,
                vec![
                    Some(language),
                    Some(self.select_row("theme", "外观主题", None, values::theme_choices(), values::theme_value(self.theme_choice), window, cx)),
                    Some(self.select_row("density", "列表密度", None, values::density_choices(), &v.list_density, window, cx)),
                    Some(self.toggle_row("mark-read", "打开邮件时自动标为已读", None, v.mark_read_on_open, |a, on, cx| a.change_setting(Change::MarkReadOnOpen(on), cx), cx)),
                    Some(self.toggle_row(
                        "notifications",
                        "新邮件通知",
                        None,
                        v.new_mail_notifications,
                        |a, on, cx| a.change_setting(Change::NewMailNotifications(on), cx),
                        cx,
                    )),
                    // `NotificationPermissionRow` (settings/notification_row.rs).
                    self.notification_permission_row(window, cx),
                    v.new_mail_notifications.then(|| {
                        self.toggle_row(
                            "notification-details",
                            "显示新邮件详情",
                            Some("显示收件邮箱、发件人、主题和摘要，锁屏时也可能可见"),
                            v.show_notification_details,
                            |a, on, cx| a.change_setting(Change::NotificationDetails(on), cx),
                            cx,
                        )
                    }),
                    Some(self.toggle_row(
                        "sign-in-notch",
                        "在屏幕顶部显示登录验证码",
                        None,
                        v.sign_in_notch,
                        |a, on, cx| a.change_setting(Change::SignInNotch(on), cx),
                        cx,
                    )),
                ]
                .into_iter()
                .chain(cfg!(target_os = "macos").then(|| {
                    Some(self.toggle_row(
                        "dock-badge",
                        "在程序坞图标上显示未读数",
                        Some(crate::system::notify::BadgeState::note(badge_state.filter(|_| v.dock_badge))),
                        v.dock_badge,
                        |a, on, cx| a.change_setting(Change::DockBadge(on), cx),
                        cx,
                    ))
                }))
                .collect(),
            ),
            // 应用锁 (settings/app_lock.rs).
            self.app_lock_card(window, cx),
            card(
                t,
                p,
                vec![
                    Some(self.toggle_row(
                        "archive-after-reply",
                        "回复后自动归档会话",
                        None,
                        v.archive_after_reply,
                        |a, on, cx| a.change_setting(Change::ArchiveAfterReply(on), cx),
                        cx,
                    )),
                    Some(self.toggle_row("confirm-trash", "移至废纸篓前显示确认", None, v.confirm_before_trash, |a, on, cx| a.change_setting(Change::ConfirmBeforeTrash(on), cx), cx)),
                ],
            ),
            card(
                t,
                p,
                vec![
                    Some(self.toggle_row("close-to-tray", "关闭窗口后继续在后台收信", Some(close_text), v.close_to_tray, |a, on, cx| a.change_setting(Change::CloseToTray(on), cx), cx)),
                    Some(self.toggle_row(
                        "menu-bar",
                        "轻量模式",
                        Some(if menu_bar_room == Some(false) {
                            "菜单栏太满，Waft 的图标被刘海挡住了，所以关窗后程序坞图标会保留。按住 ⌘ 把几个不常用的菜单栏图标拖出菜单栏，腾出位置就好"
                        } else {
                            "在菜单栏显示 Waft 和未读邮件数；关闭窗口后，程序坞里不再留下图标"
                        }),
                        v.menu_bar_mode,
                        |a, on, cx| a.change_setting(Change::MenuBarMode(on), cx),
                        cx,
                    )),
                    Some(self.toggle_row("launch-at-login", "开机自动启动", None, v.launch_at_login, |a, on, cx| a.change_setting(Change::LaunchAtLogin(on), cx), cx)),
                    Some(self.toggle_row("start-minimized", "启动时最小化到后台", None, v.start_minimized, |a, on, cx| a.change_setting(Change::StartMinimized(on), cx), cx)),
                    // Windows only (src/system/explorer_menu.rs).
                    explorer_menu.map(|on| {
                        self.toggle_row(
                            "explorer-menu",
                            "在文件右键菜单中显示“用 Waft 发送”",
                            Some("可直接发送，或压缩为 ZIP、7z 后发送；Windows 11 中位于“显示更多选项”"),
                            on,
                            |a, on, cx| a.set_explorer_menu(on, cx),
                            cx,
                        )
                    }),
                ],
            ),
            // 网络代理 (settings/proxy.rs).
            self.proxy_card(measuring, window, cx),
        ]
    }

    fn reading_page(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let v = &self.settings.values;
        let lang = self.lang;
        let (tween, size, moving) = preview_step(self.settings.preview.get(), values::preview_size(v.text_zoom), Instant::now());
        self.settings.preview.set(Some(tween));
        if moving {
            window.request_animation_frame();
        }
        let preview = div()
            .px(px(16.))
            .py(px(12.))
            .child(
                div()
                    .text_size(px(size))
                    .line_height(px(size * 1.625))
                    .text_color(t.ink_2)
                    .child(lang.tf("阅读字号预览：安静、清晰、跟手 —— Waft（支持 {0}+ / {0}- 缩放）。", &[values::PRIMARY_MODIFIER])),
            )
            .into_any_element();
        let mut cards = vec![
            card(
                t,
                p,
                vec![
                    Some(self.toggle_row("block-images", "阻止远程图片", None, v.block_remote_images, |a, on, cx| a.change_setting(Change::BlockRemoteImages(on), cx), cx)),
                    Some(self.toggle_row("block-trackers", "阻止跟踪器", None, v.block_trackers, |a, on, cx| a.change_setting(Change::BlockTrackers(on), cx), cx)),
                    Some(self.toggle_row(
                        "ai-phishing",
                        "打开邮件时自动获取 AI 复核意见",
                        Some("向所选服务发送发件域名、脱敏摘录和链接域名。风险等级由本地规则判断。"),
                        self.settings.ai_phishing,
                        |a, on, cx| a.set_ai_phishing(on, cx),
                        cx,
                    )),
                    Some(self.toggle_row("darken", "深色模式下调暗邮件", None, self.darken_messages, |a, on, cx| a.change_setting(Change::DarkenMessages(on), cx), cx)),
                ],
            ),
            card(
                t,
                p,
                vec![
                    Some(self.select_row("zoom", "文字大小", None, values::zoom_choices(v.text_zoom), &values::js_number(v.text_zoom), window, cx)),
                    Some(preview),
                ],
            ),
        ];
        if !self.settings.allowed_senders.is_empty() {
            let mut rows = vec![Some(
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink_2)
                    .child(lang.tf("旧版图片许可记录 ({0})", &[&self.settings.allowed_senders.len().to_string()]))
                    .into_any_element(),
            )];
            for (ix, sender) in self.settings.allowed_senders.iter().enumerate() {
                let email = sender.clone();
                rows.push(Some(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(16.))
                        .py(px(10.))
                        .text_size(px(13.))
                        .line_height(px(19.5))
                        .child(div().min_w_0().truncate().text_color(t.ink).child(sender.clone()))
                        .child(
                            div()
                                .id(("revoke-sender", ix))
                                .flex_none()
                                .text_size(px(13.))
                                .text_color(t.red)
                                .hover(|s| s.underline())
                                .child(waftmail_mail_view::skip_ink_text(lang.t("移除")))
                                .on_click(cx.listener(move |app, _, _, cx| app.revoke_image_sender(email.clone(), cx))),
                        )
                        .into_any_element(),
                ));
            }
            cards.push(card(t, p, rows));
        }
        cards
    }

    fn compose_page(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let v = &self.settings.values;
        let mut cards = vec![card(
            t,
            p,
            vec![Some(self.select_row(
                "send-delay",
                "撤销发送缓冲",
                Some("点击发送后预留可撤回的时间窗口"),
                values::send_delay_choices(),
                &v.send_delay_seconds.to_string(),
                window,
                cx,
            ))],
        )];
        let Some(editor) = &self.settings.signature else { return cards };
        let accounts: Vec<(String, String)> = self.mailbox.accounts.iter().map(|a| (a.id.clone(), a.email.clone())).collect();
        // A label in a 16px/24px line (`<label class="text-[11.5px]">` before the field): its
        // baseline on the line's, where an 11.5px line of its own would put it 1.6px higher.
        let label = |text: String| {
            div()
                .relative()
                .child(exact_box(0., 24.))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .line_height(px(LABEL_LINE))
                        .text_color(t.ink_3)
                        .child(text),
                )
        };
        let focused_border = |focused: bool| if focused { t.accent } else { t.border };
        let name_focused = editor.name.read(cx).is_focused(window);
        let body_focused = editor.body.read(cx).is_focused(window);
        let fields = div()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div().flex().flex_col().child(label(lang.t("发件人显示名称"))).child(
                    div()
                        .h(px(32.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(focused_border(name_focused))
                        .bg(p.bg)
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .when(!measuring, |d| d.child(editor.name.clone())),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(label(lang.t("默认邮件签名")))
                    .child(
                        div()
                            .relative()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(focused_border(body_focused))
                            .bg(p.bg)
                            .child(exact_box(0., 74.25 - 2.))
                            .child(div().absolute().top(px(8.)).left(px(10.)).right(px(10.)).h(px(3. * 18.75)).when(!measuring, |d| d.child(editor.body.clone()))),
                    )
                    // The line the textarea sits on goes on below its bottom edge.
                    .child(exact_box(0., TEXTAREA_TAIL)),
            )
            .child(
                div().flex().justify_end().child(
                    self.press_button("save-signature", lang.t(if editor.saving { "保存中…" } else { "保存签名" }), true, editor.saving, window)
                        .on_click(cx.listener(|app, _, window, cx| app.save_signature(window, cx))),
                ),
            )
            .into_any_element();
        cards.push(card(
            t,
            p,
            vec![
                Some({
                    let tl = self.theme();
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .px(px(16.))
                        .py(px(10.))
                        .min_h(px(46.))
                        .child(div().flex_1().min_w_0().child(row_text(tl, lang.t("默认签名账号"), None)))
                        .child(self.select_box("signature-account", accounts, &editor.account, window, cx))
                        .into_any_element()
                }),
                Some(fields),
            ],
        ));
        cards
    }

    fn shortcuts_page(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let preset = self.settings.values.shortcut_preset.clone();
        let rows = values::shortcut_pairs(&preset)
            .into_iter()
            .map(|(label, key)| {
                let width = mono_width(window, key, 12.) + 16.;
                Some(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(16.))
                        .py(px(10.))
                        .text_size(px(13.))
                        .child(div().line_height(px(18.75)).text_color(t.ink).child(lang.t(label)))
                        .child(
                            div()
                                .relative()
                                .flex_none()
                                .rounded(px(6.))
                                .bg(p.control)
                                .child(exact_box(width, 20.5))
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(2.))
                                        .left(px(8.))
                                        .whitespace_nowrap()
                                        .font_family(crate::app::MONO)
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(t.ink_2)
                                        .child(key),
                                ),
                        )
                        .into_any_element(),
                )
            })
            .collect();
        vec![
            card(t, p, vec![Some(self.select_row("shortcut-preset", "快捷键方案", None, values::shortcut_choices(), &preset, window, cx))]),
            card(t, p, rows),
        ]
    }

    fn about_page(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let (messages, bytes) = self.settings.cache;
        let stat = |label: String, value: String| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.))
                .py(px(10.))
                .text_size(px(13.))
                .line_height(px(19.5))
                .child(div().text_color(t.ink).child(label))
                // Right-aligned at its fractional width, where GPUI would round the text's.
                .child(
                    div()
                        .relative()
                        .child(exact_box(tabular_width(window, &value, 13.), 19.5))
                        .child(div().absolute().top_0().left_0().whitespace_nowrap().text_color(t.ink_2).font_features(tabular_nums()).child(value)),
                )
                .into_any_element()
        };
        vec![
            card(
                t,
                p,
                vec![
                    Some(
                        div()
                            .px(px(16.))
                            .py(px(16.))
                            .flex()
                            .items_center()
                            .gap(px(14.))
                            .children(waft_icon(cx).map(|icon| img(icon).size(px(52.)).flex_none()))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(div().text_size(px(14.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD).text_color(t.ink).child("Waft"))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .line_height(px(19.5))
                                            .text_color(t.ink_3)
                                            .child(lang.tf("版本 {0} · 安静的桌面邮箱客户端", &[env!("CARGO_PKG_VERSION")])),
                                    ),
                            )
                            .into_any_element(),
                    ),
                    // 检查更新, where updates are supported (app/updater.rs): 正在检查更新… while
                    // it checks, and not while an update installs.
                    self.updater.supported().then(|| {
                        let checking = self.updater.checking;
                        let disabled = checking || self.updater.installing;
                        div()
                            .px(px(16.))
                            .py(px(12.))
                            .flex()
                            .child(
                                self.press_button("check-update", lang.t(if checking { "正在检查更新…" } else { "检查更新" }), false, disabled, window)
                                    .children(crate::app::mail::probe::probe("check-update"))
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if !(app.updater.checking || app.updater.installing) {
                                            app.check_for_update(true, cx);
                                        }
                                    })),
                            )
                            .into_any_element()
                    }),
                    // The project's page, where its source and its releases are.
                    waftmail_core::updater::project_page().map(|url| {
                        let name = url.rsplit('/').next().unwrap_or_default().to_owned();
                        div()
                            .px(px(16.))
                            .py(px(10.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .child(div().text_color(t.ink).child(lang.t("开源地址")))
                            .child(
                                text_link(t, "project-page", name)
                                    .flex()
                                    .items_center()
                                    .gap(px(3.))
                                    .child(icon("external-link", 12., t.accent_text))
                                    .children(crate::app::mail::probe::probe("project-page"))
                                    .on_click(move |_, _, cx| crate::app::reader::export::open_url(&url, cx)),
                            )
                            .into_any_element()
                    }),
                    Some(stat(lang.t("本地已索引邮件"), lang.tf("{0} 封", &[&messages.to_string()]))),
                    Some(stat(lang.t("本地正文缓存"), values::format_bytes(bytes))),
                ],
            ),
            card(
                t,
                p,
                vec![Some(
                    div()
                        .px(px(16.))
                        .py(px(12.))
                        .text_size(px(13.))
                        .line_height(px(21.125))
                        .text_color(t.ink_2)
                        .child(lang.t("邮箱凭据与 AI API Key 均由本机系统加密保存，邮件同步直连对应服务商 IMAP/SMTP 或官方 API，不经过任何第三方中转服务器。"))
                        // Not with a proxy between: the person's own choice, said here too.
                        .children(self.mail_proxy_note().map(|note| div().mt(px(6.)).child(lang.t(note))))
                        .children(self.settings.icloud.on().then(|| div().mt(px(6.)).child(lang.t("你打开了 iCloud 同步，邮箱凭据和 API Key 也会加密存进你自己的 iCloud。"))))
                        .into_any_element(),
                )],
            ),
        ]
    }

    /// Whether mail goes through a proxy the person chose: all of it, or some mailboxes'.
    fn mail_proxy_note(&self) -> Option<&'static str> {
        let values = &self.settings.values;
        let own = |choice: &str| self.mail.details.iter().any(|a| self.account_network(&a.id) == choice);
        match (values.network_proxy.mode != "direct", own("system"), own("direct")) {
            (true, _, false) => Some("你设置了网络代理，收发邮件会经过它。"),
            (true, _, true) | (false, true, _) => Some("你为部分邮箱设置了网络代理，它们的邮件会经过它。"),
            _ => None,
        }
    }

    fn not_ported_page(&self) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        vec![card(
            t,
            p,
            vec![Some(
                div()
                    .id("not-ported")
                    .px(px(16.))
                    .py(px(12.))
                    .text_size(px(13.))
                    .line_height(px(21.125))
                    .text_color(t.ink_2)
                    .child(not_ported(self.lang))
                    .into_any_element(),
            )],
        )]
    }

    fn settings_nav(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let current = self.settings.page;
        // While the selection slides to another page it is drawn on its own, under the items
        // (`settings-nav-pill`, nav_pill.rs); at rest the active item draws it.
        let now = std::time::Instant::now();
        let moving = self.settings.nav_pill.at(now);
        let resting = moving.is_none();
        // Each label's ink as it fades (`transition-colors`, nav_pill.rs).
        let inks: Vec<(f32, bool)> = Page::ALL.iter().enumerate().map(|(ix, &page)| self.settings.nav_pill.ink(ix, page == current, now)).collect();
        if !resting || inks.iter().any(|(_, fading)| *fading) {
            window.request_animation_frame();
        }
        let ink_of = move |ix: usize| crate::motion::mix_colors(t.ink_2, t.ink, inks.get(ix).map_or(0., |(ink, _)| *ink));
        if crate::app::mail::controls::motion_trace() {
            let red = |ix: usize| ink_of(ix).r * 255.;
            println!("[motion] nav {:.1} {:.2} {:.2} {:.2}", crate::app::mail::controls::motion_clock(), red(0), red(1), red(2));
        }
        let pointer = |ix: usize, change: fn(&mut super::super::pointer_motion::Pointer)| {
            move |app: &mut Self, cx: &mut Context<Self>| {
                if app.settings.nav_pill.pointer(ix, change) {
                    cx.notify();
                }
            }
        };
        let items = Page::ALL.iter().enumerate().map(|(ix, &page)| {
            let active = page == current;
            let highlighted = active && resting;
            let (down, up_in, up_out) = (pointer(ix, |p| p.down()), pointer(ix, |p| p.up(true)), pointer(ix, |p| p.up(false)));
            div()
                .id(("settings-nav", ix))
                // A label too long for one line (English "Compose & signatures") wraps and
                // makes its item taller.
                .min_h(px(34.))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(9.))
                .text_size(px(13.))
                .line_height(px(16.25))
                .when(highlighted, |d| d.bg(p.nav_active))
                // The label's colour fades (`transition-colors`); the weight and the icon's
                // colour change at once.
                .text_color(ink_of(ix))
                .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                .child(icon(page.icon(), 16., if active { t.ink } else { t.ink_2 }))
                .child(div().flex_1().min_w_0().child(lang.t(page.label())))
                .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                    let on = *on;
                    if app.settings.nav_pill.pointer(ix, move |p| p.hover(on)) {
                        cx.notify();
                    }
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |app, _, _, cx| down(app, cx)))
                .on_mouse_up(MouseButton::Left, cx.listener(move |app, _, _, cx| up_in(app, cx)))
                .on_mouse_up_out(MouseButton::Left, cx.listener(move |app, _, _, cx| up_out(app, cx)))
                .on_click(cx.listener(move |app, _, window, cx| app.select_settings_page(page, window, cx)))
        });
        div()
            .w(px(196.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .border_r_1()
            .border_color(t.border)
            .bg(p.sidebar)
            .rounded_tl(px(17.))
            .rounded_bl(px(17.))
            .px(px(10.))
            .pt(px(16.))
            .pb(px(12.))
            .child(
                div()
                    .relative()
                    .children(moving.map(|(at, _)| {
                        div()
                            .absolute()
                            .left(at.origin.x)
                            .top(at.origin.y)
                            .w(at.size.width)
                            .h(at.size.height)
                            .rounded(px(9.))
                            .bg(p.nav_active)
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .on_children_prepainted({
                                let boxes = self.settings.nav_pill.items();
                                move |laid_out, _, _| super::nav_pill::NavPill::note_items(&boxes, &laid_out)
                            })
                            .children(items),
                    ),
            )
            .child(
                div()
                    .px(px(10.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.ink_3)
                    .font_features(tabular_nums())
                    .child(lang.tf("Waft · {0} 个账号", &[&self.mailbox.accounts.len().to_string()])),
            )
    }

    fn settings_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if let Some(popup) = self.settings.select.as_mut() {
            match key {
                "escape" => self.settings.select = None,
                "up" => popup.highlighted = popup.highlighted.saturating_sub(1),
                "down" => popup.highlighted = (popup.highlighted + 1).min(popup.choices.len().saturating_sub(1)),
                "enter" | "space" => {
                    let (id, value) = (popup.id, popup.choices.get(popup.highlighted).map(|(v, _)| v.clone()));
                    match value {
                        Some(value) => self.choose_setting(id, value, window, cx),
                        None => self.settings.select = None,
                    }
                }
                _ => {}
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "escape" {
            cx.stop_propagation();
            self.close_settings(window, cx);
        }
        let m = event.keystroke.modifiers;
        // A focused `<select>` opens its menu on Space or an arrow, as WebKit's does on macOS.
        if matches!(key, "space" | "up" | "down") && !m.platform && !m.control && !m.alt && self.focused_select(window).is_some() {
            if let Some(id) = self.focused_select(window) {
                cx.stop_propagation();
                self.open_select_by_key(id, cx);
            }
            return;
        }
        if key == "tab" && !m.platform && !m.control && !m.alt {
            cx.stop_propagation();
            self.settings_tab(m.shift, window, cx);
        }
    }

    /// Tab / Shift-Tab: WebKit with full keyboard access off moves between the dialog's text
    /// fields only, in document order, selecting the text of the one it moves to and scrolling
    /// it into view; past either end focus stays (Radix's FocusScope keeps it in the dialog).
    /// Selects (`<select>`, which WebKit's Tab stops on with full keyboard access off) join
    /// the fields in document order: by where the last frame drew them.
    fn settings_tab(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        enum Stop {
            Field(gpui::Entity<super::field::Field>),
            Select(&'static str),
            AiButton(gpui::FocusHandle),
        }
        let selects = DRAWN_SELECTS.with(|d| d.borrow().clone());
        let drawn = self.settings.select_bounds.borrow().clone();
        let mut stops: Vec<(Stop, Option<gpui::Bounds<gpui::Pixels>>)> =
            super::field::tab_order().into_iter().map(|f| { let b = f.read(cx).drawn_bounds(); (Stop::Field(f), b) }).collect();
        stops.extend(selects.into_iter().map(|id| (Stop::Select(id), drawn.get(id).copied())));
        if let Some(page) = &self.settings.ai.page {
            stops.extend(page.visible_buttons().iter().map(|b| (Stop::AiButton(b.focus.clone()), b.bounds.get())));
        }
        let order = super::field::document_order(&stops.iter().map(|(_, b)| *b).collect::<Vec<_>>());
        let stops: Vec<(Stop, Option<gpui::Bounds<gpui::Pixels>>)> = {
            let mut slots: Vec<Option<(Stop, Option<gpui::Bounds<gpui::Pixels>>)>> = stops.into_iter().map(Some).collect();
            order.into_iter().filter_map(|ix| slots[ix].take()).collect()
        };
        let select = self.focused_select(window);
        let focused = stops.iter().position(|(stop, _)| match stop {
            Stop::Field(f) => f.read(cx).is_focused(window),
            Stop::Select(id) => select == Some(id),
            Stop::AiButton(focus) => focus.is_focused(window),
        });
        let Some((next, bounds)) = super::field::tab_target(stops.len(), focused, back).and_then(|ix| stops.into_iter().nth(ix)) else { return };
        match next {
            Stop::Field(field) => {
                self.settings.tab_select = None;
                let handle = gpui::Focusable::focus_handle(field.read(cx), cx);
                window.focus(&handle, cx);
                field.update(cx, |f, cx| f.select_all(cx));
            }
            Stop::AiButton(focus) => {
                self.settings.tab_select = None;
                window.focus(&focus, cx);
            }
            Stop::Select(id) => {
                self.settings.tab_select = Some((id, true));
                if let Some(focus) = self.settings.focus.clone() {
                    window.focus(&focus, cx);
                }
            }
        }
        if let Some(field) = bounds {
            self.scroll_settings_to(field);
        }
        cx.notify();
    }

    /// The page scrolled as little as it takes to show what was drawn at `bounds`.
    pub(super) fn scroll_settings_to(&self, bounds: gpui::Bounds<gpui::Pixels>) {
        let view = self.settings.scroll.bounds();
        let mut offset = self.settings.scroll.offset();
        if bounds.top() < view.top() {
            offset.y += view.top() - bounds.top();
        } else if bounds.bottom() > view.bottom() {
            offset.y -= (bounds.bottom() - view.bottom()).min(bounds.top() - view.top());
        }
        self.settings.scroll.set_offset(offset);
    }

    /// The select with focus: the one Tab or a click last reached while the dialog itself
    /// still has focus (a field taking it, or a click elsewhere, ends it).
    fn focused_select(&self, window: &Window) -> Option<&'static str> {
        let (id, _) = self.settings.tab_select?;
        self.settings.focus.as_ref().is_some_and(|f| f.is_focused(window)).then_some(id)
    }

    /// The focused select's menu, opened from the keyboard: as a click opens it.
    pub(super) fn open_select_by_key(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let Some((choices, current)) = SELECT_CHOICES.with(|c| c.borrow().iter().find(|(i, _, _)| *i == id).map(|(_, c, v)| (c.clone(), v.clone()))) else { return };
        let anchor = self.settings.select_bounds.borrow().get(id).copied().unwrap_or_default();
        let index = choices.iter().position(|(v, _)| *v == current).unwrap_or(0);
        let current = choices.get(index).map(|(v, _)| v.clone()).unwrap_or_default();
        self.settings.select = Some(SelectPopup { id, choices, current, highlighted: index, anchor });
        cx.notify();
    }

    /// The open select's list: the system's pop-up menu, its chosen item over the select.
    /// (WebKit's reference can't show it; this follows the app's menus' colours.)
    fn render_select_popup(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let popup = self.settings.select.as_ref()?;
        let t = self.theme();
        const ITEM: f32 = SELECT_ITEM;
        const PAD: f32 = SELECT_PAD;
        let viewport = window.viewport_size();
        let widest = popup.choices.iter().map(|(_, l)| text_width(window, l, 13., FontWeight::NORMAL)).fold(0., f32::max);
        let width = (widest + 22. + 20. + 2. * PAD).max(f32::from(popup.anchor.size.width) + 10.).ceil();
        let height = popup.choices.len() as f32 * ITEM + 2. * PAD;
        let anchor = popup.anchor;
        let chosen = popup.choices.iter().position(|(value, _)| *value == popup.current).unwrap_or(0);
        let top = select_list_top(f32::from(anchor.top()), f32::from(anchor.size.height), chosen, height, f32::from(viewport.height));
        let left = (f32::from(anchor.left()) - 22. + 12. - PAD).max(6.).min(f32::from(viewport.width) - width - 6.);
        let items = popup.choices.iter().enumerate().map(|(ix, (value, label))| {
            let lit = ix == popup.highlighted;
            let chosen = *value == popup.current;
            let (id, value) = (popup.id, value.clone());
            div()
                .id(("settings-choice", ix))
                .relative()
                .h(px(ITEM))
                .flex()
                .items_center()
                .pl(px(22.))
                .pr(px(20.))
                .rounded(px(5.))
                .text_size(px(13.))
                .line_height(px(16.))
                .whitespace_nowrap()
                .text_color(if lit { gpui::white().into() } else { t.ink })
                .when(lit, |d| d.bg(SWITCH_ON))
                .when(chosen, |d| {
                    d.child(div().absolute().left(px(6.)).top(px(5.)).child(icon("check", 12., if lit { gpui::white().into() } else { t.ink })))
                })
                .child(label.clone())
                .on_mouse_move(cx.listener(move |app, _, _, cx| {
                    if let Some(p) = app.settings.select.as_mut() {
                        if p.highlighted != ix {
                            p.highlighted = ix;
                            cx.notify();
                        }
                    }
                }))
                .on_click(cx.listener(move |app, _, window, cx| app.choose_setting(id, value.clone(), window, cx)))
        });
        Some(
            div()
                .id("settings-select-layer")
                .absolute()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        app.settings.select = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .id("settings-select")
                        .absolute()
                        .top(px(top))
                        .left(px(left))
                        .w(px(width))
                        .p(px(PAD))
                        .rounded(px(10.))
                        .bg(Theme::over(t.menu_bg, if t.dark { hex(0x22242b) } else { hex(0xffffff) }))
                        .shadow(shadows(&t.menu_shadow))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(items),
                )
                .into_any_element(),
        )
    }

    /// The cards of the page on screen. `measuring`: a copy laid out only for its height,
    /// without the text fields (whose boxes have fixed heights).
    fn settings_cards(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        match self.settings.page {
            page if !page.ported() => self.not_ported_page(),
            Page::General => self.general_page(measuring, window, cx),
            Page::Reading => self.reading_page(window, cx),
            Page::Compose => self.compose_page(measuring, window, cx),
            Page::Accounts => self.accounts_page(measuring, window, cx),
            Page::Shortcuts => self.shortcuts_page(window, cx),
            Page::About => self.about_page(window, cx),
            Page::Contacts => self.contacts_page(window, cx),
            Page::Agent => self.agent_page(window, cx),
            Page::Translation => self.translation_page(measuring, window, cx),
            Page::Ai => self.ai_page(measuring, window, cx),
        }
    }

    pub(crate) fn render_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.sync_ai_reply_page(window, cx);
        if !self.settings.open {
            return None;
        }
        // The fields drawn in this frame make the Tab order (`settings_tab`).
        super::field::begin_tab_order();
        DRAWN_SELECTS.with(|d| d.borrow_mut().clear());
        SELECT_CHOICES.with(|c| c.borrow_mut().clear());
        let t = self.theme();
        let p = self.settings_palette();
        // Theme changes reach the fields' colours.
        if let Some(editor) = &self.settings.signature {
            let style = field_style(t);
            for f in [editor.name.clone(), editor.body.clone()] {
                if f.read(cx).style != style {
                    f.update(cx, |f, _| f.style = style);
                }
            }
        }
        self.style_proxy_fields(cx);
        let now = Instant::now();
        let (backdrop, opacity, rise, entering) = entrance(self.settings.opened, now);
        let (scale, scaling) = crate::motion::modal_scale(self.settings.opened, now);
        let (page_opacity, page_rise, page_entering) = page_entrance(self.settings.page_shown, now);
        if entering || scaling || page_entering {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        // `w-full max-w-[820px] h-[590px] max-h-[86vh]` inside `p-4`.
        let width = (f32::from(viewport.width) - 32.).min(820.);
        let height = (f32::from(viewport.height) * 0.86).min(590.);
        let page = self.settings.page;
        // The page's height decides its scrollbar (a 10px gutter while it overflows, as
        // `.waftmail-scroll` has): laid out once on its own at the full width, in this frame,
        // so the first frame of a page already has it.
        let viewport_h = height - 2. - 48.;
        let column_w = width - 2. - 196. - 56.;
        let mut measured = div()
            .id("settings-measure")
            .w(px(column_w))
            .flex()
            .flex_col()
            .gap(px(20.))
            .children(self.settings_cards(true, window, cx))
            .into_any_element();
        let available = gpui::size(gpui::AvailableSpace::Definite(px(column_w)), gpui::AvailableSpace::MinContent);
        let content_h = f32::from(measured.layout_as_root(available, window, cx).height) + 4. + 28.;
        let overflow = content_h > viewport_h + 0.5;
        let gutter = if overflow { GUTTER } else { 0. };
        let cards = self.settings_cards(false, window, cx);
        // The page slides inside its stationary scroll viewport. Only measure
        // the WebDAV button row once that temporary offset is gone.
        if page == Page::Accounts && page_rise == 0. {
            self.webdav_watch_setup(window, cx);
        }
        let lang = self.lang;
        let handle = self.settings.scroll.clone();
        let thumb = overflow.then(|| page_scrollbar(t, viewport_h, content_h, &handle));
        let header = div()
            .h(px(48.))
            .flex_none()
            .px(px(28.))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .letter_spacing(px(-0.01 * 14.))
                    .text_color(t.ink)
                    .child(lang.t(page.label())),
            )
            .child(
                div()
                    .id("settings-close")
                    .size(px(28.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .group("settings-close")
                    .hover(|s| s.bg(p.control))
                    // `text-[var(--waftmail-ink-3)] hover:text-[var(--waftmail-ink)]`.
                    .child(icon("x", 16., t.ink_3).group_hover("settings-close", {
                        let ink = t.ink;
                        move |s| s.text_color(ink)
                    }))
                    .tooltip(crate::compose::tooltip::tip(lang.t("关闭设置"), t, t.dark))
                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                    .on_click(cx.listener(|app, _, window, cx| app.close_settings(window, cx))),
            );
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("settings-scroll")
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .child(
                        div()
                            .relative()
                            .top(px(page_rise))
                            .opacity(page_opacity)
                            .pl(px(28.))
                            .pr(px(28. + gutter))
                            .pt(px(4.))
                            .pb(px(28.))
                            .flex()
                            .flex_col()
                            .gap(px(20.))
                            .children(cards),
                    ),
            )
            .children(thumb);
        let panel = div()
            .id("settings-panel")
            .relative()
            .top(px(rise))
            .opacity(opacity)
            .w(px(width))
            .h(px(height))
            .flex()
            .overflow_hidden()
            .rounded(px(18.))
            .border_1()
            .border_color(t.border_strong)
            .bg(p.bg)
            .shadow(shadows(&t.modal_shadow))
            .text_color(t.ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_any_mouse_down(cx.listener(|app, _, window, cx| {
                // A click in the dialog moves the focus off a field, as WebKit's does.
                if let Some(focus) = &app.settings.focus {
                    window.focus(focus, cx);
                }
            }))
            .child(self.settings_nav(window, cx))
            .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(header).child(body));
        let select = self.render_select_popup(window, cx);
        let focus = self.settings.focus.clone()?;
        Some(
            deferred(
                div()
                    .id("settings-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(16.))
                    // ModalDialog's backdrop: `bg-black/32` over `backdrop-blur-xs`.
                    .opacity(backdrop)
                    .bg(SCRIM)
                    .backdrop_blur(px(4.))
                    .occlude()
                    .key_context("Settings")
                    .track_focus(&focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.settings_key_down(e, window, cx)))
                    // A click anywhere takes focus from a select (one on a select gives it back).
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _: &MouseDownEvent, _, _| app.settings.tab_select = None))
                    .on_action(cx.listener(|app, _: &super::super::Copy, window, cx| {
                        // ⌘C in a field copies its selection, not the mail's.
                        if let Some(editor) = &app.settings.signature {
                            for f in [editor.name.clone(), editor.body.clone()] {
                                if f.read(cx).is_focused(window) {
                                    f.update(cx, |f, cx| f.copy_selection(cx));
                                }
                            }
                        }
                        if let Some(page) = &app.settings.translation.page {
                            for f in page.fields().map(Clone::clone) {
                                if f.read(cx).is_focused(window) {
                                    f.update(cx, |f, cx| f.copy_selection(cx));
                                }
                            }
                        }
                    }))
                    // A click beside the dialog closes it (Radix's outside press).
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _: &MouseDownEvent, window, cx| app.close_settings(window, cx)))
                    .child(gpui::scaled(scale, panel))
                    .children(select),
            )
            .with_priority(2),
        )
    }
}

/// The signature editor's label line: an 11.5px label whose baseline sits on a 16px/24px
/// line's (WebKit's strut), drawn in a taller line of its own. From the system font's
/// ascent and descent (0.952 and 0.241 of the size) that line would be 3.2px taller than the
/// strut's; WebKit's zh-CN `system-ui` measures the strut a little differently and draws the
/// label about a pixel lower than that, which a 1.2px taller line matches (measured against
/// the reference: 0.04% of the page differs).
const LABEL_LINE: f32 = 24. + (16. - 11.5) * 0.711 + 1.2;
/// Below the `<textarea>` (an inline block on its baseline) the line's descent goes on.
const TEXTAREA_TAIL: f32 = 104.2 - 24. - 74.25;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::with_reduced_motion;

    /// The list opens with the row of the select's value over the select and stays there:
    /// nothing the pointer does while it is open moves it.
    #[test]
    fn a_selects_list_opens_on_its_value_and_stays_in_the_window() {
        let (anchor_top, anchor_height, rows) = (300., 28., 3.);
        let height = rows * SELECT_ITEM + 2. * SELECT_PAD;
        // 5 秒, the second of 立即发送 / 5 秒 / 10 秒: its row is centred on the select.
        let top = select_list_top(anchor_top, anchor_height, 1, height, 800.);
        let row_middle = top + SELECT_PAD + 1.5 * SELECT_ITEM;
        assert_eq!(row_middle, anchor_top + anchor_height / 2.);
        // Near the window's edges it is kept 6px inside.
        assert_eq!(select_list_top(2., anchor_height, 2, height, 800.), 6.);
        assert_eq!(select_list_top(790., anchor_height, 0, height, 800.), 800. - height - 6.);
    }

    #[test]
    fn the_dialog_comes_in_as_modal_dialog_brings_it() {
        let opened = Instant::now();
        let (backdrop, opacity, rise, moving) = entrance(opened, opened + Duration::from_millis(60));
        assert!(moving && backdrop > 0. && backdrop < 1. && opacity > 0. && opacity < 1. && rise > 0. && rise < 8., "{backdrop} {opacity} {rise}");
        assert_eq!(entrance(opened, opened + Duration::from_secs(3)), (1., 1., 0., false));
        // Reduce Motion: in place at once, the opacities still move.
        with_reduced_motion(true, || {
            let (_, opacity, rise, moving) = entrance(opened, opened + Duration::from_millis(60));
            assert!(moving && opacity < 1. && rise == 0., "{opacity} {rise}");
        });
    }

    #[test]
    fn a_page_comes_in_over_140_ms() {
        let shown = Instant::now();
        let (opacity, rise, moving) = page_entrance(shown, shown);
        assert!(moving && (opacity - 0.92).abs() < 1e-6 && (rise - 4.).abs() < 1e-6);
        let (opacity, rise, moving) = page_entrance(shown, shown + Duration::from_millis(70));
        assert!(moving && opacity > 0.92 && opacity < 1. && rise > 0. && rise < 4.);
        assert_eq!(page_entrance(shown, shown + Duration::from_millis(140)), (1., 0., false));
        with_reduced_motion(true, || assert_eq!(page_entrance(shown, shown + Duration::from_millis(70)).1, 0.));
    }

    #[test]
    fn preview_rounding_preserves_the_first_and_last_moving_frames() {
        let now = Instant::now();
        for (from, to) in [(13.5, 16.9), (16.9, 13.5)] {
            let (rest, _, _) = preview_step(None, from, now);
            let (tween, first, moving) = preview_step(Some(rest), to, now);
            assert_eq!((first, moving), (from, true));
            // The Windows window test sampled 29.4 microseconds before the end.
            for ns in [1_000, 149_970_600, 149_999_000] {
                let (_, size, moving) = preview_step(Some(tween), to, now + Duration::from_nanos(ns));
                assert!(moving && size > from.min(to) && size < from.max(to), "{ns} ns: {size}");
            }
            assert_eq!(tween.sample(now + Duration::from_millis(150)), (to, true));
        }
        let (rest, _, _) = preview_step(None, 13.5, now);
        let adjacent = 13.5_f32.next_up();
        let (tween, _, _) = preview_step(Some(rest), adjacent, now);
        let (size, done) = tween.sample(now + Duration::from_millis(75));
        assert!(!done && (size == 13.5 || size == adjacent));
    }

    #[test]
    fn the_preview_size_moves_over_150_ms() {
        let now = Instant::now();
        // Drawn first at its size: still.
        let (tween, size, moving) = preview_step(None, 13.5, now);
        assert_eq!((size, moving), (13.5, false));
        // A new size sets it off from where it is.
        let (tween, size, moving) = preview_step(Some(tween), 16.9, now);
        assert_eq!((size, moving), (13.5, true));
        let (_, mid, moving) = preview_step(Some(tween), 16.9, now + Duration::from_millis(75));
        assert!(moving && mid > 13.5 && mid < 16.9, "{mid}");
        assert_eq!(preview_step(Some(tween), 16.9, now + Duration::from_millis(150)).1, 16.9);
        // Reduce Motion: at the new size at once.
        with_reduced_motion(true, || assert_eq!(preview_step(Some(tween), 12.2, now).1, 12.2));
    }
}
