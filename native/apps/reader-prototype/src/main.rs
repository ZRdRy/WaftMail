//! WaftMail native reader prototype.
//!
//! Opens a GPUI window listing the HTML fixtures of a folder and shows the selected one in a
//! native mail body element. Each fixture is a raw mail body: it is sanitized like the app does
//! (`waftmail_mail_html::sanitize_email_html`) and put into the reader document
//! (`mail_frame_document`). No WebView, browser engine or JavaScript runtime is involved.
//!
//! Usage: waftmail-reader-prototype [fixture-dir] [--fixture NAME] [--size WxH] [--dark | --paper]
//! `--dark` is the dark app theme with "dim mail" on (the app's default: the body goes through
//! both dark-mode layers); `--paper` is the dark theme with "dim mail" off (a white sheet).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use gpui::{
    actions, div, prelude::*, px, rgb, size, App, Bounds, ClipboardItem, Context, FocusHandle,
    KeyBinding, SharedString, Window, WindowBounds, WindowOptions,
};
use gpui_platform::application;
use waftmail_mail_html::{
    mail_frame_document, sanitize_email_html, FrameTheme, MailDocument, MailDocumentOptions, ResourcePolicy,
    SanitizeOptions,
};

use waftmail_mail_view::{FontMap, ImageMap, MailBody, MailBodyState, PaintCaches};

actions!(reader, [Copy, Quit, NextMail, PreviousMail]);

struct Fixture {
    name: SharedString,
    path: PathBuf,
}

struct ReaderApp {
    fixtures: Vec<Fixture>,
    selected: usize,
    body: Option<Rc<RefCell<MailBodyState>>>,
    caches: Rc<RefCell<PaintCaches>>,
    theme: FrameTheme,
    focus: FocusHandle,
    wake: futures::channel::mpsc::UnboundedSender<()>,
}

impl ReaderApp {
    fn new(fixtures: Vec<Fixture>, selected: usize, theme: FrameTheme, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        cx.spawn(async move |this, cx| {
            while rx.next().await.is_some() {
                // Coalesce bursts of resource notifications into one relayout.
                while rx.try_recv().is_ok() {}
                let alive = this
                    .update(cx, |app, cx| {
                        if let Some(body) = &app.body {
                            body.borrow_mut().doc.poll_resources();
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
        let mut app = Self {
            fixtures,
            selected,
            body: None,
            caches: Rc::new(RefCell::new(PaintCaches { fonts: FontMap::default(), images: ImageMap::default() })),
            theme,
            focus: cx.focus_handle(),
            wake: tx,
        };
        app.load(selected);
        app
    }

    fn load(&mut self, index: usize) {
        self.selected = index;
        self.body = None;
        let Some(fixture) = self.fixtures.get(index) else { return };
        let started = std::time::Instant::now();
        let raw = std::fs::read_to_string(&fixture.path).unwrap_or_default();
        // A fixture is a raw mail body: sanitize it as the app does and put it in the reader
        // document, as `SandboxedEmailFrame` does (dark-dimmed: layer 1 here, layer 2 below).
        let policy = ResourcePolicy::default();
        let sanitized = sanitize_email_html(
            &raw,
            &SanitizeOptions { allow_remote_images: policy.allow_remote, block_trackers: true, attachments: &[] },
        );
        if let Some(error) = sanitized.error {
            eprintln!("[reader] {} could not be sanitized: {error}", fixture.name);
        }
        let theme = self.theme;
        let html = mail_frame_document(&sanitized, theme, 1.0, policy.allow_remote);
        let wake = Arc::new(Mutex::new(self.wake.clone()));
        let mut doc = MailDocument::new(
            &html,
            MailDocumentOptions {
                appearance: theme.into(),
                policy,
                fetcher: None,
                on_resource: Arc::new(move || {
                    if let Ok(tx) = wake.lock() {
                        let _ = tx.unbounded_send(());
                    }
                }),
            },
        );
        if theme == FrameTheme::DarkDimmed {
            doc.apply_dark_luminance_inversion(sanitized.declares_dark_scheme);
        }
        eprintln!(
            "[reader] sanitized and parsed {} in {:.1}ms ({} remote images blocked, {} trackers)",
            fixture.name,
            started.elapsed().as_secs_f64() * 1000.0,
            sanitized.blocked_image_count,
            sanitized.blocked_tracker_count
        );
        self.body = Some(Rc::new(RefCell::new(MailBodyState::new(doc))));
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.fixtures.len() {
            self.load(index);
            cx.notify();
        }
    }

    fn copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.body.as_ref().and_then(|b| b.borrow().doc.selected_text()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn next(&mut self, _: &NextMail, _window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.selected + 1).min(self.fixtures.len().saturating_sub(1));
        self.select(next, cx);
    }

    fn previous(&mut self, _: &PreviousMail, _window: &mut Window, cx: &mut Context<Self>) {
        self.select(self.selected.saturating_sub(1), cx);
    }
}

impl Render for ReaderApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.theme != FrameTheme::Light;
        // The dark reader paper is #17181c, the canvas dark layer 2 assumes.
        let (bg, fg, side_bg, border, selected_bg) = if dark {
            (rgb(0x17181c), rgb(0xe5e5e7), rgb(0x252527), rgb(0x3a3a3c), rgb(0x0a84ff))
        } else {
            (rgb(0xffffff), rgb(0x1d1d1f), rgb(0xf5f5f7), rgb(0xe5e5ea), rgb(0x007aff))
        };
        let list = div()
            .id("fixtures")
            .w(px(240.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .bg(side_bg)
            .border_r_1()
            .border_color(border)
            .py_2()
            .children(self.fixtures.iter().enumerate().map(|(i, f)| {
                let selected = i == self.selected;
                div()
                    .id(("fixture", i))
                    .mx_2()
                    .px_3()
                    .py_1p5()
                    .rounded_md()
                    .text_sm()
                    .when(selected, |d| d.bg(selected_bg).text_color(rgb(0xffffff)))
                    .when(!selected, |d| d.text_color(fg))
                    .child(f.name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.select(i, cx)))
            }));
        let subject: SharedString = self
            .fixtures
            .get(self.selected)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "No fixture".into());
        let reader = div()
            .id("reader")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .bg(bg)
            .child(
                div()
                    .px(px(24.))
                    .pt(px(20.))
                    .pb(px(12.))
                    .text_xl()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(fg)
                    .child(subject),
            )
            .child(div().px(px(24.)).pb(px(24.)).children(self.body.as_ref().map(|state| MailBody {
                state: state.clone(),
                caches: self.caches.clone(),
            })));
        div()
            .flex()
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::previous))
            .child(list)
            .child(reader)
    }
}

fn main() {
    let mut dir = PathBuf::from("fixtures");
    let mut initial: Option<String> = None;
    let mut window_size = (1200.0f32, 820.0f32);
    let mut theme = FrameTheme::Light;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fixture" => initial = args.next(),
            "--size" => {
                if let Some((w, h)) = args.next().and_then(|s| s.split_once('x').map(|(a, b)| (a.to_owned(), b.to_owned()))) {
                    window_size = (w.parse().unwrap_or(1200.0), h.parse().unwrap_or(820.0));
                }
            }
            "--dark" => theme = FrameTheme::DarkDimmed,
            "--paper" => theme = FrameTheme::DarkPaper,
            other => dir = PathBuf::from(other),
        }
    }
    let mut fixtures: Vec<Fixture> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "html"))
                .map(|path| Fixture {
                    name: path.file_stem().unwrap_or_default().to_string_lossy().to_string().into(),
                    path,
                })
                .collect()
        })
        .unwrap_or_default();
    fixtures.sort_by(|a, b| a.name.cmp(&b.name));
    let selected = initial
        .and_then(|name| fixtures.iter().position(|f| f.name.as_ref() == name))
        .unwrap_or(0);

    application().run(move |cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-c", Copy, None),
            KeyBinding::new("ctrl-c", Copy, None),
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("j", NextMail, None),
            KeyBinding::new("k", PreviousMail, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        let bounds = Bounds::centered(None, size(px(window_size.0), px(window_size.1)), cx);
        cx.open_window(
                WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() },
                move |window, cx| {
                    let view = cx.new(|cx| ReaderApp::new(fixtures, selected, theme, cx));
                    window.focus(&view.read(cx).focus.clone(), cx);
                    view
                },
            )
            .detach();
        cx.activate(true);
    });
}
