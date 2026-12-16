//! ThreadReader's conversation (ThreadReader.tsx): every message of the open conversation, one
//! card each (`MessageBodyBlock`), or the flat three-line header when it holds one message
//! (`isFlat`). A card shows the sender, the time, the recipients (MessageRecipients.tsx),
//! SecurityCard's line, the one-time code, the attachments (`AttachmentList`) and the body; a
//! collapsed card shows a one-line snippet instead. A body is only read and laid out while its
//! card is expanded (`useMessageBody(msg, expanded || isFlat)`), and folding the card drops it.
//!
//! The newest message is expanded when the conversation opens, or the one a search result named
//! (`searchMessageId`, `focusedSourceId`), which is then scrolled to 8px below the reader's top.

mod body_cache_e2e;
mod inline_images;
mod kept_bodies;
mod open_timing;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, point, prelude::*, px, radians, Animation, AnimationExt, AnyElement, ClipboardItem, Context, Div,
    FocusHandle, FontWeight, MouseButton, SharedString, Stateful, Transformation, Window,
};
use waftmail_core::models::{AttachmentInfo, MessageDetail, Participant};
use waftmail_mail_html::{
    mail_frame_document, sanitize_email_html, FrameTheme, MailDocument, MailDocumentOptions, RemoteFetcher, ResourcePolicy,
    SanitizeOptions,
};
use waftmail_mail_view::{FontMap, ImageMap, MailBody, MailBodyState, PaintCaches, ReadyBody};

use super::{toast::ToastKind, MenuAction, WaftApp, MONO};
pub(crate) use kept_bodies::{KeptBodies, MadeWith};
use crate::compose::ReplyMode;
use crate::i18n::Lang;
use crate::motion::{Spring, Transition, SPRING_SNAPPY, SPRING_TACTILE, TRANSITION_BASE, TRANSITION_FAST};
use crate::model::{reader_date, BodyRead, Thread};
use crate::scrollbar::{gutter_px, Source};
use crate::theme::{shadows, Shadow, Theme};
use crate::widgets::{avatar, icon, tabular_nums, Hairline, Smoothed};

/// The open conversation as the reader shows it.
pub(crate) struct ThreadView {
    pub thread_id: String,
    /// The message a search result opened it at (`focusedSourceId`).
    pub focused: Option<String>,
    pub cards: Vec<Card>,
    /// Where its bodies go when it closes (`kept_bodies.rs`), shared with the reader.
    pub kept: Rc<RefCell<KeptBodies>>,
}

impl Drop for ThreadView {
    /// The bodies of a conversation closed are kept for a while (`kept_bodies.rs`).
    fn drop(&mut self) {
        if let Ok(mut kept) = self.kept.try_borrow_mut() {
            for card in &mut self.cards {
                kept.put_away(card);
            }
        }
    }
}

impl ThreadView {
    /// One message: the flat layout, always with its body.
    pub fn flat(&self) -> bool {
        self.cards.len() == 1
    }

    /// `.waftmail-reading-column:has([data-mail-wide])`: a body shown is wider than the reading
    /// column, which then has no `max-width` (`MailDocument::mail_wide`).
    pub fn mail_wide(&self) -> bool {
        self.cards.iter().any(|c| c.body.as_ref().is_some_and(|b| b.borrow().doc.mail_wide()))
    }
}

/// One message of the conversation (`MessageBodyBlock`).
pub(crate) struct Card {
    pub msg: MessageDetail,
    pub expanded: bool,
    /// The laid-out body while the card is expanded (or flat).
    pub body: Option<Rc<RefCell<MailBodyState>>>,
    /// The fonts and decoded images the body paints with. They are keyed by the document's
    /// blobs, which no other document shares, so they go with the body (and GPUI frees an
    /// image's atlas tiles once its last handle is gone).
    pub caches: Option<Rc<RefCell<PaintCaches>>>,
    /// The body as read (`readMessageBody`), kept with it for appearance changes and replies.
    pub html: Option<String>,
    /// Trackers the sanitizer removed from the body, and their vendors.
    pub trackers: (usize, Vec<String>),
    /// The body version whose remote pictures 显示这封邮件的图片 allowed (`imagesAllowedFor`).
    /// It stays while the conversation is open, the card folded or not, as the card's state
    /// does in the app.
    pub images_allowed_for: Option<i64>,
    /// Whether the body shown was made with remote pictures allowed.
    pub remote_images: bool,
    /// Remote pictures the sanitizer blocked in the body shown (`blockedImageCount`).
    pub blocked_images: usize,
    /// The chevron's turn in degrees (0 open, -90 folded), on `SPRING_SNAPPY`.
    chevron: Spring,
    /// How many times the chevron set off, which names its animation.
    chevron_turns: u32,
    /// The body's opacity, faded in and out over `TRANSITION_BASE` as the card opens and folds
    /// (`AnimatePresence initial={false}`: a card open when the conversation opens doesn't fade).
    /// A folded card keeps its body on screen until it has faded out.
    fade: Transition,
    /// How many times the fade set off, which names its animation and its exit.
    fades: u32,
    /// Why the body couldn't be read.
    pub error: Option<String>,
    /// The body's focus (the frame's in the app). Made at the first render after the card.
    pub focus: Option<FocusHandle>,
    /// The newest body asked for (`BodyJob`, numbered by `ReaderState::builds`; 0 none) and
    /// whether it is still being made. The body shown stays until it lands; one asked for
    /// before it is dropped when it lands.
    build: u64,
    pub building: bool,
    /// Whether it is the conversation's only message (the flat layout, a wider body).
    flat: bool,
    /// Its inline pictures that came from `load_inline_images` (Content-ID, preview URL), once
    /// they came, and whether they were asked for (`thread_reader/inline_images.rs`).
    inline_images: Option<Vec<(String, String)>>,
    inline_asked: bool,
    /// What the body shown, or the one being made, is made from (`kept_bodies.rs`).
    made_with: Option<MadeWith>,
}

impl Card {
    fn new(msg: MessageDetail, expanded: bool) -> Self {
        Card {
            msg,
            expanded,
            body: None,
            caches: None,
            html: None,
            trackers: (0, Vec::new()),
            images_allowed_for: None,
            remote_images: false,
            blocked_images: 0,
            chevron: Spring::at_rest(SPRING_SNAPPY, if expanded { 0. } else { -90. }),
            chevron_turns: 0,
            fade: Transition::at_rest(TRANSITION_BASE, if expanded { 1. } else { 0. }),
            fades: 0,
            error: None,
            focus: None,
            build: 0,
            building: false,
            flat: false,
            inline_images: None,
            inline_asked: false,
            made_with: None,
        }
    }

    /// Drops the body and everything it loaded (its pictures, downloads still running).
    fn drop_body(&mut self) {
        self.body = None;
        self.caches = None;
        self.html = None;
        self.trackers = (0, Vec::new());
        self.remote_images = false;
        self.blocked_images = 0;
        self.error = None;
        // A body still being made for it is dropped when it lands.
        self.build = 0;
        self.building = false;
        // The hook's state goes with the card's body: opened again, they are asked for again.
        self.inline_images = None;
        self.inline_asked = false;
        self.made_with = None;
    }

    /// `msg.bodyVersion ?? 0`, what 显示这封邮件的图片 allows.
    fn image_version(&self) -> i64 {
        self.msg.body_version.unwrap_or(0)
    }
}

/// `useDefaultRemoteImages`' `allowByDefault`: remote pictures load by themselves unless
/// 阻止远程图片 is on, the mail is spam, or the security check hasn't found it safe or merely
/// worth caution (a dangerous mail, or one not checked yet, stays blocked).
pub(crate) fn remote_images_by_default(msg: &MessageDetail, block_remote_images: bool) -> bool {
    let risk = msg.security_analysis.as_ref().map(|a| a.risk_level.as_str());
    !block_remote_images && !msg.is_spam && matches!(risk, Some("safe" | "caution"))
}

/// Whether a card's body loads remote pictures: by default, or because 显示这封邮件的图片 was
/// pressed for this version of the body.
pub(crate) fn card_allows_remote_images(msg: &MessageDetail, allowed_for: Option<i64>, block_remote_images: bool) -> bool {
    remote_images_by_default(msg, block_remote_images) || allowed_for == Some(msg.body_version.unwrap_or(0))
}

/// The process-wide fetcher for remote pictures (crates/remote-images), made on first use.
/// Without one (the HTTP client couldn't be made) remote pictures stay unloaded.
fn remote_fetcher() -> Option<RemoteFetcher> {
    static FETCHER: LazyLock<Option<RemoteFetcher>> = LazyLock::new(|| match waftmail_remote_images::RemoteImages::shared() {
        Ok(client) => Some(client.fetcher()),
        Err(e) => {
            eprintln!("[reader] remote pictures unavailable: {e}");
            None
        }
    });
    FETCHER.clone()
}

/// The code bar's 复制 → 已复制 → 复制 swap in time (see `copy_label`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CodeSwap {
    copied: Instant,
    cleared: Option<Instant>,
    /// Changes with every step, naming the animation that draws it.
    pub generation: u32,
}

impl CodeSwap {
    pub(crate) fn copied(now: Instant, generation: u32) -> Self {
        CodeSwap { copied: now, cleared: None, generation }
    }

    pub(crate) fn clear(&mut self, now: Instant) {
        if self.cleared.is_none() {
            self.cleared = Some(now);
            self.generation += 1;
        }
    }

    /// When 已复制 starts to come in (复制 has left).
    fn entered(&self) -> Instant {
        self.copied + TRANSITION_FAST.duration
    }

    /// 已复制's scale and opacity springs, set off at `entered` and, once cleared, sent back.
    fn ok_springs(&self) -> (Spring, Spring) {
        let entered = self.entered();
        let mut scale = Spring::at_rest(SPRING_TACTILE, 0.6);
        // Reduce motion jumps the scale but still fades (motion.rs, `Spring::fading`).
        let mut opacity = Spring::at_rest(SPRING_TACTILE, 0.).fading();
        scale.retarget(1., entered);
        opacity.retarget(1., entered);
        if let Some(cleared) = self.cleared {
            let at = cleared.max(entered);
            scale.retarget(0.6, at);
            opacity.retarget(0., at);
        }
        (scale, opacity)
    }

    /// When the springs of `ok_springs` are both at rest.
    fn ok_rest(&self) -> Instant {
        let (scale, opacity) = self.ok_springs();
        let from = self.cleared.unwrap_or(self.copied).max(self.entered());
        (1..=3000u64)
            .map(|ms| from + Duration::from_millis(ms))
            .find(|at| scale.sample(*at).2 && opacity.sample(*at).2)
            .unwrap_or(from + Duration::from_secs(3))
    }

    /// Which label shows at `now` (已复制 or not), its scale and its opacity.
    pub(crate) fn at(&self, now: Instant) -> (bool, f32, f32) {
        let fast = |since: Instant| TRANSITION_FAST.ease.at(now.saturating_duration_since(since).as_secs_f32() / TRANSITION_FAST.duration.as_secs_f32());
        if now < self.entered() {
            let p = fast(self.copied);
            // 复制's scale jumps under Reduce Motion (a positional key); its opacity fades.
            let scale = if crate::motion::reduced_motion() { 0.85 } else { 1. - 0.15 * p };
            return (false, scale, 1. - p);
        }
        if self.cleared.is_some() {
            let back = self.ok_rest();
            if now >= back {
                let p = fast(back);
                let scale = if crate::motion::reduced_motion() { 1. } else { 0.85 + 0.15 * p };
                return (false, scale, p);
            }
        }
        let (scale, opacity) = self.ok_springs();
        (true, scale.sample(now).0, opacity.sample(now).0.clamp(0., 1.))
    }

    /// How long it keeps moving after `now`, if it does.
    pub(crate) fn remaining(&self, now: Instant) -> Option<Duration> {
        let end = self.end();
        (end > now).then(|| end - now)
    }

    /// If it still moves at `now`, how long its current step lasts from where the step began
    /// (copied, or cleared): the duration for the `with_animation` drawing the step, the same
    /// at every render (see `Spring::span`).
    pub(crate) fn span(&self, now: Instant) -> Option<Duration> {
        let end = self.end();
        (end > now).then(|| end - self.cleared.unwrap_or(self.copied))
    }

    fn end(&self) -> Instant {
        match self.cleared {
            None => self.ok_rest(),
            Some(_) => self.ok_rest() + TRANSITION_FAST.duration,
        }
    }
}

/// One frame at 120 Hz: an animation runs this much past the time it comes to rest, so its
/// last frame draws it at rest.
const FRAME: Duration = Duration::from_millis(8);

/// A card's chevron: ChevronDown turned by the card's spring (`rotate: expanded ? 0 : -90` on
/// `SPRING_SNAPPY`). At rest it is the chevron drawn the way it points, as WebKit draws the
/// turned outline.
fn chevron_icon(card: &Card, ix: usize, ink_2: gpui::Rgba, ink: gpui::Rgba, group: SharedString) -> AnyElement {
    let spring = card.chevron;
    let now = Instant::now();
    let at_rest = |angle: f32| icon(if angle == 0. { "chevron-down" } else { "chevron-right" }, 14., ink_2);
    let (angle, _, done) = spring.sample(now);
    if done {
        return at_rest(angle).group_hover(group, move |s| s.text_color(ink)).into_any_element();
    }
    icon("chevron-down", 14., ink_2)
        .group_hover(group, move |s| s.text_color(ink))
        .with_animation(
            SharedString::from(format!("chevron-{ix}-{}", card.chevron_turns)),
            // The spring's whole run, not the time left: see `Spring::span`.
            Animation::new(spring.span() + FRAME),
            move |svg, _| {
                let (angle, _, done) = spring.sample(Instant::now());
                // WAFT_MOTION_TRACE=1: each frame's angle, for the frame-by-frame check.
                if super::mail::controls::motion_trace() {
                    println!("[motion] card-chevron {ix} {:.1} {angle:.3}", super::mail::controls::motion_clock());
                }
                if done && angle != 0. {
                    svg.path("icons/chevron-right.svg")
                } else {
                    svg.with_transformation(Transformation::rotate(radians(angle.to_radians())))
                }
            },
        )
        .into_any_element()
}

/// A body made for the reader, with what the sanitizer counted.
/// What a body is made from, taken on the UI thread (`body_job`): the body is sanitized,
/// parsed, styled, laid out and its scene prepared on a background thread (`make`), as WebKit
/// does all of that away from the app's main thread, and the UI thread only puts it in place
/// (`body_made`).
pub(crate) struct BodyJob {
    message_id: String,
    /// `ReaderState::builds` when it was asked for: only the card's newest is shown.
    build: u64,
    raw: String,
    policy: ResourcePolicy,
    block_trackers: bool,
    theme: FrameTheme,
    text_zoom: f32,
    fetcher: Option<RemoteFetcher>,
    wake: futures::channel::mpsc::UnboundedSender<()>,
    /// The width it will be shown at, as far as is known: laid out for it there.
    width: Option<f32>,
    /// The width of the column widened for a wide body, as far as is known: a body found wide
    /// is laid out again for it there.
    wide_width: Option<f32>,
    /// Its `cid:` pictures (`thread_reader/inline_images.rs`).
    inline: inline_images::InlineSource,
    /// When it was asked for (`WAFT_PERF` timings).
    asked: Instant,
}

/// A body made on a background thread, ready to be shown.
pub(crate) struct MadeBody {
    message_id: String,
    build: u64,
    ready: ReadyBody,
    trackers: (usize, Vec<String>),
    blocked_images: usize,
    /// Inline pictures to ask `load_inline_images` for.
    inline_wanted: Vec<String>,
    /// When it was asked for, when its making started and when it was made (`WAFT_PERF`).
    times: (Instant, Instant, Instant),
}

impl BodyJob {
    /// As SandboxedEmailFrame does: the body sanitized, then put in the reader's document.
    /// Remote pictures are fetched only when allowed (otherwise the sanitizer puts its
    /// placeholders in their place and counts them); trackers are removed while 阻止跟踪器
    /// (`blockTrackers`) is on.
    fn make(self) -> MadeBody {
        let started = Instant::now();
        // Timing for WAFT_PERF_TRACE (src/perf_trace.rs); nothing without it.
        let _span = tracing::trace_span!(target: "waft_perf", "waft:body-make").entered();
        let allow_remote = self.policy.allow_remote;
        let (attachments, inline_wanted) = self.inline.resolve(&self.raw);
        let sanitized = sanitize_email_html(
            &self.raw,
            &SanitizeOptions { allow_remote_images: allow_remote, block_trackers: self.block_trackers, attachments: &attachments },
        );
        if let Some(error) = sanitized.error {
            // The WebView reader showed no body for these; neither does this one.
            eprintln!("[reader] {} could not be sanitized: {error}", self.message_id);
        }
        let html = mail_frame_document(&sanitized, self.theme, self.text_zoom, allow_remote);
        let wake = Arc::new(Mutex::new(self.wake));
        let mut doc = MailDocument::new(
            &html,
            MailDocumentOptions {
                appearance: self.theme.into(),
                policy: self.policy,
                fetcher: if allow_remote { self.fetcher } else { None },
                on_resource: Arc::new(move || {
                    if let Ok(tx) = wake.lock() {
                        let _ = tx.unbounded_send(());
                    }
                }),
            },
        );
        if self.theme == FrameTheme::DarkDimmed {
            doc.apply_dark_luminance_inversion(sanitized.declares_dark_scheme);
        }
        doc.fill_inline_images(self.inline.arrived());
        MadeBody {
            message_id: self.message_id,
            build: self.build,
            ready: ReadyBody::in_column(doc, self.width, self.wide_width),
            trackers: (sanitized.blocked_tracker_count, sanitized.blocked_tracker_vendors.clone()),
            blocked_images: sanitized.blocked_image_count,
            inline_wanted,
            times: (self.asked, started, Instant::now()),
        }
    }
}

/// A conversation opened while the reader showed the skeleton, kept back until its bodies are
/// made (or [`PENDING_AT_MOST`] has passed), so the skeleton gives way to the whole
/// conversation at once.
pub(crate) struct PendingView {
    view: ThreadView,
    since: Instant,
    focus_ix: Option<usize>,
    timer: bool,
}

impl PendingView {
    pub(crate) fn thread_id(&self) -> &str {
        &self.view.thread_id
    }
}

/// The longest the skeleton stays for bodies being made; after it the conversation shows with
/// the bodies still to come (as a frame still loading shows nothing).
const PENDING_AT_MOST: Duration = Duration::from_millis(150);

/// Makes the bodies sent to it on the background executor, one at a time and in order, and
/// hands each to the app. A job whose card is gone or wants a newer body by the time its turn
/// comes is skipped.
pub(crate) fn body_maker(cx: &mut Context<WaftApp>) -> futures::channel::mpsc::UnboundedSender<BodyJob> {
    use futures::StreamExt;
    let (jobs, mut asked) = futures::channel::mpsc::unbounded::<BodyJob>();
    // The work every first body would pay for (the system font scan, the UA style sheet, the
    // shaping threads), done once at start-up off the UI thread.
    cx.background_executor().spawn(async { waftmail_mail_html::warm_up() }).detach();
    cx.spawn(async move |this, cx| {
        while let Some(job) = asked.next().await {
            let wanted = this.read_with(cx, |app, _| app.wants_body(&job.message_id, job.build)).unwrap_or(false);
            if !wanted {
                continue;
            }
            // High: the user is waiting for it (GCD's user-initiated queue on macOS, where the
            // default one starts it later and on slower cores).
            let made = cx.background_executor().spawn_with_priority(gpui::Priority::High, async move { job.make() }).await;
            if this.update(cx, |app, cx| app.body_made(made, cx)).is_err() {
                break;
            }
        }
    })
    .detach();
    jobs
}

fn paint_caches() -> Rc<RefCell<PaintCaches>> {
    Rc::new(RefCell::new(PaintCaches { fonts: FontMap::default(), images: ImageMap::default() }))
}

/// `defaultExpanded`: the message a search opened the conversation at, else the newest.
pub(crate) fn default_expanded(ids: &[&str], focused: Option<&str>) -> Vec<bool> {
    let n = ids.len();
    ids.iter().enumerate().map(|(ix, id)| focused.map_or(ix + 1 == n, |f| *id == f)).collect()
}

/// `middleEllipsizeFilename` (src/lib/emailSanitizer.ts): long names keep their start, their end
/// and their extension.
pub(crate) fn middle_ellipsize_filename(filename: &str, max_len: usize) -> String {
    let chars: Vec<char> = filename.chars().collect();
    if chars.len() <= max_len {
        return filename.to_owned();
    }
    let slice = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    if let Some(dot) = chars.iter().rposition(|&c| c == '.').filter(|&d| d > 0 && chars.len() - d <= 8) {
        let ext = slice(dot, chars.len());
        let stem = &chars[..dot];
        let keep = 8.max(max_len.saturating_sub(chars.len() - dot + 3));
        let head = ((keep as f64) * 0.65).ceil() as usize;
        let tail = keep - head;
        let head = head.min(stem.len());
        let tail = tail.min(stem.len() - head);
        let start: String = stem[..head].iter().collect();
        let end: String = stem[stem.len() - tail..].iter().collect();
        return format!("{start}…{end}{ext}");
    }
    let head = (((max_len - 1) as f64) * 0.6).ceil() as usize;
    let tail = max_len - 1 - head;
    format!("{}…{}", slice(0, head), slice(chars.len() - tail, chars.len()))
}

/// `formatBytes`: B, then KB and MB with one decimal (`toFixed(1)`, halves rounded up).
pub(crate) fn format_bytes(bytes: i64) -> String {
    let fixed = |v: f64| format!("{:.1}", (v * 10.).round() / 10.);
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", fixed(bytes as f64 / 1024.))
    } else {
        format!("{} MB", fixed(bytes as f64 / (1024. * 1024.)))
    }
}

/// MessageRecipients' groups: 收件人, 抄送 and 密送, those that have anyone.
pub(crate) fn recipient_groups(lang: Lang, msg: &MessageDetail) -> Vec<(String, &[Participant])> {
    [("收件人", &msg.to), ("抄送", &msg.cc), ("密送", &msg.bcc)]
        .into_iter()
        .filter(|(_, people)| !people.is_empty())
        .map(|(label, people)| (lang.t(label), people.as_slice()))
        .collect()
}

/// The button's text: the first group's first person, how many more, then the other groups'
/// counts ("收件人 Priya Raman", "+1", "· 抄送 2").
pub(crate) fn recipient_summary(groups: &[(String, &[Participant])]) -> Option<(String, Option<String>, Vec<String>)> {
    let (label, people) = groups.first()?;
    let first = &people[0];
    let who = if first.name.is_empty() { &first.email } else { &first.name };
    let more = (people.len() > 1).then(|| format!("+{}", people.len() - 1));
    let rest = groups[1..].iter().map(|(label, people)| format!("· {label} {}", people.len())).collect();
    Some((format!("{label} {who}"), more, rest))
}

/// `offersUnsubscribe`: a List-Unsubscribe with a web or mail address, never on a draft.
pub(crate) fn offers_unsubscribe(msg: &MessageDetail) -> bool {
    let header = msg.list_unsubscribe.as_deref().unwrap_or("").to_ascii_lowercase();
    !msg.is_draft && (header.contains("https://") || header.contains("mailto:"))
}

/// The name a message is from, or its address.
fn sender_label(msg: &MessageDetail) -> &str {
    if msg.from.name.is_empty() { &msg.from.email } else { &msg.from.name }
}

/// The column every part of the conversation sits in (`max-w-[780px] mx-auto px-8`), without
/// its `max-width` while a body in it is wide (`ThreadView::mail_wide`).
fn column(wide: bool) -> Div {
    let column = div().mx_auto().px(px(32.));
    if wide { column.w_full() } else { column.max_w(px(780.)) }
}

/// Keeps a press to the button, so the card under it doesn't fold.
fn keep_press(_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut gpui::App) {
    cx.stop_propagation()
}

impl WaftApp {
    /// Opens a conversation at one of its messages: a search result (`selectThread(id, todo,
    /// hit)`, the reader's `searchMessageId`).
    pub(super) fn open_thread_at(&mut self, thread_id: &str, message_id: Option<String>) {
        self.reader.open_at = message_id;
        self.select_thread(thread_id);
    }

    /// Before the open conversation is read again for a refresh: it stays opened at the
    /// message a search result opened it at (the app's `searchMessageId` outlives a refresh).
    pub(super) fn keep_open_at(&mut self) {
        if self.reader.open_at.is_some() {
            return;
        }
        let shown = self.reader.thread.as_ref().or(self.reader.pending.as_ref().map(|p| &p.view));
        self.reader.open_at = shown.filter(|v| self.selected.as_ref() == Some(&v.thread_id)).and_then(|v| v.focused.clone());
    }

    /// The bodies the reader shows, in order.
    pub(super) fn reader_bodies(&self) -> impl Iterator<Item = &Rc<RefCell<MailBodyState>>> {
        self.reader.thread.iter().flat_map(|v| v.cards.iter()).filter_map(|c| c.body.as_ref())
    }

    /// The card whose body has the focus.
    pub(super) fn focused_card(&self, window: &Window) -> Option<&Card> {
        self.reader
            .thread
            .as_ref()?
            .cards
            .iter()
            .find(|c| c.body.is_some() && c.focus.as_ref().is_some_and(|f| f.is_focused(window)))
    }

    /// The body demos and the keyboard work on without a focused one: the newest shown.
    pub(super) fn primary_card(&self) -> Option<&Card> {
        self.reader.thread.as_ref()?.cards.iter().rev().find(|c| c.body.is_some())
    }

    /// ⌘C: the focused body's selection, or else the first selection in the conversation.
    pub(super) fn selected_body_text(&self, window: &Window) -> Option<String> {
        if let Some(text) = self.focused_card(window).and_then(|c| c.body.as_ref()?.borrow().doc.selected_text()) {
            return Some(text);
        }
        self.reader_bodies().find_map(|b| b.borrow().doc.selected_text())
    }

    /// Reads the open conversation's messages and lays out the bodies it shows. Opening the
    /// conversation it already shows, at the same message, keeps its cards as they are (the
    /// column stays mounted in the app).
    pub(super) fn load_thread(&mut self) {
        // The 逐封处理 card giving way to the next keeps its messages while it leaves (app/flow.rs).
        self.flow_card_leaves();
        self.link_preview = None;
        self.reader.link_source = None;
        self.reader.recipients = None;
        let open_at = self.reader.open_at.take();
        if self.reader.pending.as_ref().is_some_and(|p| self.selected.as_deref() != Some(p.view.thread_id.as_str())) {
            self.reader.pending = None;
        }
        // Read in the background with the mail database (app/detail.rs), which shows them.
        let Some(messages) = self.read_detail(&open_at) else { return };
        let Some(thread) = self.selected_thread().cloned() else {
            self.reader.thread = None;
            return;
        };
        self.show_messages(thread, open_at, messages);
    }

    /// The conversation's messages read: its cards, those it showed kept as they are.
    pub(super) fn show_messages(&mut self, thread: Thread, open_at: Option<String>, messages: Vec<waftmail_core::MessageDetail>) {
        let focused = open_at.filter(|id| messages.iter().any(|m| &m.id == id));
        // A conversation still kept back for its bodies counts as the one shown.
        let (shown, pending) = match self.reader.thread.take() {
            Some(view) => (Some(view), None),
            None => match self.reader.pending.take() {
                Some(p) => (Some(p.view), Some((p.since, p.focus_ix))),
                None => (None, None),
            },
        };
        let showed = shown.is_some();
        if let Some(mut view) = shown.filter(|v| v.thread_id == thread.id && v.focused == focused) {
            let n = messages.len();
            let mut old: Vec<Card> = std::mem::take(&mut view.cards);
            view.cards = messages
                .into_iter()
                .enumerate()
                .map(|(ix, msg)| match old.iter().position(|c| c.msg.id == msg.id) {
                    Some(at) => {
                        let mut card = old.swap_remove(at);
                        // A new version of the body (a draft saved again, a body read back
                        // from the server) is read again.
                        if card.msg.body_version != msg.body_version {
                            card.drop_body();
                        }
                        card.msg = msg;
                        card
                    }
                    None => Card::new(msg, ix + 1 == n),
                })
                .collect();
            for card in &mut view.cards {
                card.flat = n == 1;
            }
            self.load_view_bodies(&thread, &mut view);
            match pending {
                Some((since, focus_ix)) => self.reader.pending = Some(PendingView { view, since, focus_ix, timer: false }),
                None => self.reader.thread = Some(view),
            }
            // A verdict or the spam state that changed can allow or block pictures.
            self.refresh_remote_images();
            return;
        }
        let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
        let expanded = default_expanded(&ids, focused.as_deref());
        let focus_ix = focused.as_ref().and_then(|f| ids.iter().position(|id| id == f));
        let n = messages.len();
        let mut cards: Vec<Card> = messages.into_iter().zip(expanded).map(|(msg, expanded)| Card::new(msg, expanded)).collect();
        for card in &mut cards {
            card.flat = n == 1;
        }
        let mut view = ThreadView { thread_id: thread.id.clone(), focused, cards, kept: self.reader.kept_bodies.clone() };
        self.load_view_bodies(&thread, &mut view);
        // After the skeleton (nothing shown), the conversation shows once its bodies are made;
        // replacing one shown (from memory, at once) it shows now, its bodies as they come.
        if !showed && view.cards.iter().any(|c| c.building) {
            self.reader.pending = Some(PendingView { view, since: Instant::now(), focus_ix, timer: false });
            return;
        }
        self.present_view(view, focus_ix);
    }

    /// Shows a conversation just opened, scrolled to its top or to the message it was opened at.
    fn present_view(&mut self, view: ThreadView, focus_ix: Option<usize>) {
        let n = view.cards.len();
        self.reader_scroll.set_offset(point(px(0.), px(0.)));
        self.reader.thread = Some(view);
        // Below the subject (the scroller's first child), each card is the child after it,
        // with 8px of its own above the card.
        if let Some(ix) = focus_ix.filter(|_| n > 1) {
            self.reader_scroll.scroll_to_top_of_item(1 + ix);
        }
        if std::env::var_os("WAFT_READER_LOG").is_some() {
            if let Some(view) = &self.reader.thread {
                eprintln!("[reader] opened {} at {:?}", view.thread_id, view.focused);
                for (ix, c) in view.cards.iter().enumerate() {
                    eprintln!("[reader]   {ix} {} expanded {} body {}", c.msg.id, c.expanded, c.body.is_some());
                }
            }
        }
    }

    /// The bodies of the expanded cards (or of the one flat message) that aren't laid out or
    /// being made yet.
    fn load_view_bodies(&self, thread: &Thread, view: &mut ThreadView) {
        let flat = view.flat();
        for card in view.cards.iter_mut().filter(|c| (c.expanded || flat) && c.body.is_none() && !c.building) {
            self.fill_card(thread, card);
        }
    }

    fn fill_card(&self, thread: &Thread, card: &mut Card) {
        // Laid out lately and kept (`kept_bodies.rs`): shown again as it is.
        let made_with = self.made_with(card, self.allows_remote_images(card));
        if self.reader.kept_bodies.borrow_mut().take_into(card, made_with) {
            return;
        }
        match self.mailbox.read_message_body(thread, &card.msg) {
            BodyRead::Ready(html) => self.set_card_body(card, html),
            BodyRead::Failed(e) => {
                eprintln!("[reader] the body of {} could not be read: {e}", card.msg.id);
                card.drop_body();
                card.error = Some(self.lang.diagnostic(&e));
            }
            // Kept only on the server (storage cleanup removed it here): 正在加载邮件正文…
            // until it is downloaded again (app/mail.rs), which calls `set_card_body`.
            // Not an error worth a log line: the fresh copy of the conversation is on its way.
            BodyRead::Changed => {
                card.drop_body();
                card.error = Some(self.lang.diagnostic("邮件内容已更新，请刷新后重试"));
            }
            BodyRead::Downloading(download) => {
                card.drop_body();
                self.download_body(&thread.id, &card.msg, download);
            }
        }
    }

    /// A card's body laid out from what `readMessageBody` returned.
    pub(super) fn set_card_body(&self, card: &mut Card, html: String) {
        card.html = Some(html);
        self.rebuild_card_body(card);
        card.error = None;
    }

    /// Whether a card's body loads remote pictures now: also when its message was checked only
    /// now, without a stored verdict (`onLocalAnalysis`, app/security.rs).
    fn allows_remote_images(&self, card: &Card) -> bool {
        let block = self.settings.values.block_remote_images;
        card_allows_remote_images(&card.msg, card.images_allowed_for, block) || self.checked_allows_remote_images(&card.msg, block)
    }

    /// Lays a card's body out again from the body it read, as the frame reloads in the app
    /// when what it is made from changes. It is made on a background thread (`BodyJob`); the
    /// body shown, if any, stays until the new one lands, then it and its pictures go.
    fn rebuild_card_body(&self, card: &mut Card) {
        let Some(html) = card.html.clone() else { return };
        let started = Instant::now();
        let allow = self.allows_remote_images(card);
        if std::env::var_os("WAFT_READER_LOG").is_some() {
            eprintln!("[reader] body of {} asked for, remote pictures {}", card.msg.id, if allow { "allowed" } else { "blocked" });
        }
        let build = self.reader.builds.get() + 1;
        self.reader.builds.set(build);
        card.build = build;
        card.building = true;
        card.remote_images = allow;
        card.made_with = Some(self.made_with(card, allow));
        let mut job = self.body_job(html, &card.msg.id, build, allow, card.flat);
        // The body's previews from the body cache when it has them (no second read).
        let previews = card.msg.body_version.and_then(|v| self.mailbox.bodies.borrow_mut().get(&card.msg.id, v).map(|b| b.inline_previews.clone()));
        job.inline = inline_images::InlineSource::of(self.mailbox.core.clone(), card, previews);
        if self.reader.body_jobs.unbounded_send(job).is_err() {
            card.building = false;
        }
        waftmail_mail_view::add_body_time(started.elapsed());
    }

    /// Whether a card still waits for the body numbered `build`.
    fn wants_body(&self, message_id: &str, build: u64) -> bool {
        let pending = self.reader.pending.as_ref().map(|p| &p.view);
        self.reader.thread.iter().chain(pending).flat_map(|v| v.cards.iter()).any(|c| c.msg.id == message_id && c.build == build)
    }

    /// A body made on the background thread: shown if its card still wants it, else dropped.
    fn body_made(&mut self, made: MadeBody, cx: &mut Context<Self>) {
        let started = Instant::now();
        if waftmail_mail_html::perf::enabled() {
            // Where an open's time goes: waiting for the maker, making, and back to this thread.
            let (asked, making, done) = made.times;
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            eprintln!(
                "[perf] waft:body-wait {:.1}ms\n[perf] waft:body-make {:.1}ms\n[perf] waft:body-handoff {:.1}ms",
                ms(making - asked),
                ms(done - making),
                ms(started - done)
            );
            // The mark stays for the desktop's own measure, `waft:thread-open-to-body`, at the
            // body's first paint (crates/mail-html/src/document.rs).
            waftmail_mail_html::perf::measure_to_here("waft:thread-open-to-body-made", "waft:thread-open");
        }
        let mut made = Some(made);
        for pending in [true, false] {
            let view = if pending { self.reader.pending.as_mut().map(|p| std::mem::replace(&mut p.view.cards, Vec::new())) } else { self.reader.thread.as_mut().map(|v| std::mem::take(&mut v.cards)) };
            let Some(mut cards) = view else { continue };
            if let Some(card) = cards.iter_mut().find(|c| made.as_ref().is_some_and(|m| c.msg.id == m.message_id && c.build == m.build)) {
                if let Some(made) = made.take() {
                    let wanted = self.install_body(card, made);
                    self.ask_inline_images(card, wanted, cx);
                }
            }
            if pending {
                if let Some(p) = self.reader.pending.as_mut() {
                    p.view.cards = cards;
                }
            } else if let Some(v) = self.reader.thread.as_mut() {
                v.cards = cards;
            }
        }
        waftmail_mail_view::add_body_time(started.elapsed());
        cx.notify();
    }

    /// Puts a body made on the background thread in its card, in place of the one shown.
    fn install_body(&self, card: &mut Card, made: MadeBody) -> Vec<String> {
        let mut state = MailBodyState::from_ready(made.ready);
        // Inline pictures that arrived while it was made.
        if let Some(images) = card.inline_images.as_ref() {
            state.doc.fill_inline_images(images);
        }
        // Pictures that came in after it was laid out.
        state.doc.poll_resources();
        let me = self.me.clone();
        let source = made.message_id.clone();
        state.on_link = Some(Rc::new(move |event, window, cx| {
            if let Some(view) = me.upgrade() {
                view.update(cx, |app, cx| {
                    // The link warning checks the link against the message it is in.
                    app.reader.link_source = Some(source.clone());
                    app.on_link_event(event, window, cx)
                });
            }
        }));
        self.attach_reader(&mut state);
        card.body = Some(Rc::new(RefCell::new(state)));
        card.caches = Some(paint_caches());
        card.trackers = made.trackers;
        card.blocked_images = made.blocked_images;
        card.building = false;
        made.inline_wanted
    }

    /// The bodies whose remote pictures are now allowed or blocked when they weren't before
    /// (阻止远程图片 switched, a security verdict or the spam state changed), made again; the
    /// others are left as they are, as React keeps a frame whose `srcDoc` didn't change. A body
    /// still being made counts too: a verdict that lands before its first body (a local check
    /// faster than the layout) would otherwise leave it with the pictures it was asked with.
    pub(super) fn refresh_remote_images(&mut self) {
        let Some(mut view) = self.reader.thread.take() else { return };
        for card in view.cards.iter_mut().filter(|c| c.body.is_some() || c.building) {
            if self.allows_remote_images(card) != card.remote_images {
                self.rebuild_card_body(card);
            }
        }
        self.reader.thread = Some(view);
    }

    /// 显示这封邮件的图片: this version of the card's body loads its remote pictures.
    pub(super) fn show_card_images(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(mut view) = self.reader.thread.take() else { return };
        if let Some(card) = view.cards.get_mut(ix) {
            card.images_allowed_for = Some(card.image_version());
            if card.body.is_some() && !card.remote_images {
                self.rebuild_card_body(card);
            }
        }
        self.reader.thread = Some(view);
        cx.notify();
    }

    /// The bodies again after an appearance change (theme, 深色模式下调暗邮件, text size), as
    /// the frames reload in the app. Without the conversation's cards, the conversation.
    pub(super) fn reload_body(&mut self) {
        self.link_preview = None;
        // Made for the appearance before: none will be shown again.
        self.reader.kept_bodies.borrow_mut().clear();
        if self.reader.thread.as_ref().map(|v| &v.thread_id) != self.selected.as_ref() {
            return self.load_thread();
        }
        let Some(mut view) = self.reader.thread.take() else { return };
        for card in view.cards.iter_mut().filter(|c| c.body.is_some()) {
            self.rebuild_card_body(card);
        }
        self.reader.thread = Some(view);
    }

    /// Dark mode dims the mail as the app does by default ("dim mail" on): dark layer 1
    /// rewrites the body's colours, layer 2 lifts what is still too dark once styled.
    fn frame_theme(&self) -> FrameTheme {
        match (self.theme().dark, self.darken_messages) {
            (false, _) => FrameTheme::Light,
            (true, true) => FrameTheme::DarkDimmed,
            (true, false) => FrameTheme::DarkPaper,
        }
    }

    /// Lets every body kept go (the bodies read and those kept laid out), as when memory is
    /// short.
    pub(crate) fn drop_body_caches(&mut self) {
        self.detail.trim(None);
        self.mailbox.bodies.borrow_mut().trim(&Default::default());
        self.reader.kept_bodies.borrow_mut().clear();
        waftmail_mail_html::clear_dark_html_cache();
    }

    /// No new conversation for a while, even with the reader still visible.
    pub(super) fn trim_reader_history(&mut self) -> bool {
        let layouts = self.reader.kept_bodies.borrow_mut().trim_idle();
        let sources = self.mailbox.bodies.borrow_mut().trim_idle();
        layouts || sources
    }

    /// 15 s after the window was hidden (`trimInactiveCaches`): only the open conversation's
    /// bodies read stay, and none laid out is kept (the open conversation's cards hold their
    /// own).
    pub(crate) fn trim_inactive_caches(&mut self) {
        self.detail.trim(self.selected.as_deref());
        let view = self.reader.thread.as_ref().or_else(|| self.reader.pending.as_ref().map(|pending| &pending.view));
        let keep = view.into_iter().flat_map(|v| v.cards.iter().map(|c| c.msg.id.as_str())).collect();
        self.mailbox.bodies.borrow_mut().trim(&keep);
        self.reader.kept_bodies.borrow_mut().clear();
        waftmail_mail_html::clear_dark_html_cache();
    }

    /// What a card's body would be made from now, remote pictures `allow`ed or not.
    fn made_with(&self, card: &Card, allow: bool) -> MadeWith {
        MadeWith {
            version: card.msg.body_version,
            theme: self.frame_theme(),
            text_zoom: self.settings.values.text_zoom as f32,
            allow_remote: allow,
            block_trackers: self.settings.values.block_trackers,
        }
    }

    /// What a card's body is made from now (`BodyJob`).
    fn body_job(&self, raw: String, message_id: &str, build: u64, allow_remote: bool, flat: bool) -> BodyJob {
        // `srcset` is chosen for the column and display the last body was painted in; before
        // any was, for the window's display and the default column.
        let (column_width, display_density) = waftmail_mail_view::last_painted_display().unwrap_or((0.0, 1.0));
        let policy = ResourcePolicy { allow_remote, column_width, display_density, ..ResourcePolicy::default() };
        let theme = self.frame_theme();
        // Laid out for the width the last body of its kind (flat or in a card) was shown at.
        let width = self.reader.body_widths.get()[flat as usize];
        let wide_width = self.reader.body_wide_widths.get()[flat as usize];
        BodyJob {
            message_id: message_id.to_owned(),
            build,
            raw,
            policy,
            block_trackers: self.settings.values.block_trackers,
            theme,
            text_zoom: self.settings.values.text_zoom as f32,
            fetcher: if allow_remote { remote_fetcher() } else { None },
            wake: self.wake.clone(),
            width: (width > 0.0).then_some(width),
            wide_width: (wide_width > 0.0).then_some(wide_width),
            inline: inline_images::InlineSource::none(),
            asked: Instant::now(),
        }
    }

    /// The bodies' focus handles, made before the reader is drawn (cards are made where there
    /// is no context to make them).
    pub(super) fn prepare_reader(&mut self, cx: &mut Context<Self>) {
        // A conversation kept back for its bodies: shown once they are made, or once it has
        // waited long enough (a frame is asked for then).
        if let Some(pending) = self.reader.pending.as_mut() {
            let waited = pending.since.elapsed();
            if waited >= PENDING_AT_MOST || !pending.view.cards.iter().any(|c| c.building) {
                if let Some(pending) = self.reader.pending.take() {
                    self.present_view(pending.view, pending.focus_ix);
                }
            } else if !pending.timer {
                pending.timer = true;
                // Not before the limit (a timer can go off early on Windows): this is the
                // one look, and an early one would keep the conversation back.
                let due = pending.since + PENDING_AT_MOST;
                cx.spawn(async move |this, cx| {
                    crate::deadline::until(cx.background_executor(), due).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
        }
        // The widths bodies are shown at, flat and in cards, which the next is laid out for.
        // A column widened for a wide body is kept apart (`body_wide_widths`).
        if let Some(view) = self.reader.thread.as_ref() {
            let wide = view.mail_wide();
            let kept = if wide { &self.reader.body_wide_widths } else { &self.reader.body_widths };
            let mut widths = kept.get();
            for card in &view.cards {
                if let Some(body) = card.body.as_ref() {
                    let width = body.borrow().doc.reader_layout().column_width;
                    if width > 0.0 {
                        widths[card.flat as usize] = width;
                    }
                }
            }
            kept.set(widths);
        }
        if let Some(view) = self.reader.thread.as_mut() {
            for card in view.cards.iter_mut().filter(|c| c.focus.is_none()) {
                card.focus = Some(cx.focus_handle());
            }
        }
        // Bodies shown since the mail was translated are translated too (`reader/translation.rs`).
        self.sync_translation(cx);
        // The find bar's query and marks on every body shown (reader/find.rs).
        self.sync_find();
    }

    /// A click on a card's header or its chevron: expands it (reading and laying out its body)
    /// or folds it (dropping the body, and the focus if the body had it).
    pub(super) fn toggle_card(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.selected_thread().cloned() else { return };
        let Some(mut view) = self.reader.thread.take() else { return };
        if !view.flat() {
            if let Some(card) = view.cards.get_mut(ix) {
                card.expanded = !card.expanded;
                let now = Instant::now();
                card.chevron.retarget(if card.expanded { 0. } else { -90. }, now);
                card.chevron_turns += 1;
                card.fade.animate(if card.expanded { 1. } else { 0. }, now);
                card.fades += 1;
                if super::mail::controls::motion_trace() {
                    println!("[motion] card-toggle {ix} {:.1} {}", super::mail::controls::motion_clock(), card.expanded);
                }
                if card.expanded {
                    // Opened again while it fades out: the body still shown comes back.
                    if card.body.is_none() {
                        self.fill_card(&thread, card);
                    }
                } else {
                    if card.focus.as_ref().is_some_and(|f| f.is_focused(window)) {
                        window.focus(&self.focus, cx);
                    }
                    if self.reader.recipients.as_ref().is_some_and(|(id, _)| *id == card.msg.id) {
                        self.reader.recipients = None;
                    }
                    // The body goes, with everything it loaded, once it has faded out.
                    let (id, fades) = (card.msg.id.clone(), card.fades);
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(TRANSITION_BASE.duration + FRAME).await;
                        let _ = this.update(cx, |app, cx| {
                            let Some(view) = app.reader.thread.as_mut() else { return };
                            let kept = view.kept.clone();
                            let card = view.cards.iter_mut().find(|c| c.msg.id == id);
                            if let Some(card) = card.filter(|c| !c.expanded && c.fades == fades) {
                                // Kept for a while, should it be opened again (`kept_bodies.rs`).
                                kept.borrow_mut().put_away(card);
                                card.drop_body();
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
        }
        self.reader.thread = Some(view);
        cx.notify();
    }

    /// 回复 / 全部回复 / 转发这封邮件 on a card: `openReply(msg, mode)` for that message.
    fn reply_from_card(&mut self, ix: usize, mode: ReplyMode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.reader.thread.as_ref().and_then(|v| v.cards.get(ix)) else { return };
        let (msg, html) = (card.msg.clone(), card.html.clone());
        self.reply_to_message(msg, html, mode, window, cx);
    }

    /// The sender's address, copied (`点击复制发件人邮箱`).
    fn copy_sender(&mut self, email: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(email.clone()));
        let title = self.lang.tf("已复制 {0}", &[&email]);
        self.toast(ToastKind::Success, title, None, cx);
    }

    /// The one-time code, copied; the button says 已复制 for 1.4s.
    fn copy_code(&mut self, id: String, code: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
        let title = self.lang.tf("验证码 {0} 已复制", &[&code]);
        self.toast(ToastKind::Success, title, None, cx);
        if self.reader.copied_code.as_deref() != Some(id.as_str()) {
            let generation = self.reader.code_swap.as_ref().map_or(0, |(_, s)| s.generation + 1);
            self.reader.code_swap = Some((id.clone(), CodeSwap::copied(Instant::now(), generation)));
        }
        self.reader.copied_code = Some(id.clone());
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(1400)).await;
            let _ = this.update(cx, |app, cx| {
                if app.reader.copied_code.as_deref() == Some(id.as_str()) {
                    app.reader.copied_code = None;
                    if let Some((_, swap)) = app.reader.code_swap.as_mut().filter(|(swap_id, _)| *swap_id == id) {
                        swap.clear(Instant::now());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Opens or closes a message's recipient details. A press on the button that closed them
    /// (the popover closes at any press outside it) leaves them closed.
    fn toggle_recipients(&mut self, id: String, position: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.reader.recipients_closed.take() == Some((id.clone(), position)) {
            return;
        }
        let Some(card) = self.reader.thread.as_ref().and_then(|v| v.cards.iter().find(|c| c.msg.id == id)) else { return };
        let lang = self.lang;
        // The details' first column is as wide as its widest label (`grid-cols-[auto_…]`).
        let width = recipient_groups(lang, &card.msg)
            .iter()
            .map(|(label, people)| {
                let label = super::reader::text_width(window, label, 12., FontWeight::MEDIUM);
                let count = if people.len() > 1 {
                    4. + super::reader::text_width(window, &people.len().to_string(), 12., FontWeight::MEDIUM)
                } else {
                    0.
                };
                label + count
            })
            .fold(0f32, f32::max);
        self.reader.recipients = Some((id, width.ceil()));
        cx.notify();
    }

    // ------------------------------------------------------------------ rendering

    /// The scrolling part of the reader for the open conversation.
    pub(super) fn render_thread(&self, th: &Thread, cx: &mut Context<Self>) -> AnyElement {
        let view = self.reader.thread.as_ref().filter(|v| v.thread_id == th.id);
        let gutter = gutter_px(&Source::Div(&self.reader_scroll));
        // The first layout of a body can change overflow (especially on Dock
        // rebuild, with an empty scroll handle). GPUI measures it in prepaint,
        // after the column and thumb were built from the previous extent.
        let first_paint = view.is_some_and(|v| {
            v.cards.iter().filter_map(|c| c.body.as_ref()).any(|b| b.borrow().first_painted().is_none())
        });
        let scroll = div()
            .when(first_paint, |d| {
                let handle = self.reader_scroll.clone();
                d.on_children_prepainted(move |_, window, _| {
                    if gutter_px(&Source::Div(&handle)) != gutter {
                        window.request_animation_frame();
                    }
                })
            })
            .id("reader-scroll")
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.reader_scroll)
            .pr(gutter);
        if let Some(view) = view.filter(|v| v.flat()) {
            return scroll.child(self.flat_message(th, &view.cards[0], cx)).into_any_element();
        }
        let wide = view.is_some_and(|v| v.mail_wide());
        let cards = view.map(|v| &v.cards[..]).unwrap_or(&[]);
        let n = cards.len();
        scroll
            // `pt-4` of the column, the subject's `pt-1`, and the 16px between it and the cards
            // less the 8px each card keeps above itself.
            .child(column(wide).pt(px(16.)).pb(px(8.)).child(self.thread_subject(th, cx)))
            .children(cards.iter().enumerate().map(|(ix, card)| {
                // `space-y-3` between the cards and the column's `pb-10` below the last.
                column(wide).pt(px(8.)).pb(px(if ix + 1 == n { 40. } else { 4. })).child(self.message_card(th, card, ix, cx))
            }))
            .into_any_element()
    }

    /// The multi-message header: the subject (`text-[19px] font-semibold
    /// tracking-[-0.022em] leading-[1.35]`) and the conversation's labels.
    fn thread_subject(&self, th: &Thread, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        // `displaySubject`: the translation while the conversation is shown translated.
        let subject = self.display_subject(th);
        let subject = if subject.is_empty() { self.lang.t("(无主题)") } else { subject };
        div()
            .pt(px(4.))
            .child(
                div()
                    .text_size(px(19.))
                    .line_height(px(19. * 1.35))
                    .font_weight(FontWeight::SEMIBOLD)
                    .letter_spacing(px(-0.022 * 19.))
                    .text_color(t.ink)
                    .child(subject),
            )
            // The labels and the decision model's tag (`empty:hidden`, app/triage.rs).
            .map(|d| {
                let tag = self.triage_tag(&th.id, cx);
                if th.labels.is_empty() && tag.is_none() {
                    return d;
                }
                let labels = th.labels.iter().map(|l| {
                    div()
                        .flex_none()
                        .rounded(px(9999.))
                        .bg(t.wash)
                        .px(px(10.))
                        .py(px(2.))
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink_2)
                        .child(l.clone())
                });
                d.child(div().mt(px(8.)).flex().flex_wrap().items_center().gap(px(6.)).children(labels).children(tag))
            })
    }

    /// A conversation of one message: ThreadReader's flat single-message header
    /// (`MessageBodyBlock` with `isFlat`), then its body.
    fn flat_message(&self, th: &Thread, card: &Card, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let msg = &card.msg;
        let subject = self.display_subject(th);
        let subject = if subject.is_empty() { lang.t("(无主题)") } else { subject };
        let header = div()
            .flex()
            .items_start()
            .gap(px(14.))
            .pt(px(4.))
            .pb(px(14.))
            .mb(px(14.))
            .border_b_w(1.)
            .border_color(t.border)
            .child(avatar(t, sender_label(msg), &msg.from.email, 36., 13.5).mt(px(2.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(self.sender_line(th, card, 0, true, cx))
                    .child(
                        div()
                            .mt(px(2.))
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x(px(8.))
                            .gap_y(px(4.))
                            .child(
                                // text-[14px] font-medium tracking-[-0.012em] leading-[1.4]
                                div()
                                    .text_size(px(14.))
                                    .line_height(px(19.6))
                                    .font_weight(FontWeight::MEDIUM)
                                    .letter_spacing(px(-0.012 * 14.))
                                    .text_color(t.ink)
                                    .child(subject),
                            )
                            .children(th.labels.iter().map(|l| {
                                div()
                                    .flex_none()
                                    .rounded(px(9999.))
                                    .bg(t.wash)
                                    .px(px(8.))
                                    .py(px(2.))
                                    .text_size(px(10.5))
                                    .line_height(px(15.75))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink_2)
                                    .child(l.clone())
                            }))
                            // How the decision model filed it (TriageTag, app/triage.rs).
                            .children(self.triage_tag(&th.id, cx)),
                    )
                    .children(self.recipients(card, 0, cx)),
            );
        let wide = card.body.as_ref().is_some_and(|b| b.borrow().doc.mail_wide());
        column(wide)
            // pt-4 of the reading column plus py-2 of the message; below the body, the message
            // body's pb-6, the message's py-2 and the column's pb-10 (72px under the frame in
            // the WebKit reader).
            .pt(px(24.))
            .pb(px(72.))
            .child(header)
            .child(div().mb(px(8.)).child(self.security_line(card, cx)))
            .child(div().pt(px(4.)).children(self.body_blocks(card, 0, cx)))
    }

    /// A message of a longer conversation (`rounded-xl border bg-surface`), folded to its
    /// header and snippet or expanded to its body.
    fn message_card(&self, th: &Thread, card: &Card, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = self.theme();
        let msg = &card.msg;
        let expanded = card.expanded;
        let hover = Theme::alpha(t.wash, 0.5);
        let header = div()
            .id(("card-header", ix))
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(16.))
            .py(px(12.))
            .on_click(cx.listener(move |app, _, window, cx| app.toggle_card(ix, window, cx)))
            .child(
                avatar(t, sender_label(msg), &msg.from.email, 28., 11.5)
                    .mt(px(2.))
                    .shadow(shadows(&[Shadow(0., 0., 0., 0.5, gpui::Rgba { r: 0., g: 0., b: 0., a: 0.08 }, true)])),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(self.sender_line(th, card, ix, false, cx))
                    .map(|d| {
                        if expanded {
                            d.children(self.recipients(card, ix, cx))
                        } else {
                            let snippet = msg.snippet.split_whitespace().collect::<Vec<_>>().join(" ");
                            d.child(
                                div()
                                    .mt(px(2.))
                                    .min_h(px(18.))
                                    .truncate()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(t.ink_3)
                                    .child(snippet),
                            )
                        }
                    }),
            );
        div()
            .id(("card", ix))
            .group(SharedString::from(format!("card-{ix}")))
            .rounded(px(12.))
            .border_1()
            .border_color(t.border)
            .bg(t.surface)
            .when(!expanded, |d| d.hover(move |s| s.bg(hover)))
            .child(header)
            .child(div().px(px(16.)).mb(px(8.)).child(self.security_line(card, cx)))
            .children(self.card_body(card, ix, cx))
    }

    /// An open card's body (`motion.div key="card-body"`), fading in as it opens and out as it
    /// folds (opacity over `TRANSITION_BASE`), shown until it has faded out.
    fn card_body(&self, card: &Card, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = Instant::now();
        let (opacity, done) = card.fade.sample(now);
        if !card.expanded && done {
            return None;
        }
        let body = div().pl(px(56.)).pr(px(16.)).pb(px(16.)).children(self.body_blocks(card, ix, cx));
        if done {
            return Some(body.opacity(opacity).into_any_element());
        }
        let fade = card.fade;
        let laid_out = card.body.is_some();
        Some(
            body.with_animation(
                SharedString::from(format!("card-body-{ix}-{}", card.fades)),
                // The whole fade, not the time left: see `Spring::span`.
                Animation::new(fade.span() + FRAME),
                move |d, _| {
                    let opacity = fade.sample(Instant::now()).0;
                    // WAFT_MOTION_TRACE=1: each frame's opacity, for the frame-by-frame check.
                    if super::mail::controls::motion_trace() {
                        println!("[motion] card-body {ix} {:.1} {opacity:.4} {laid_out}", super::mail::controls::motion_clock());
                    }
                    d.opacity(opacity)
                },
            )
            .into_any_element(),
        )
    }

    /// Line 1 of a message's header: the sender, their address, the unsubscribe and draft chips,
    /// then the replied mark, the card's reply buttons, the attachment mark, the time and the
    /// chevron.
    fn sender_line(&self, th: &Thread, card: &Card, ix: usize, flat: bool, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let msg = &card.msg;
        let expanded = card.expanded || flat;
        let (wash, ink) = (t.wash, t.ink);
        let group = SharedString::from(format!("card-{ix}"));
        let unsubscribe = (expanded && offers_unsubscribe(msg) && th.folder != "spam" && !msg.is_spam).then(|| {
            // While it works: a spinner, 正在退订…, and `disabled:opacity-60` (app/reader/export.rs).
            let working = self.unsubscribe_chip_busy(&msg.id);
            let id = msg.id.clone();
            div()
                .id("unsubscribe")
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(9999.))
                .border_1()
                .border_color(t.border)
                .px(px(8.))
                .py(px(2.))
                .text_size(px(10.5))
                .line_height(px(15.75))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
                .when(!working, |d| d.hover(move |s| s.bg(wash).text_color(ink)))
                .when(working, |d| d.opacity(0.6))
                .child(if working {
                    super::mail::controls::spinner(format!("unsubscribe-{id}"), 12., t.ink_2)
                } else {
                    icon("bell-off", 12., t.ink_2).into_any_element()
                })
                .child(lang.t(if working { "正在退订…" } else { "退订" }))
                .on_mouse_down(MouseButton::Left, keep_press)
                .when(!working, |d| {
                    d.on_click(cx.listener(move |app, _, window, cx| {
                        let action = super::reader::export::FileAction::Unsubscribe(id.clone());
                        app.run_menu_action(MenuAction::ReaderFile(action), window, cx)
                    }))
                })
        });
        let delivery = match msg.local_state.as_deref() {
            Some(state @ ("queued" | "failed")) => Some(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(t.amber)
                    .child(lang.t(if state == "queued" { "等待投递" } else { "投递失败，草稿已保留" }))
                    .into_any_element(),
            ),
            Some("uncertain") => Some(
                div()
                    .flex_none()
                    .rounded(px(4.))
                    .bg(gpui::Rgba { r: 245. / 255., g: 158. / 255., b: 11. / 255., a: 0.14 })
                    .px(px(6.))
                    .py(px(2.))
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.amber)
                    .child(lang.t("投递结果待确认"))
                    .into_any_element(),
            ),
            _ => None,
        };
        let left = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            // A draft has two chips beside the name, a sent message 再次编辑; in a narrow reader
            // they move to a line of their own.
            .when(msg.is_draft || msg.is_sent, |d| d.flex_wrap().gap_y(px(4.)))
            .child(
                div()
                    .flex_none()
                    .max_w(gpui::relative(0.6))
                    .text_size(px(if flat { 14. } else { 13.5 }))
                    .line_height(px(if flat { 21. } else { 20.25 }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ink)
                    .truncate()
                    .child(sender_label(msg).to_owned()),
            )
            .when(!msg.from.email.is_empty() && !msg.from.name.is_empty(), |d| {
                let email = msg.from.email.clone();
                d.child(
                    div()
                        .id("sender-email")
                        .min_w_0()
                        .text_size(px(11.5))
                        .line_height(px(17.25))
                        .text_color(t.ink_3)
                        .truncate()
                        .hover(move |s| s.text_color(ink))
                        .child(format!("<{}>", msg.from.email))
                        .on_mouse_down(MouseButton::Left, keep_press)
                        .on_click(cx.listener(move |app, _, _, cx| app.copy_sender(email.clone(), cx))),
                )
            })
            .children(unsubscribe)
            .children(self.draft_chips(msg, cx))
            .children(delivery);

        let replies = (!flat && !msg.is_draft).then(|| {
            [(ReplyMode::Reply, "reply"), (ReplyMode::ReplyAll, "reply-all"), (ReplyMode::Forward, "forward")].map(|(mode, name)| {
                let own = SharedString::from(format!("card-{ix}-{name}"));
                div()
                    .id(name)
                    .group(own.clone())
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded(px(6.))
                    .hover(move |s| s.bg(wash))
                    .when(!card.expanded, |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                    .child(icon(name, 14., t.ink_2).group_hover(own, move |s| s.text_color(ink)))
                    .on_mouse_down(MouseButton::Left, keep_press)
                    .on_click(cx.listener(move |app, _, window, cx| app.reply_from_card(ix, mode, window, cx)))
            })
        });
        let attachments = msg.attachments.iter().filter(|a| !a.is_inline).count();
        let chevron = (!flat).then(|| {
            let own = SharedString::from(format!("card-{ix}-chevron"));
            div()
                .id("chevron")
                .group(own.clone())
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(8.))
                .hover(move |s| s.bg(wash))
                .child(chevron_icon(card, ix, t.ink_2, ink, own))
                .on_mouse_down(MouseButton::Left, keep_press)
                .on_click(cx.listener(move |app, _, window, cx| app.toggle_card(ix, window, cx)))
        });
        let right = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_none()
            .text_size(px(12.))
            .line_height(px(18.))
            .font_features(tabular_nums())
            .text_color(t.ink_3)
            .when(msg.is_answered, |d| d.child(self.answered_mark()))
            .children(replies.into_iter().flatten())
            .when(!flat && !card.expanded && attachments > 0, |d| d.child(icon("paperclip", 14., t.ink_3)))
            .child(div().flex_none().child(reader_date(msg.date, self.mailbox.now_ms, lang)))
            .children(chevron);
        div().flex().items_center().justify_between().gap(px(8.)).min_h(px(20.)).child(left).child(right)
    }

    /// The same non-interactive status icon appears beside a sender and in a message header.
    pub(super) fn answered_mark(&self) -> impl IntoElement + use<> {
        let t = self.theme();
        let label = gpui::SharedString::from(self.lang.t("已回复"));
        div()
            .id("answered")
            .flex_none()
            .size(px(14.))
            .role(gpui::Role::Image)
            .aria_label(label.clone())
            .map(|d| super::title_tip::title(d, label, t))
            .child(icon("reply", 14., t.ink_3))
    }

    /// MessageRecipients: "收件人 Priya Raman · 抄送 2 ⌄", and the details below it when open.
    pub(super) fn recipients(&self, card: &Card, ix: usize, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.theme();
        let lang = self.lang;
        let groups = recipient_groups(lang, &card.msg);
        let (first, more, rest) = recipient_summary(&groups)?;
        let open = self.reader.recipients.as_ref().filter(|(id, _)| *id == card.msg.id).map(|(_, w)| *w);
        let own = SharedString::from(format!("recipients-{ix}"));
        let ink = t.ink;
        let id = card.msg.id.clone();
        let chevron = icon("chevron-down", 12., t.ink_2)
            .group_hover(own.clone(), move |s| s.text_color(ink))
            .when(open.is_some(), |i| i.with_transformation(Transformation::rotate(radians(std::f32::consts::PI))));
        let button = div()
            .id("recipients")
            .group(own)
            .flex()
            .max_w_full()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .rounded(px(4.))
            .text_size(px(12.))
            .line_height(px(20.))
            .text_color(t.ink_2)
            .hover(move |s| s.text_color(ink))
            .child(div().min_w_0().truncate().child(first))
            .children(more.map(|m| div().flex_none().font_features(tabular_nums()).child(m)))
            .children(rest.into_iter().map(|r| div().flex_none().font_features(tabular_nums()).child(r)))
            .child(chevron)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    app.toggle_recipients(id.clone(), e.position, window, cx);
                }),
            );
        let details = open.map(|label_w| {
            let closing = card.msg.id.clone();
            let rows = groups.iter().map(|(label, people)| {
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(label_w))
                            .flex()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink_2)
                            .child(label.clone())
                            .when(people.len() > 1, |d| d.child(div().ml(px(4.)).font_features(tabular_nums()).child(people.len().to_string()))),
                    )
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).children(people.iter().map(|p| {
                        div()
                            .flex()
                            .flex_col()
                            .text_color(t.ink)
                            // `[overflow-wrap:anywhere]` (MessageRecipients.tsx).
                            .overflow_wrap(gpui::OverflowWrap::Anywhere)
                            .when(!p.name.is_empty() && p.name != p.email, |d| d.child(div().font_weight(FontWeight::MEDIUM).child(p.name.clone())))
                            .when(!p.email.is_empty(), |d| d.child(div().text_color(t.ink_2).child(p.email.clone())))
                    })))
            });
            let panel = div()
                .id("recipients-details")
                .occlude()
                .w(px(320.))
                .max_h(px(352.))
                .overflow_y_scroll()
                .rounded(px(12.))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.surface_elevated)
                .shadow(shadows(&t.modal_shadow))
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .text_size(px(12.))
                .line_height(px(12. * 1.45))
                .on_mouse_down(MouseButton::Left, keep_press)
                .on_mouse_down_out(cx.listener(move |app, e: &gpui::MouseDownEvent, _, cx| {
                    app.reader.recipients = None;
                    app.reader.recipients_closed = Some((closing.clone(), e.position));
                    cx.notify();
                }))
                .children(rows);
            // `align="start" sideOffset={5} collisionPadding={12}`, below the 20px button.
            div().absolute().top(px(25.)).left_0().child(deferred(anchored().snap_to_window_with_margin(px(12.)).child(panel)).with_priority(2))
        });
        Some(div().mt(px(2.)).relative().flex().child(button).children(details))
    }

    /// SecurityCard (app/security.rs) for a message of the conversation: open in the flat
    /// layout, in 逐封处理 and on an expanded card (`expanded={isFlat || expanded}`).
    pub(super) fn security_line(&self, card: &Card, cx: &mut Context<Self>) -> AnyElement {
        let flat = self.reader.thread.as_ref().is_some_and(|v| v.flat());
        self.security_card(&card.msg, self.flow.active || flat || card.expanded, &card.trackers, cx)
    }

    /// The parts of an expanded message (`space-y-3`): its one-time code, its attachments, then
    /// its body with the quoted-history toggle, or why the body isn't there.
    fn body_blocks(&self, card: &Card, ix: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.theme();
        let mut blocks: Vec<AnyElement> = Vec::new();
        if let Some(code) = card.msg.otp_code.clone() {
            blocks.push(self.code_bar(card, code, cx).mb(px(12.)).into_any_element());
        }
        if card.body.is_some() && card.blocked_images > 0 {
            blocks.push(self.blocked_images_notice(card.blocked_images, ix, cx).mb(px(12.)).into_any_element());
        }
        if let Some(list) = self.attachment_list(card, cx) {
            blocks.push(list.mb(px(12.)).into_any_element());
        }
        let frame = match (&card.body, &card.caches, &card.focus) {
            (Some(body), Some(caches), Some(focus)) => {
                let element = Smoothed(MailBody { state: body.clone(), caches: caches.clone() }.into_any_element()).into_any_element();
                div().child(self.reader_body(focus, body, ix, element, cx)).children(self.quote_toggle(body, ix, cx)).into_any_element()
            }
            // Being made on the background thread: nothing yet, as a frame still loading.
            _ if card.building && card.error.is_none() => div().into_any_element(),
            _ => div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(t.ink_3)
                .child(card.error.clone().unwrap_or_else(|| self.lang.t("正在加载邮件正文…")))
                .into_any_element(),
        };
        blocks.push(frame);
        blocks
    }

    /// The notice above a body whose remote pictures are blocked (`flex flex-wrap items-center
    /// gap-2 rounded-lg bg-wash px-3 py-2 text-xs`): 已屏蔽 N 张远程图片 and the button that
    /// shows this mail's pictures.
    fn blocked_images_notice(&self, count: usize, ix: usize, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .bg(t.wash)
            .px(px(12.))
            .py(px(8.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(t.ink)
            .child(icon("image-off", 14., t.amber))
            .child(div().child(lang.tf("已屏蔽 {0} 张远程图片", &[&count.to_string()])))
            .child(
                div()
                    .id(("show-images", ix))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_text)
                    .underline()
                    // Underlined around the descenders, as WebKit draws the app's link.
                    .child(waftmail_mail_view::skip_ink_text(lang.t("显示这封邮件的图片")))
                    .on_mouse_down(MouseButton::Left, keep_press)
                    .on_click(cx.listener(move |app, _, _, cx| app.show_card_images(ix, cx))),
            )
    }

    /// The one-time code above the body, with 复制.
    fn code_bar(&self, card: &Card, code: String, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let copied = self.reader.copied_code.as_deref() == Some(card.msg.id.as_str());
        let soft = t.accent_soft;
        let id = card.msg.id.clone();
        let copy_code = code.clone();
        div().flex().child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.border)
                .bg(t.wash)
                .px(px(12.))
                .py(px(6.))
                .child(icon("key-round", 14., t.accent))
                .child(div().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_2).child(lang.t("验证码")))
                .child(
                    div()
                        .font_family(MONO)
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::BOLD)
                        .letter_spacing(px(1.4))
                        .text_color(t.ink)
                        .child(code),
                )
                .child(
                    div()
                        .id("copy-code")
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .px(px(6.))
                        .py(px(2.))
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.accent_text)
                        .hover(move |s| s.bg(soft))
                        .child(self.copy_label(&card.msg.id, copied))
                        .on_click(cx.listener(move |app, _, window, cx| app.copy_code(id.clone(), copy_code.clone(), window, cx))),
                ),
        )
    }

    /// 复制 / ✓ 已复制 in the code bar, swapped as `AnimatePresence mode="wait"` swaps them: the
    /// one shown leaves (复制 shrinking to 0.85 and fading on `TRANSITION_FAST`, 已复制 to 0.6
    /// on `SPRING_TACTILE`), then the other comes in the same way. The swap is drawn scaled
    /// over an unscaled, invisible copy that keeps the button's size, as a CSS transform does.
    fn copy_label(&self, id: &str, copied: bool) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let (copy, done) = (lang.t("复制"), lang.t("已复制"));
        let label = move |ok: bool, scale: f32, opacity: f32| {
            let color = if ok { t.green } else { t.accent_text };
            div()
                .flex()
                .items_center()
                .gap(px(4. * scale))
                .text_size(px(11. * scale))
                .line_height(px(16.5 * scale))
                .text_color(color)
                .opacity(opacity)
                .child(icon(if ok { "check" } else { "copy" }, 12. * scale, color))
                .child(if ok { done.clone() } else { copy.clone() })
        };
        let Some((_, swap)) = self.reader.code_swap.as_ref().filter(|(swap_id, _)| swap_id == id) else {
            return label(copied, 1., 1.).into_any_element();
        };
        let swap = *swap;
        let now = Instant::now();
        let Some(span) = swap.span(now) else { return label(swap.at(now).0, 1., 1.).into_any_element() };
        div()
            .with_animation(
                SharedString::from(format!("copy-swap-{id}-{}", swap.generation)),
                Animation::new(span + FRAME),
                move |d, _| {
                    let (ok, scale, opacity) = swap.at(Instant::now());
                    d.relative().child(label(ok, 1., 0.)).child(
                        div().absolute().inset_0().flex().items_center().justify_center().child(label(ok, scale, opacity)),
                    )
                },
            )
            .into_any_element()
    }

    /// `AttachmentList`: the count, total size and 全部保存 when there are several, then a card
    /// per file with its save button on hover.
    fn attachment_list(&self, card: &Card, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.theme();
        let lang = self.lang;
        let files: Vec<&AttachmentInfo> = card.msg.attachments.iter().filter(|a| !a.is_inline).collect();
        if files.is_empty() {
            return None;
        }
        let total: i64 = files.iter().map(|a| a.size).sum();
        let (soft, wash, strong) = (t.accent_soft, t.wash, t.wash_strong);
        // What the list is opening or saving (`busy`, app/reader/attachments.rs).
        use super::reader::export::FileAction;
        let any_busy = files.iter().any(|a| self.attachment_busy(&a.id));
        let all: Vec<AttachmentInfo> = files.iter().map(|a| (*a).clone()).collect();
        let header = (files.len() > 1).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .text_color(t.ink_3)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(icon("paperclip", 12., t.ink_3))
                        .child(format!("{} · {}", lang.tf("{0} 个附件", &[&files.len().to_string()]), format_bytes(total))),
                )
                .child(
                    div()
                        .id("save-all")
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded(px(6.))
                        .px(px(6.))
                        .py(px(2.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.accent_text)
                        .when(!any_busy, |d| d.hover(move |s| s.bg(soft)))
                        .when(any_busy, |d| d.opacity(0.5))
                        .child(icon("download", 12., t.accent_text))
                        .child(lang.t("全部保存"))
                        .when(!any_busy, |d| {
                            d.on_click(cx.listener(move |app, _, window, cx| {
                                let action = FileAction::SaveAttachments { attachments: all.clone(), from_preview: false };
                                app.run_menu_action(MenuAction::ReaderFile(action), window, cx)
                            }))
                        }),
                )
        });
        let cards = files.iter().enumerate().map(|(i, a)| {
            let own = SharedString::from(format!("attachment-{}-{i}", card.msg.id));
            let working = self.attachment_busy(&a.id);
            let (open_att, save_att) = ((*a).clone(), (*a).clone());
            div()
                .id(("attachment", i))
                .group(own.clone())
                .relative()
                .w(px(232.))
                .max_w_full()
                .child(
                    div()
                        .id("open")
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.list_bg)
                        // `disabled:pointer-events-none` while it works.
                        .when(!working, |d| d.hover(move |s| s.bg(wash)))
                        .py(px(8.))
                        .pl(px(12.))
                        .pr(px(40.))
                        .child(
                            div()
                                .flex_none()
                                .w(px(32.))
                                .h(px(36.))
                                .rounded(px(8.))
                                .bg(t.accent_soft)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if working {
                                    super::mail::controls::spinner(format!("attachment-busy-{}", a.id), 16., t.accent_text)
                                } else {
                                    icon("paperclip", 16., t.accent_text).into_any_element()
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.ink)
                                        .truncate()
                                        .child(middle_ellipsize_filename(&a.filename, 28)),
                                )
                                .child(div().text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(format_bytes(a.size))),
                        )
                        .when(!working, |d| {
                            d.on_click(cx.listener(move |app, _, window, cx| {
                                let action = FileAction::OpenAttachment { attachment: open_att.clone(), confirmed: false, from_preview: false };
                                app.run_menu_action(MenuAction::ReaderFile(action), window, cx)
                            }))
                        }),
                )
                .child(
                    // `absolute right-2 top-1/2 -translate-y-1/2 size-7`, on the 54px card.
                    div()
                        .id("save")
                        .absolute()
                        .right(px(8.))
                        .top(px(13.))
                        .size(px(28.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.)
                        .group_hover(own, |s| s.opacity(1.))
                        .hover(move |s| s.bg(strong))
                        .child(icon("download", 14., t.ink_2))
                        // `disabled:hidden` while the card works.
                        .when(working, |d| d.hidden())
                        .when(!working, |d| {
                            d.on_click(cx.listener(move |app, _, window, cx| {
                                let action = FileAction::SaveAttachments { attachments: vec![save_att.clone()], from_preview: false };
                                app.run_menu_action(MenuAction::ReaderFile(action), window, cx)
                            }))
                        }),
                )
        });
        Some(
            div()
                .pt(px(8.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(header)
                .child(div().flex().flex_wrap().gap(px(8.)).children(cards)),
        )
    }

    /// `--demo thread…` for screenshots and checks, on the conversation given with `--select`:
    /// `thread-expand:<i>` (a click on card i's header, as "thread-middle" does with the 4th),
    /// `thread-collapse` (the newest folded), `thread-focus:<i>` (opened from a search result at
    /// message i), `thread-memory:<n>` (the newest folded and expanded n times, 300ms apart,
    /// printing "thread-memory start" and "thread-memory done" to stderr for a footprint), and
    /// `thread-reply:<i>` (回复 on card i), `thread-recipients:<i>` (card i's recipients open),
    /// `thread-body-cache-e2e:<n>[:<mode>]` (thread_reader/body_cache_e2e.rs).
    pub(super) fn thread_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, arg) = demo.split_once(':').unwrap_or((demo, ""));
        let arg: Option<usize> = arg.parse().ok();
        let count = self.reader.thread.as_ref().map_or(0, |v| v.cards.len());
        match name {
            "thread-expand" => self.toggle_card(arg.unwrap_or(3), window, cx),
            "thread-open-timing" => self.open_timing(arg, window, cx),
            "thread-body-cache-e2e" => self.body_cache_e2e(demo, window, cx),
            "thread-collapse" => self.toggle_card(count.saturating_sub(1), window, cx),
            "thread-focus" => {
                let id = self.reader.thread.as_ref().and_then(|v| v.cards.get(arg.unwrap_or(2))).map(|c| c.msg.id.clone());
                if let Some(thread) = self.selected.clone() {
                    self.open_thread_at(&thread, id);
                }
            }
            "thread-reply" => self.reply_from_card(arg.unwrap_or(count.saturating_sub(1)), ReplyMode::Reply, window, cx),
            // Card i expanded, with its recipients' details open.
            "thread-recipients" => {
                let ix = arg.unwrap_or(3);
                if !self.reader.thread.as_ref().and_then(|v| v.cards.get(ix)).is_some_and(|c| c.expanded) {
                    self.toggle_card(ix, window, cx);
                }
                if let Some(id) = self.reader.thread.as_ref().and_then(|v| v.cards.get(ix)).map(|c| c.msg.id.clone()) {
                    self.toggle_recipients(id, gpui::Point::default(), window, cx);
                }
            }
            // Card i expanded too, every body's text selected, then each focused in turn: what
            // ⌘C would copy and what the keyboard's text menu opens on.
            "thread-select" => {
                let ix = arg.unwrap_or(3);
                if !self.reader.thread.as_ref().and_then(|v| v.cards.get(ix)).is_some_and(|c| c.expanded) {
                    self.toggle_card(ix, window, cx);
                }
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(1500)).await;
                    let _ = this.update_in(cx, |app, window, cx| {
                        app.prepare_reader(cx);
                        let shown: Vec<(usize, FocusHandle, Rc<RefCell<MailBodyState>>)> = app
                            .reader
                            .thread
                            .iter()
                            .flat_map(|v| v.cards.iter().enumerate())
                            .filter_map(|(i, c)| Some((i, c.focus.clone()?, c.body.clone()?)))
                            .collect();
                        for (_, _, body) in &shown {
                            body.borrow_mut().doc.select_all();
                        }
                        for (i, focus, _) in &shown {
                            window.focus(focus, cx);
                            let copied = app.selected_body_text(window).unwrap_or_default();
                            let menu = app.open_text_menu(None, true, window, cx);
                            let menu_text = app.reader.text_menu.as_ref().map(|m| m.text().to_owned()).unwrap_or_default();
                            eprintln!(
                                "[thread-select] card {i} focused: copies {:?}; text menu {menu}: {:?}",
                                copied.split_whitespace().collect::<Vec<_>>().join(" "),
                                menu_text.split_whitespace().collect::<Vec<_>>().join(" ")
                            );
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            // Card i folded, opened, folded and opened again 300ms apart, 8s after start ("thread-fold
            // start" on stderr 4s before): frames of the body's fade.
            "thread-fold" => {
                let ix = arg.unwrap_or(1);
                cx.spawn_in(window, async move |this, cx| {
                    let executor = cx.background_executor().clone();
                    executor.timer(Duration::from_millis(4000)).await;
                    eprintln!("thread-fold start");
                    executor.timer(Duration::from_millis(4000)).await;
                    for _ in 0..4 {
                        let _ = this.update_in(cx, |app, window, cx| app.toggle_card(ix, window, cx));
                        executor.timer(Duration::from_millis(300)).await;
                    }
                })
                .detach();
            }
            "thread-memory" => {
                let times = arg.unwrap_or(50);
                let last = count.saturating_sub(1);
                cx.spawn_in(window, async move |this, cx| {
                    let executor = cx.background_executor().clone();
                    let pause = |ms| executor.timer(std::time::Duration::from_millis(ms));
                    pause(4000).await;
                    eprintln!("thread-memory start");
                    pause(4000).await;
                    for _ in 0..times * 2 {
                        let _ = this.update_in(cx, |app, window, cx| app.toggle_card(last, window, cx));
                        // Past the body's 200 ms fade-out, so each fold drops it.
                        pause(300).await;
                    }
                    pause(2000).await;
                    eprintln!("thread-memory done");
                })
                .detach();
            }
            // Memory checks (measured from outside with `footprint`): the last card's body made
            // again `n` times from a new mail, each with six pictures from the picture server
            // at WAFT_PROBE_IMAGES (crates/remote-images/examples/fixture_server.rs), shown with
            // 显示这封邮件的图片; or with the web font in the file WAFT_PROBE_FONT. The card is
            // folded at the end, which drops its body. With WAFT_PROBE_MAILS=<m> the pictures
            // are those of mail `i % m`, so switching comes back to mails already seen; the
            // text in WAFT_PROBE_QUERY is added to every picture's address (the picture
            // server's caching headers, e.g. `cache=max-age%3D3600`).
            "thread-images-memory" | "thread-font-memory" => {
                let times = arg.unwrap_or(50);
                let mails = std::env::var("WAFT_PROBE_MAILS").ok().and_then(|m| m.parse::<usize>().ok()).filter(|&m| m > 0);
                let query = std::env::var("WAFT_PROBE_QUERY").map(|q| format!("?{q}")).unwrap_or_default();
                let last = count.saturating_sub(1);
                let images = name == "thread-images-memory";
                let source = std::env::var(if images { "WAFT_PROBE_IMAGES" } else { "WAFT_PROBE_FONT" }).unwrap_or_default();
                let font = (!images).then(|| std::fs::read(&source).map(|b| base64_encode(&b))).transpose();
                let Ok(font) = font else {
                    eprintln!("{name}: WAFT_PROBE_FONT is not a readable file");
                    return;
                };
                let mail = move |i: usize| match &font {
                    None => {
                        let i = mails.map_or(i, |m| i % m);
                        let sizes = [(600, 400), (480, 320), (320, 240), (800, 200), (200, 200), (640, 480)];
                        let pictures: String = sizes
                            .iter()
                            .enumerate()
                            .map(|(k, (w, h))| format!(r#"<p><img src="{source}/png/{w}x{h}/m{i}-{k}{query}" alt=""></p>"#))
                            .collect();
                        format!("<div><p>Picture mail {i}</p>{pictures}</div>")
                    }
                    Some(font) => format!(
                        r#"<div><style>@font-face{{font-family:"Probe Face";src:url(data:font/ttf;base64,{font})}}</style><p style="font-family:'Probe Face';font-size:20px">Web font mail {i}: The quick brown fox jumps over the lazy dog 0123456789.</p></div>"#
                    ),
                };
                let settle = if images { 600 } else { 150 };
                let name = name.to_owned();
                cx.spawn_in(window, async move |this, cx| {
                    let executor = cx.background_executor().clone();
                    let pause = |ms| executor.timer(std::time::Duration::from_millis(ms));
                    pause(4000).await;
                    eprintln!("{name} start");
                    pause(4000).await;
                    for i in 0..times {
                        let html = mail(i);
                        let _ = this.update_in(cx, |app, _, cx| {
                            let Some(mut view) = app.reader.thread.take() else { return };
                            if let Some(card) = view.cards.get_mut(last) {
                                card.images_allowed_for = Some(card.image_version());
                                card.html = Some(html);
                                app.rebuild_card_body(card);
                            }
                            app.reader.thread = Some(view);
                            cx.notify();
                        });
                        pause(settle).await;
                        if (i + 1) % 10 == 0 {
                            eprintln!("{name} {}", i + 1);
                        }
                    }
                    pause(2000).await;
                    eprintln!("{name} shown");
                    pause(6000).await;
                    let _ = this.update_in(cx, |app, window, cx| app.toggle_card(last, window, cx));
                    pause(2000).await;
                    eprintln!("{name} done");
                })
                .detach();
            }
            _ => {}
        }
        cx.notify();
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use waftmail_core::models::SecurityAnalysis;

    fn message(to: &[(&str, &str)], cc: &[(&str, &str)]) -> MessageDetail {
        let people = |list: &[(&str, &str)]| list.iter().map(|(n, e)| Participant { name: n.to_string(), email: e.to_string() }).collect();
        MessageDetail {
            id: "m".into(),
            thread_id: "t".into(),
            account_id: "a".into(),
            remote_uid: None,
            rfc_message_id: String::new(),
            subject: String::new(),
            snippet: String::new(),
            from: Participant { name: "Priya".into(), email: "priya@example.test".into() },
            reply_to: None,
            security_analysis: None,
            to: people(to),
            cc: people(cc),
            bcc: Vec::new(),
            date: 0,
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_sent: false,
            is_draft: false,
            is_spam: false,
            body_version: None,
            html_body: String::new(),
            text_body: String::new(),
            tracker_count: 0,
            tracker_vendors: Vec::new(),
            otp_code: None,
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            attachments: Vec::new(),
            local_state: None,
        }
    }

    #[test]
    fn the_newest_or_the_searched_message_is_expanded() {
        assert_eq!(default_expanded(&["a", "b", "c"], None), [false, false, true]);
        assert_eq!(default_expanded(&["a", "b", "c"], Some("b")), [false, true, false]);
        assert_eq!(default_expanded(&["a"], None), [true]);
        assert!(default_expanded(&[], None).is_empty());
    }

    // middleEllipsizeFilename and formatBytes, as src/lib/emailSanitizer.ts gives them.
    #[test]
    fn file_names_and_sizes_read_as_in_the_app() {
        assert_eq!(middle_ellipsize_filename("migration-timeline.xlsx", 28), "migration-timeline.xlsx");
        assert_eq!(middle_ellipsize_filename("eu-cluster-rollback-plan-final-v3-reviewed.pdf", 28), "eu-cluster-rol…eviewed.pdf");
        assert_eq!(middle_ellipsize_filename("a-very-long-file-name-without-any-extension-at-all", 28), "a-very-long-file-…ion-at-all");
        assert_eq!(middle_ellipsize_filename("archive.backup-2026-12-01-full", 28), "archive.backup-20…12-01-full");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(182_340), "178.1 KB");
        assert_eq!(format_bytes(182_340 + 48_212), "225.1 KB");
        assert_eq!(format_bytes(1280), "1.3 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024 + 1), "5.0 MB");
    }

    #[test]
    fn recipients_read_as_message_recipients_shows_them() {
        let lang = Lang::ZhCn;
        let msg = message(&[("Priya Raman", "priya@x.test")], &[("Jonas", "jonas@x.test"), ("", "mei@x.test")]);
        let groups = recipient_groups(lang, &msg);
        assert_eq!(recipient_summary(&groups), Some(("收件人 Priya Raman".into(), None, vec!["· 抄送 2".into()])));
        let msg = message(&[("", "a@x.test"), ("B", "b@x.test")], &[]);
        let groups = recipient_groups(lang, &msg);
        assert_eq!(recipient_summary(&groups), Some(("收件人 a@x.test".into(), Some("+1".into()), vec![])));
        let msg = message(&[], &[("C", "c@x.test")]);
        assert_eq!(recipient_summary(&recipient_groups(lang, &msg)).map(|s| s.0), Some("抄送 C".into()));
        assert_eq!(recipient_summary(&recipient_groups(lang, &message(&[], &[]))), None);
    }

    fn verdict(risk: &str) -> SecurityAnalysis {
        serde_json::from_value(serde_json::json!({
            "messageId": "m", "riskLevel": risk, "score": 0, "summary": "", "senderVerdict": "",
            "domainVerdict": "", "recommendation": "", "findings": [],
            "domainHealth": { "domain": "x.test", "punycode": null, "hasMx": null, "hasSpf": null,
                "dmarcPolicy": null, "dmarcFound": null, "checkedLive": false },
            "analyzedAt": 0
        }))
        .unwrap()
    }

    // useDefaultRemoteImages: off by 阻止远程图片, spam, a dangerous or unchecked mail.
    #[test]
    fn remote_pictures_load_by_default_only_for_checked_mail() {
        let mut msg = message(&[], &[]);
        assert!(!remote_images_by_default(&msg, false), "not checked yet");
        for (risk, allowed) in [("safe", true), ("caution", true), ("danger", false), ("unknown", false)] {
            msg.security_analysis = Some(verdict(risk));
            assert_eq!(remote_images_by_default(&msg, false), allowed, "{risk}");
            assert!(!remote_images_by_default(&msg, true), "{risk} with 阻止远程图片");
        }
        msg.security_analysis = Some(verdict("safe"));
        msg.is_spam = true;
        assert!(!remote_images_by_default(&msg, false), "spam");
    }

    // 显示这封邮件的图片 allows the body version it was pressed for (`imagesAllowedFor`), and
    // allows it whatever the setting or the verdict says.
    #[test]
    fn showing_a_mails_pictures_allows_that_version_of_it() {
        let mut msg = message(&[], &[]);
        msg.security_analysis = Some(verdict("danger"));
        assert!(!card_allows_remote_images(&msg, None, true));
        assert!(card_allows_remote_images(&msg, Some(0), true), "bodyVersion ?? 0");
        msg.body_version = Some(3);
        assert!(!card_allows_remote_images(&msg, Some(0), false), "a newer body is blocked again");
        assert!(card_allows_remote_images(&msg, Some(3), true));
        msg.security_analysis = Some(verdict("safe"));
        assert!(card_allows_remote_images(&msg, None, false));
        assert!(!card_allows_remote_images(&msg, None, true));
    }

    #[test]
    fn unsubscribe_needs_a_web_or_mail_address() {
        let mut msg = message(&[], &[]);
        assert!(!offers_unsubscribe(&msg));
        msg.list_unsubscribe = Some("<HTTPS://news.example/u?x=1>".into());
        assert!(offers_unsubscribe(&msg));
        msg.list_unsubscribe = Some("<http://news.example/u>".into());
        assert!(!offers_unsubscribe(&msg));
        msg.list_unsubscribe = Some("<mailto:u@news.example>".into());
        assert!(offers_unsubscribe(&msg));
        msg.is_draft = true;
        assert!(!offers_unsubscribe(&msg));
    }

    // The code bar's button, as AnimatePresence mode="wait" swaps its labels: 复制 leaves
    // (scale 0.85, opacity 0, TRANSITION_FAST), then 已复制 comes in (scale 0.6 → 1, opacity
    // 0 → 1, SPRING_TACTILE); cleared 1.4 s later, 已复制 leaves on the spring and 复制 comes
    // back on TRANSITION_FAST. Spring values from motion's own `spring` (see motion.rs).
    #[test]
    fn the_copy_label_swaps_as_animate_presence_does() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut swap = CodeSwap::copied(t0, 0);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
        // 复制 leaving: halfway through 140 ms on EASE_APPLE (0.96138 at x = 0.5).
        let (ok, scale, opacity) = swap.at(ms(70));
        assert!(!ok && near(scale, 1. - 0.15 * 0.96138) && near(opacity, 1. - 0.96138), "{scale} {opacity}");
        // 已复制 coming in, 50 and 100 ms after 复制 has left.
        let (ok, scale, opacity) = swap.at(ms(140 + 50));
        assert!(ok && near(scale, 0.7767) && near(opacity, 0.4418), "{scale} {opacity}");
        let (ok, scale, _) = swap.at(ms(140 + 100));
        assert!(ok && near(scale, 0.9798), "{scale}");
        // At rest when motion's springs are (447 and 459 ms), and nothing moves until cleared.
        assert_eq!(swap.at(ms(140 + 459)), (true, 1., 1.));
        assert_eq!(swap.remaining(ms(140 + 459)), None);
        // Cleared at 1.4 s: 已复制 leaves on the spring (opacity 1 → 0 at 50 ms is 0.5582) ...
        swap.clear(ms(1540));
        let (ok, _, opacity) = swap.at(ms(1540 + 50));
        assert!(ok && near(opacity, 0.5582), "{opacity}");
        // ... and once it is at rest (459 ms), 复制 comes back over 140 ms.
        let (ok, scale, opacity) = swap.at(ms(1540 + 459 + 70));
        assert!(!ok && near(scale, 0.85 + 0.15 * 0.96138) && near(opacity, 0.96138), "{scale} {opacity}");
        assert_eq!(swap.remaining(ms(1540 + 459 + 140)), None);
    }
}
