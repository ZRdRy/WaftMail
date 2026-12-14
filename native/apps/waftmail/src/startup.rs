//! What the window shows instead of the mail window when that can't be shown, as the app does
//! in `src/main.tsx`:
//!
//! - the startup card, when the mail data can't be opened (`StartupGate`: 本地邮件数据无法打开,
//!   which stage failed and why, the database's path, and what to do about it);
//! - the card for an interface that failed to draw (`AppErrorBoundary`: 界面渲染遇到异常, the
//!   error's message and 重新加载).
//!
//! The startup card has a window of its own (the mail window never opens); the render-error
//! card replaces the mail window's content once drawing it panicked ([`guard_render`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use gpui::{
    div, point, prelude::*, px, size, AnyElement, App, Bounds, ClipboardItem, Context, EntityId, FocusHandle, FontWeight,
    KeyBinding, MouseButton, Rgba, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions,
};
use waftmail_core::StartupIssue;

use crate::app::selectable::{selectable, selectable_text, Selectable};
use crate::app::{Copy, Quit, ThemeChoice, MONO};
use crate::i18n::Lang;
use crate::theme::{shadows, Shadow, Theme, DARK, LIGHT};

const fn black(a: f32) -> Rgba {
    Rgba { r: 0., g: 0., b: 0., a }
}

/// Tailwind's `shadow-lg`: `0 10px 15px -3px rgb(0 0 0 / .1), 0 4px 6px -4px rgb(0 0 0 / .1)`.
fn shadow_lg() -> Vec<gpui::BoxShadow> {
    shadows(&[Shadow(0., 10., 15., -3., black(0.1), false), Shadow(0., 4., 6., -4., black(0.1), false)])
}

/// `break-all`: a break allowed between any two letters or digits, as between ideographs (a
/// zero-width space there, which the line breaker takes as a break opportunity and draws as
/// nothing). Punctuation keeps its own rules, as in WebKit: nothing breaks before `)` or `.`,
/// or on either side of a `'`, so "provider')" ends a line whole.
fn break_all(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c.is_alphanumeric() && chars.peek().is_some_and(|n| n.is_alphanumeric()) {
            out.push('\u{200B}');
        }
    }
    out
}

/// What a copy of [`break_all`] text gives: the text without the breaks.
fn unbroken(text: &str) -> String {
    text.replace('\u{200B}', "")
}

fn theme_for(choice: ThemeChoice, window: &Window) -> &'static Theme {
    let dark = match choice {
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
        ThemeChoice::System => {
            matches!(window.appearance(), gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark)
        }
    };
    if dark { &DARK } else { &LIGHT }
}

/// The text of `<p className="text-[13px] text-ink-2">` (line height the page's 1.5).
fn paragraph(t: &Theme) -> gpui::Div {
    div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_2)
}

// ------------------------------------------------------------------------------ startup card

/// `StartupGate`'s card: the page, centred on the window's paper.
pub struct StartupFailure {
    issue: StartupIssue,
    lang: Lang,
    theme: ThemeChoice,
    focus: FocusHandle,
    /// The card is `select-text`: each of its texts can be selected and copied.
    texts: [Selectable; 4],
    /// `--demo startup-check`: once drawn, print the card's texts and quit.
    check: bool,
}

impl StartupFailure {
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.texts.iter().find_map(|s| s.borrow().selected()) {
            cx.write_to_clipboard(ClipboardItem::new_string(unbroken(&text)));
        }
    }

    /// The four texts as the card shows them: the heading, `{0}失败。{1}` (the stage and the
    /// detail each through `uiDiagnostic`), the database's path, and the advice.
    pub fn texts(issue: &StartupIssue, lang: Lang) -> (String, String, Option<String>, String) {
        (
            lang.t("本地邮件数据无法打开"),
            lang.tf("{0}失败。{1}", &[&lang.diagnostic(issue.stage), &lang.diagnostic(&issue.detail)]),
            issue.database_path.clone(),
            lang.t("请完全退出 Waft，检查数据目录权限。如需从备份恢复，请先保留当前数据文件，再重新打开 Waft。"),
        )
    }
}

impl Render for StartupFailure {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme_for(self.theme, window);
        let (title, failed, path, advice) = Self::texts(&self.issue, self.lang);
        if std::mem::take(&mut self.check) {
            println!("[startup] card: {title} | {failed} | {} | {advice}", path.as_deref().unwrap_or("-"));
            cx.on_next_frame(window, |_, _, cx| cx.quit());
        }
        let focus = self.focus.clone();
        let text = |i: usize, s: String, window: &Window| selectable_text(("startup-text", i), &self.texts[i], s, &focus, t, window);
        // <main className="h-screen w-screen flex items-center justify-center bg-paper text-ink p-6">
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.paper)
            .text_color(t.ink)
            .font_family(".SystemUIFont")
            .p(px(24.))
            .track_focus(&self.focus)
            .key_context("StartupFailure")
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, {
                let texts = self.texts.clone();
                move |_, window, _| {
                    // A press outside the texts ends their selection, as a click on the page does.
                    for s in &texts {
                        s.borrow_mut().clear();
                    }
                    window.refresh();
                }
            })
            .child(
                // <section role="alert" className="max-w-lg w-full rounded-2xl border bg-surface p-5
                // shadow-lg space-y-3 select-text">
                div()
                    .max_w(px(512.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .rounded(px(16.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.surface)
                    .p(px(20.))
                    .shadow(shadow_lg())
                    .child(
                        div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(text(0, title, window)),
                    )
                    .child(paragraph(t).child(text(1, failed, window)))
                    .when_some(path, |d, path| {
                        // <code className="block break-all rounded-lg bg-wash p-2.5 text-[12px]">
                        d.child(
                            div()
                                .rounded(px(8.))
                                .bg(t.wash)
                                .p(px(10.))
                                .text_size(px(12.))
                                .line_height(px(18.))
                                .font_family(MONO)
                                .child(text(2, break_all(&path), window)),
                        )
                    })
                    .child(paragraph(t).child(text(3, advice, window))),
            )
    }
}

/// Runs the app with only the startup card, for mail data that could not be opened: the
/// window the mail window would have been (its size and title bar), closed with the app.
pub fn run_failure(issue: StartupIssue, lang: Lang, theme: ThemeChoice, window_size: (f32, f32), check: bool) {
    // As the desktop logs it (`无法启动邮件数据库`).
    eprintln!("无法启动邮件数据库: stage={} detail={}", issue.stage, issue.detail);
    gpui::set_text_autospace(true);
    gpui::set_css_text_boxes(true);
    gpui::set_font_smoothing(false);
    gpui_platform::application().run(move |cx: &mut App| {
        cx.text_system().set_language(Some(lang.tag()));
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("ctrl-c", Copy, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        // Nothing else to show: closing the card ends the app.
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(window_size.0), px(window_size.1)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Waft".into()),
                appears_transparent: cfg!(target_os = "macos"),
                traffic_light_position: Some(point(px(16.), px(19.))),
            }),
            window_background: WindowBackgroundAppearance::Opaque,
            window_min_size: Some(size(px(740.), px(560.))),
            app_id: Some(crate::identity::IDENTIFIER.into()),
            ..Default::default()
        };
        cx.open_window(options, move |window, cx| {
            let view = cx.new(|cx| {
                // The system's light or dark, followed while the card shows.
                cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
                StartupFailure {
                    issue,
                    lang,
                    theme,
                    focus: cx.focus_handle(),
                    texts: [selectable(), selectable(), selectable(), selectable()],
                    check,
                }
            });
            window.focus(&view.read(cx).focus.clone(), cx);
            view
        })
        .detach();
        cx.activate(true);
    });
}

/// `--demo startup-failure` and `startup-locate`: the failures the reference page shows
/// (native/ui-reference/startup-setup.ts).
pub fn demo_issue(demo: &str) -> Option<StartupIssue> {
    match demo {
        "startup-failure" => Some(StartupIssue {
            stage: "打开邮件数据库",
            detail: "file is not a database".into(),
            database_path: Some("/Users/alex/Library/Application Support/Waft Test/waftmail.sqlite".into()),
        }),
        "startup-locate" => Some(StartupIssue {
            stage: "查找本地邮件数据",
            detail: "Permission denied (os error 13)".into(),
            database_path: None,
        }),
        _ => None,
    }
}

/// The startup failure for a data directory that can't be created or resolved: the stage the
/// desktop reports when it can't find its data directory (`查找本地邮件数据`).
pub fn locate_failure(error: std::io::Error) -> StartupIssue {
    StartupIssue { stage: "查找本地邮件数据", detail: error.to_string(), database_path: None }
}

// ------------------------------------------------------------------------- render failures

thread_local! {
    /// Per window view: the message of the panic its drawing ended in, until 重新加载.
    static FAILED: RefCell<HashMap<EntityId, String>> = RefCell::new(HashMap::new());
    /// A panic to raise in the next drawing (`--demo render-error`).
    static FAIL_NEXT: RefCell<HashMap<EntityId, String>> = RefCell::new(HashMap::new());
    /// Per window view: the texts of the card last drawn and where its 重新加载 is
    /// (`--demo render-error-check`).
    static CARDS: RefCell<HashMap<EntityId, ([String; 3], Option<Bounds<gpui::Pixels>>)>> = RefCell::new(HashMap::new());
    /// Per window view: how many times it has drawn itself (not the card).
    static DRAWN: RefCell<HashMap<EntityId, u64>> = RefCell::new(HashMap::new());
}

fn drawn(view: EntityId) -> u64 {
    DRAWN.with(|d| d.borrow().get(&view).copied().unwrap_or(0))
}

/// `--demo render-error-check` (tests/startup_e2e.rs): the window's next drawing panics. Once
/// the card is on screen its texts are printed and 重新加载 is clicked where it was laid out;
/// once the window has drawn itself again, that is printed too, and the app quits.
pub fn check_render_error<V: 'static>(window: &mut Window, cx: &mut Context<V>) {
    let id = cx.entity_id();
    fail_next_render(id, "deliberate failure (--demo render-error-check)".into());
    cx.notify();
    cx.spawn_in(window, async move |_, cx| {
        let executor = cx.background_executor().clone();
        let pause = |ms| executor.timer(std::time::Duration::from_millis(ms));
        let mut shown = None;
        for _ in 0..100 {
            pause(100).await;
            if let Some((texts, Some(at))) = card(id) {
                shown = Some((texts, at));
                break;
            }
        }
        match shown {
            None => println!("[render-error] the card did not show"),
            Some(([title, message, reload], at)) => {
                println!("[render-error] card: {title} | {message} | {reload}");
                let before = drawn(id);
                let _ = cx.update(|window, cx| {
                    use gpui::{Modifiers, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
                    let (position, modifiers) = (at.center(), Modifiers::default());
                    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), cx);
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers, click_count: 1, first_mouse: false }),
                        cx,
                    );
                    window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers, click_count: 1 }), cx);
                });
                let mut again = false;
                for _ in 0..50 {
                    pause(100).await;
                    if card(id).is_none() && drawn(id) > before {
                        again = true;
                        break;
                    }
                }
                println!("[render-error] after {reload}: {}", if again { "the window draws itself again" } else { "still the card" });
            }
        }
        let _ = cx.update(|_, cx| cx.quit());
    })
    .detach();
}

/// The card `view` showed last: its title, the message and the button's word, and where the
/// button was laid out; `None` once the window draws itself again.
pub fn card(view: EntityId) -> Option<([String; 3], Option<Bounds<gpui::Pixels>>)> {
    if FAILED.with(|f| !f.borrow().contains_key(&view)) {
        return None;
    }
    CARDS.with(|c| c.borrow().get(&view).cloned())
}

/// The message `--demo render-error` fails with: the one WebKit gives the reference page's
/// failure (native/ui-reference/startup.tsx), so the two cards can be compared.
pub const RENDER_ERROR_DEMO: &str = "null is not an object (evaluating 'account.provider')";

/// `--demo render-error`: the next drawing of `view` panics with `message`, to show the card.
pub fn fail_next_render(view: EntityId, message: String) {
    FAIL_NEXT.with(|f| f.borrow_mut().insert(view, message));
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "Box<dyn Any>".to_owned()
    }
}

/// `AppErrorBoundary`: draws `view` with `draw`, and when that panics, the card with the
/// panic's message instead, until 重新加载 draws it again. As in the app, only building the
/// interface is covered (not event handlers or later layout and painting).
pub fn guard_render<V: 'static>(
    view: &mut V,
    lang: Lang,
    t: &'static Theme,
    window: &mut Window,
    cx: &mut Context<V>,
    draw: impl FnOnce(&mut V, &mut Window, &mut Context<V>) -> AnyElement,
) -> AnyElement {
    let id = cx.entity_id();
    if let Some(message) = FAILED.with(|f| f.borrow().get(&id).cloned()) {
        return render_error(&message, lang, t, cx);
    }
    let forced = FAIL_NEXT.with(|f| f.borrow_mut().remove(&id));
    let drawn = catch_unwind(AssertUnwindSafe(|| {
        if let Some(message) = forced {
            std::panic::panic_any(message);
        }
        draw(view, window, cx)
    }));
    match drawn {
        Ok(element) => {
            DRAWN.with(|d| *d.borrow_mut().entry(id).or_default() += 1);
            element
        }
        Err(payload) => {
            let message = panic_message(payload);
            // `componentDidCatch`: console.error("Waft render error:", …).
            eprintln!("Waft render error: {message}");
            FAILED.with(|f| f.borrow_mut().insert(id, message.clone()));
            render_error(&message, lang, t, cx)
        }
    }
}

/// The card `AppErrorBoundary` draws.
fn render_error<V: 'static>(message: &str, lang: Lang, t: &Theme, cx: &mut Context<V>) -> AnyElement {
    let id = cx.entity_id();
    let accent = t.accent;
    let (title, reload) = (lang.t("界面渲染遇到异常"), lang.t("重新加载"));
    CARDS.with(|c| {
        let mut cards = c.borrow_mut();
        let at = cards.get(&id).and_then(|(_, at)| *at);
        cards.insert(id, ([title.clone(), message.to_owned(), reload.clone()], at));
    });
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(t.paper)
        .text_color(t.ink)
        .font_family(".SystemUIFont")
        .p(px(24.))
        .child(
            // max-w-md w-full rounded-2xl border bg-surface p-5 shadow-lg space-y-3
            div()
                .max_w(px(448.))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.))
                .rounded(px(16.))
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .p(px(20.))
                .shadow(shadow_lg())
                .child(div().text_size(px(14.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(
                    // text-[12px] text-ink-2 font-mono break-all bg-wash rounded-lg p-2.5
                    div()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(t.ink_2)
                        .font_family(MONO)
                        .bg(t.wash)
                        .rounded(px(8.))
                        .p(px(10.))
                        .child(break_all(message)),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .on_children_prepainted(move |bounds, _, _| {
                            CARDS.with(|c| {
                                if let Some(card) = c.borrow_mut().get_mut(&id) {
                                    card.1 = bounds.first().copied();
                                }
                            })
                        })
                        .child(
                        // rounded-lg bg-accent text-white px-3.5 py-1.5 text-[12px] font-medium
                        div()
                            .id("render-error-reload")
                            .rounded(px(8.))
                            .bg(accent)
                            .text_color(gpui::white())
                            .px(px(14.))
                            .py(px(6.))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(reload)
                            .on_click(cx.listener(move |_, _, window, cx| {
                                // `window.location.reload()`: draw the window again from its
                                // state (the native window has no page to load anew).
                                FAILED.with(|f| f.borrow_mut().remove(&id));
                                window.refresh();
                                cx.notify();
                            })),
                    ),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card's texts in each language, as `StartupGate` writes them.
    #[test]
    fn the_card_says_which_stage_failed_and_why() {
        let issue = StartupIssue {
            stage: "打开邮件数据库",
            detail: "file is not a database".into(),
            database_path: Some("/tmp/data/waftmail.sqlite".into()),
        };
        let (title, failed, path, advice) = StartupFailure::texts(&issue, Lang::ZhCn);
        assert_eq!(title, "本地邮件数据无法打开");
        assert_eq!(failed, "打开邮件数据库失败。file is not a database");
        assert_eq!(path.as_deref(), Some("/tmp/data/waftmail.sqlite"));
        assert_eq!(advice, "请完全退出 Waft，检查数据目录权限。如需从备份恢复，请先保留当前数据文件，再重新打开 Waft。");
        let (title, failed, _, advice) = StartupFailure::texts(&issue, Lang::En);
        assert_eq!(title, "Could not open local mail data");
        assert_eq!(failed, "Open the mail database failed. file is not a database");
        assert!(advice.starts_with("Quit Waft and check permissions"));
        for lang in [Lang::ZhHant, Lang::Ja, Lang::Fr, Lang::Es] {
            let (title, failed, _, advice) = StartupFailure::texts(&issue, lang);
            for text in [&title, &failed, &advice] {
                assert!(!text.contains("邮件") && !text.contains("{0}"), "{lang:?}: {text}");
            }
        }
    }

    #[test]
    fn break_all_text_copies_without_its_breaks() {
        let path = "/Users/a/waftmail.sqlite";
        assert_eq!(unbroken(&break_all(path)), path);
        assert_eq!(break_all("ab"), "a\u{200B}b");
        // Only between letters and digits: punctuation keeps its own rules.
        assert_eq!(break_all("r')"), "r')");
        assert_eq!(break_all("s.q1"), "s.q\u{200B}1");
    }
}
