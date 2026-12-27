//! Renders reader frame documents with the native GPUI reader and saves PNG snapshots.
//!
//! Usage: waftmail-reader-snapshot <frames-dir> <out-dir> [--width 716] [--theme light|dark|paper]
//!        [--only <slug-substring>] [--max-height 8000] [--frame-only]
//! `--frame-only` leaves out the horizontal scroll row shown above wide bodies, so the
//! snapshot lines up with a capture of the WebKit reader frame alone.
//! For every `<slug>.<theme>.html` in `frames-dir` writes `<out-dir>/<slug>.<theme>.native.png`
//! and a `native.json` with the measured frame sizes and timings.
//!
//! `--scale S` draws off screen at scale factor S (2 for a Retina screen, on any display) with
//! GPUI's headless platform, the same Core Text system and Metal renderer (`headless.rs`);
//! without it each frame is drawn in a window at the display's scale.
//!
//! `--raw-mail`: `frames-dir` holds raw mail bodies (`*.html`, as `fixtures/mail`) instead of
//! exported frames, and the native pipeline makes the frames: the sanitizer (remote images
//! blocked, trackers blocked, every `cid:` given export-frames.mjs's inline picture), then the
//! reader document for the theme (`dark` is the dark-dimmed reader).
//! Snapshots are named `fixture-<slug>` as export-frames.mjs names the same mails.
//!
//! `--pictures DIR` (with `--raw-mail`): the mails once their remote pictures are loaded, each of
//! them the file of its name in DIR, or missing without one.
//!
//! `--time-open N`: no snapshots; each mail is opened N times off screen as the reader opens it
//! and the time of each step is printed (see `headless::time_open`).

mod headless;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

static FRAME_ONLY: AtomicBool = AtomicBool::new(false);
/// `--pictures DIR`.
static PICTURES: OnceLock<PathBuf> = OnceLock::new();

/// export-frames.mjs gives every `cid:` of a fixture mail this picture as an inline attachment.
const INLINE_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";

use gpui::{div, prelude::*, px, rgb, size, App, Bounds, Context, Window, WindowBounds, WindowOptions};
use gpui_platform::application;
use waftmail_mail_html::{
    mail_frame_document, sanitize_email_html, Appearance, FrameTheme, InlineAttachment, MailDocument, MailDocumentOptions,
    RemoteFetcher, RemoteRequest, ResourcePolicy, SanitizeOptions,
};
use waftmail_mail_view::{FontMap, ImageMap, MailBody, MailBodyState, PaintCaches};

struct Job {
    slug: String,
    input: PathBuf,
    output: PathBuf,
    /// `--raw-mail`: the input is a raw mail body, made into a reader frame of this theme.
    raw: Option<FrameTheme>,
}

struct Snap {
    body: Rc<RefCell<MailBodyState>>,
    caches: Rc<RefCell<PaintCaches>>,
    background: u32,
}

impl Render for Snap {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(self.background))
            .child(MailFrame(MailBody { state: self.body.clone(), caches: self.caches.clone() }.into_any_element()))
    }
}

/// The interface's `font-feature-settings`, which the app makes every font's default
/// (apps/waftmail widgets::interface_font_features) and leaves out of mail, as WebKit's
/// reader frame doesn't inherit them. Set here too, with the body drawn the way the app draws
/// it (`MailFrame`), so these samples show any interface feature reaching mail.
fn interface_font_features() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(["cv02", "cv03", "cv04", "cv11"].map(|tag| (tag.into(), 1)).to_vec()))
}

/// The body laid out and drawn without the interface's font features, as the app's
/// `widgets::Smoothed` draws it.
struct MailFrame(gpui::AnyElement);

impl gpui::Element for MailFrame {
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
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (gpui::without_default_font_features(|| self.0.request_layout(window, cx)), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        gpui::without_default_font_features(|| self.0.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        gpui::without_default_font_features(|| self.0.paint(window, cx));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let frames = PathBuf::from(args.first().expect("frames dir"));
    let out = PathBuf::from(args.get(1).expect("out dir"));
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let width: f32 = flag("--width").and_then(|w| w.parse().ok()).unwrap_or(716.0);
    let theme = flag("--theme").unwrap_or_else(|| "light".into());
    let only = flag("--only");
    let max_height: f32 = flag("--max-height").and_then(|h| h.parse().ok()).unwrap_or(8000.0);
    let scale: Option<f32> = flag("--scale").and_then(|s| s.parse().ok());
    FRAME_ONLY.store(args.iter().any(|a| a == "--frame-only"), Ordering::Relaxed);
    if let Some(pictures) = flag("--pictures") {
        let _ = PICTURES.set(pictures.into());
    }
    gpui::set_default_font_features(interface_font_features());
    let raw = args.iter().any(|a| a == "--raw-mail").then_some(match theme.as_str() {
        "dark" => FrameTheme::DarkDimmed,
        "paper" => FrameTheme::DarkPaper,
        _ => FrameTheme::Light,
    });
    std::fs::create_dir_all(&out).unwrap();
    let mut jobs: Vec<Job> = std::fs::read_dir(&frames)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.to_owned();
            let slug = match raw {
                Some(_) => format!("fixture-{}", slugify(name.strip_suffix(".html")?)),
                None => name.strip_suffix(&format!(".{theme}.html"))?.to_owned(),
            };
            if only.as_ref().is_some_and(|o| !slug.contains(o.as_str())) {
                return None;
            }
            Some(Job { output: out.join(format!("{slug}.{theme}.native.png")), slug, input: p, raw })
        })
        .collect();
    jobs.sort_by(|a, b| a.slug.cmp(&b.slug));
    let appearance = if theme == "dark" { Appearance::Dark } else { Appearance::Light };
    // The reader paper behind the frame (--waftmail-paper): light #ffffff, dark #17181c.
    let background = if theme == "light" { 0xffffff } else { 0x17181c };

    if let Some(rounds) = flag("--time-open").and_then(|n| n.parse().ok()) {
        headless::time_open(jobs, width, appearance, background, scale.unwrap_or(1.0), rounds);
        return;
    }
    if let Some(scale) = scale {
        headless::run(jobs, width, max_height, appearance, background, scale, &out);
        return;
    }
    application().run(move |cx: &mut App| {
        let caches = Rc::new(RefCell::new(PaintCaches { fonts: FontMap::default(), images: ImageMap::default() }));
        let results = Rc::new(RefCell::new(Vec::<serde_json::Value>::new()));
        run_next(jobs.into_iter().collect(), 0, width, max_height, appearance, background, caches, results, out.clone(), cx);
    });
}

#[allow(clippy::too_many_arguments)]
fn run_next(
    mut jobs: std::collections::VecDeque<Job>,
    _index: usize,
    width: f32,
    max_height: f32,
    appearance: Appearance,
    background: u32,
    caches: Rc<RefCell<PaintCaches>>,
    results: Rc<RefCell<Vec<serde_json::Value>>>,
    out: PathBuf,
    cx: &mut App,
) {
    let Some(job) = jobs.pop_front() else {
        write_summary(&results.borrow(), &caches.borrow(), &out);
        cx.quit();
        return;
    };
    // Laid out for 1x here; the window's scale factor applies from its first frame.
    let Prepared { body, height, record } = prepare(&job, width, max_height, appearance, 1.0);
    let bounds = Bounds { origin: gpui::point(px(0.), px(0.)), size: size(px(width), px(height)) };
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            kind: gpui::WindowKind::PopUp,
            ..Default::default()
        },
        {
            let body = body.clone();
            let caches = caches.clone();
            move |_, cx| cx.new(|_| Snap { body, caches, background })
        },
    );
    cx.spawn(async move |cx| {
        let Ok(window) = window.await else { return };
        // Two frames: the first lays out and paints, the second is the one captured.
        for _ in 0..3 {
            let (tx, rx) = futures_oneshot();
            let _ = window.update(cx, |_, window, _| {
                window.on_next_frame(move |_, _| {
                    let _ = tx.send(());
                });
                window.refresh();
            });
            let _ = rx.await;
        }
        let _ = window.update(cx, |_, window, cx| {
            match window.render_to_image() {
                Ok(image) => {
                    let _ = image.save(&job.output);
                }
                Err(e) => eprintln!("render_to_image failed for {}: {e:#}", job.slug),
            }
            results.borrow_mut().push(record);
            window.remove_window();
            run_next(jobs, 0, width, max_height, appearance, background, caches, results, out, cx);
        });
    })
    .detach();
}

/// A frame laid out for its snapshot.
struct Prepared {
    body: Rc<RefCell<MailBodyState>>,
    /// The height drawn, in CSS pixels.
    height: f32,
    /// What native.json records for it.
    record: serde_json::Value,
}

/// Parses and lays out `job`'s frame at `width` for a display of scale factor `scale` (box
/// edges snap to its device pixels) and writes its element boxes.
fn prepare(job: &Job, width: f32, max_height: f32, appearance: Appearance, scale: f32) -> Prepared {
    let input = std::fs::read_to_string(&job.input).unwrap_or_default();
    let started = Instant::now();
    let html = job.raw.map_or_else(|| input.clone(), |theme| raw_mail_frame(&input, theme));
    let mut doc = MailDocument::new(
        &html,
        MailDocumentOptions {
            appearance,
            policy: ResourcePolicy { allow_remote: PICTURES.get().is_some(), ..Default::default() },
            fetcher: PICTURES.get().map(from_folder),
            on_resource: Arc::new(|| {}),
        },
    );
    if job.raw == Some(FrameTheme::DarkDimmed) {
        doc.darken();
    }
    doc.set_device_scale(scale);
    let parsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let mut layout = doc.layout(width);
    let layout_ms = t.elapsed().as_secs_f64() * 1000.0;
    while doc.remote_image_answers() < doc.remote_image_requests() {
        std::thread::sleep(Duration::from_millis(2));
    }
    if doc.poll_resources() {
        layout = doc.layout(width);
    }
    let boxes: Vec<serde_json::Value> = doc
        .element_boxes()
        .into_iter()
        .map(|b| serde_json::json!([b.tag, b.x, b.y, b.width, b.height]))
        .collect();
    let _ = std::fs::write(
        job.output.with_extension("boxes.json"),
        serde_json::to_string(&boxes).unwrap_or_default(),
    );
    let frame_only = FRAME_ONLY.load(Ordering::Relaxed);
    let slider = if !frame_only && layout.overflows() { 28.0 } else { 0.0 };
    let height = (layout.frame_height + slider).min(max_height).max(40.0);
    let mut state = MailBodyState::new(doc);
    state.show_slider = !frame_only;
    let body = Rc::new(RefCell::new(state));
    let record = serde_json::json!({
        "slug": job.slug,
        "frameHeight": layout.frame_height,
        "scale": layout.scale,
        "naturalWidth": layout.natural_width,
        "maxScrollX": layout.max_scroll_x,
        "parseMs": parsed_ms,
        "layoutMs": layout_ms,
        "captured": height,
    });
    Prepared { body, height, record }
}

/// Answers for a mail's remote pictures with the files of their names in a folder.
fn from_folder(folder: &PathBuf) -> RemoteFetcher {
    let folder = folder.clone();
    Arc::new(move |request: RemoteRequest| {
        let name = request.url.path().rsplit('/').next().unwrap_or_default().to_owned();
        let picture = std::fs::read(folder.join(name)).map(Into::into).map_err(|e| e.to_string());
        std::thread::spawn(move || request.finish(picture));
    })
}

/// `native.json` and the lists of font faces that couldn't be drawn, once every job is done.
fn write_summary(results: &[serde_json::Value], caches: &PaintCaches, out: &Path) {
    let summary = serde_json::Value::Array(results.to_vec());
    std::fs::write(out.join("native.json"), serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    // Font faces the painter couldn't map to a platform font: their text is missing from
    // the images, which a pixel diff alone doesn't point at.
    let mut unresolved = caches.fonts.unresolved.clone();
    unresolved.sort();
    unresolved.dedup();
    std::fs::write(
        out.join("native-unresolved-fonts.json"),
        serde_json::to_string_pretty(&unresolved).unwrap(),
    )
    .unwrap();
    if !unresolved.is_empty() {
        eprintln!("[snapshot] font faces whose text could not be drawn: {unresolved:?}");
    }
    // Faces no platform font matches, drawn as outlines instead.
    let mut outlined = caches.fonts.outlined.clone();
    outlined.sort();
    outlined.dedup();
    std::fs::write(
        out.join("native-outlined-fonts.json"),
        serde_json::to_string_pretty(&outlined).unwrap(),
    )
    .unwrap();
}

/// A raw mail body made into the reader frame of `theme` by the native pipeline.
fn raw_mail_frame(raw: &str, theme: FrameTheme) -> String {
    // export-frames.mjs: `/cid:([^"'\s)>]+)/gi`, each content ID once, in order of appearance.
    let lower = raw.to_ascii_lowercase();
    let mut cids: Vec<&str> = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("cid:") {
        let start = from + at + 4;
        let end = raw[start..]
            .find(|c: char| matches!(c, '"' | '\'' | ')' | '>') || c.is_whitespace())
            .map_or(raw.len(), |i| start + i);
        if end > start && !cids.contains(&&raw[start..end]) {
            cids.push(&raw[start..end]);
        }
        from = end;
    }
    let attachments: Vec<InlineAttachment> = cids
        .iter()
        .map(|id| InlineAttachment { content_id: Some(format!("<{id}>")), preview_data_url: Some(INLINE_PNG.to_owned()) })
        .collect();
    let loads = PICTURES.get().is_some();
    let sanitized =
        sanitize_email_html(raw, &SanitizeOptions { allow_remote_images: loads, block_trackers: true, attachments: &attachments });
    mail_frame_document(&sanitized, theme, 1.0, loads)
}

/// export-frames.mjs's `slug`: lower case, runs of anything but `[a-z0-9]` made one `-`.
fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

fn futures_oneshot() -> (OneshotTx, OneshotRx) {
    let state = Rc::new(RefCell::new((false, None::<std::task::Waker>)));
    (OneshotTx(state.clone()), OneshotRx(state))
}
struct OneshotTx(Rc<RefCell<(bool, Option<std::task::Waker>)>>);
impl OneshotTx {
    fn send(self, _: ()) -> Result<(), ()> {
        let mut s = self.0.borrow_mut();
        s.0 = true;
        if let Some(w) = s.1.take() {
            w.wake();
        }
        Ok(())
    }
}
struct OneshotRx(Rc<RefCell<(bool, Option<std::task::Waker>)>>);
impl std::future::Future for OneshotRx {
    type Output = ();
    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        let mut s = self.0.borrow_mut();
        if s.0 {
            std::task::Poll::Ready(())
        } else {
            s.1 = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

#[allow(dead_code)]
fn _path(_: &Path) {}
