//! The first run (`src/lib/firstRun.ts`, `src/components/FirstRunTour.tsx`): the welcome scene
//! (app/intro.rs), then 添加邮箱账号, then the guided tour over the mailbox, each shown once.
//!
//! - The phase is remembered in the database (`ui.firstRun.intro` and `ui.firstRun.tour`, where
//!   the app keeps `waftmail.firstRun.*` in its WebView storage). Without a database (sample
//!   mode) nothing could be remembered, so nothing is shown, as the app does without storage.
//!   A demo run (`--demo`) and the seeded sample mailbox skip it too, unless the demo is one of
//!   the first run's own (`first-run…`, `tour…`).
//! - The tour starts once the welcome is over, no dialog is open and a mailbox is on screen
//!   (`shouldStartTour`), and again from ⌘K 新手引导.
//! - Six steps, each about a part of the window (`data-tour` anchors: the sidebar, the list,
//!   the reader, the 逐封处理 button, the keyboard, 添加邮箱): the window dims everywhere but
//!   that part, the hole moving on SPRING_GENTLE; a card beside it says what it is.
//!   Escape skips, ← and → step, Tab moves between the card's buttons, Enter presses the
//!   focused one. The mailbox behind takes no keys while it shows.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, AnyElement, App, Bounds, Context, Div, FontWeight, KeyDownEvent, MouseButton, Pixels, Rgba,
    SharedString, Window,
};

use super::{MenuAction, WaftApp};
use crate::i18n::Lang;

// `--demo first-run-e2e` and `first-run-check`, driven by tests/first_run_e2e.rs.
mod e2e;
use crate::motion::{Spring, EASE_APPLE, SPRING_GENTLE};
use crate::theme::{shadows, Theme};

const CARD_WIDTH: f32 = 336.;
const GAP: f32 = 16.;
const MARGIN: f32 = 14.;
pub const STEP_COUNT: usize = 6;
/// The overlay's fade (`duration: 0.24, ease: EASE_APPLE`).
const OVERLAY_FADE: Duration = Duration::from_millis(240);
/// A card comes in over 0.22s and goes in 0.1s (`AnimatePresence mode="wait"`).
const CARD_IN: Duration = Duration::from_millis(220);
const CARD_OUT: Duration = Duration::from_millis(100);
const INTRO_KEY: &str = "firstRun.intro";
const TOUR_KEY: &str = "firstRun.tour";

/// `FirstRunPhase`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Intro,
    Waiting,
    Tour,
    Done,
}

/// What the palette and the welcome scene ask of the first run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TourAction {
    /// ⌘K 新手引导 (`replayTour`).
    Replay,
}

/// Where a part of the window was drawn last, by its `data-tour` name.
pub type Anchors = Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>;

pub struct TourState {
    pub phase: Phase,
    /// The welcome just ended; the window adds a mailbox next if there is none.
    pub ask_for_account: bool,
    index: usize,
    /// The step whose card is leaving, and since when.
    leaving: Option<(usize, Instant)>,
    /// When the current card came (after the one before it left).
    card_since: Instant,
    /// When the overlay came, and when it began to go.
    shown_since: Instant,
    closing: Option<Instant>,
    /// The hole: x, y, width, height, each on SPRING_GENTLE; `None` before the first frame.
    hole: Option<[Spring; 4]>,
    hole_target: [f32; 4],
    /// Whether the step has a part of the window to point at (the ring fades with it).
    ring: Option<(bool, Instant)>,
    /// The card's measured height per step.
    card_height: Rc<Cell<f32>>,
    pub anchors: Anchors,
    /// Which of the card's buttons has the focus (from the left), and whether to draw its ring.
    focus: usize,
    focus_visible: bool,
}

impl TourState {
    /// The phase as this data directory remembers it (`initialPhase`).
    pub fn new(core: Option<&waftmail_core::Core>, demo: Option<&str>, sample_mailbox: bool) -> Self {
        // The first run's end-to-end runs (tests/first_run_e2e.rs) start where the directory
        // says; its other demos start it themselves (app/intro.rs `first_run_demo`).
        let remembered = demo.is_some_and(|d| d.starts_with("first-run-e2e") || d == "first-run-check");
        let phase = match core {
            None => Phase::Done,
            Some(_) if !remembered && (demo.is_some() || sample_mailbox) => Phase::Done,
            Some(core) => match (core.ui_value(INTRO_KEY), core.ui_value(TOUR_KEY)) {
                // A clean installation already contains welcome mail. Only the
                // creator of that database can distinguish it from a migrated one.
                (Ok(None), Ok(None)) if core.ui_value("firstRun.freshDesktop").ok().flatten().as_deref() == Some("1")
                    && core.list_accounts().is_ok_and(|accounts| accounts.len() == 1 && accounts[0].id == "demo-waftmail") =>
                {
                    Phase::Intro
                }
                // Mail is here already but nothing says the first run was seen: someone coming
                // from the desktop app, whose memory of it stayed in the WebView where it
                // couldn't be brought over (src/web_storage.rs). They have been through it.
                (Ok(None), Ok(None)) if core.list_accounts().is_ok_and(|accounts| !accounts.is_empty()) => {
                    core.save_ui_value(INTRO_KEY, "1");
                    core.save_ui_value(TOUR_KEY, "1");
                    Phase::Done
                }
                (Ok(intro), Ok(tour)) => initial_phase(intro.is_some(), tour.is_some()),
                // Nothing can be remembered: leave it out rather than show it every time.
                _ => Phase::Done,
            },
        };
        if phase == Phase::Intro {
            // Windows and Linux set the scene's words in the system's fonts: read their list
            // while the window opens.
            std::thread::spawn(waftmail_launch_intro::warm_up);
        }
        let now = Instant::now();
        TourState {
            phase,
            ask_for_account: false,
            index: 0,
            leaving: None,
            card_since: now,
            shown_since: now,
            closing: None,
            hole: None,
            hole_target: [0.; 4],
            ring: None,
            card_height: Rc::new(Cell::new(0.)),
            anchors: Rc::new(RefCell::new(HashMap::new())),
            focus: 0,
            focus_visible: false,
        }
    }

    /// The tour's overlay is on screen (including while it fades out).
    pub fn showing(&self) -> bool {
        self.phase == Phase::Tour || self.closing.is_some()
    }
}

/// `initialPhase`: the welcome until it was seen, then the tour until it was.
pub fn initial_phase(intro_seen: bool, tour_seen: bool) -> Phase {
    match (intro_seen, tour_seen) {
        (false, _) => Phase::Intro,
        (true, false) => Phase::Waiting,
        (true, true) => Phase::Done,
    }
}

/// `shouldStartTour`.
pub fn should_start_tour(phase: Phase, ask_for_account: bool, account_count: usize, busy: bool) -> bool {
    phase == Phase::Waiting && !ask_for_account && account_count > 0 && !busy
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Side {
    Right,
    Left,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Align {
    Start,
    Center,
    End,
}

/// `TourStep`.
struct Step {
    id: &'static str,
    anchor: Option<&'static str>,
    side: Side,
    align: Align,
    reach: f32,
    title: &'static str,
    /// The text, with `{0}`, `{1}`… where key caps go, and the keys.
    body: &'static str,
    keys: &'static [&'static str],
}

/// `MOD`: ⌘ on the Mac, else `Ctrl `.
const MOD: &str = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl " };

fn steps() -> [Step; STEP_COUNT] {
    [
        Step {
            id: "sidebar",
            anchor: Some("sidebar"),
            side: Side::Right,
            align: Align::Start,
            reach: -6.,
            title: "邮箱和文件夹都在左边",
            body: "点最上面的名称可以切换邮箱，也可以选「全部邮箱」合在一起看。下面是收件箱、星标、草稿这些文件夹。",
            keys: &[],
        },
        Step {
            id: "list",
            anchor: Some("list"),
            side: Side::Right,
            align: Align::Start,
            reach: -6.,
            title: "邮件列在这里",
            body: "最新的邮件排在最上面。把鼠标移到一封邮件上，可以直接归档、标为已读或删除。",
            keys: &[],
        },
        Step {
            id: "reader",
            anchor: Some("reader"),
            side: Side::Left,
            align: Align::Start,
            reach: -6.,
            title: "在这里读信、回信",
            body: "顶部工具栏可以回复、归档、稍后处理。在设置里配好模型后，还能让 AI 起草回复、翻译外语邮件。遇到可疑邮件，正文上方会提醒你。",
            keys: &[],
        },
        Step {
            id: "flow",
            anchor: Some("flow"),
            side: Side::Right,
            align: Align::Start,
            reach: 5.,
            title: "「逐封处理」：一封一封清空收件箱",
            body: "每次只看一封。按 {0} 归档、{1} 稍后处理、{2} 回复，处理完自动换下一封。",
            keys: &["E", "L", "R"],
        },
        Step {
            id: "keys",
            anchor: None,
            side: Side::Right,
            align: Align::Center,
            reach: 0.,
            title: "用键盘会更快",
            body: "{0} 打开命令面板，可以搜索邮件、执行各种操作。{1} 写新邮件，{2} 打开设置。",
            keys: &["MOD+K", "C", "MOD+,"],
        },
        Step {
            id: "account",
            anchor: Some("add-account"),
            side: Side::Right,
            align: Align::End,
            reach: 5.,
            title: "最后一步：登录你的邮箱",
            body: "",
            keys: &[],
        },
    ]
}

fn key_label(key: &str) -> String {
    key.replace("MOD+", MOD)
}

/// A rectangle in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// `placeCard`: beside the part (on its side if there is room, else the other, else inside it
/// toward its far edge), at its top, middle or bottom, kept in the window.
fn place_card(target: Option<Rect>, side: Side, align: Align, card_height: f32, vw: f32, vh: f32) -> (f32, f32) {
    let clamp_x = |x: f32| MARGIN.max((vw - CARD_WIDTH - MARGIN).min(x));
    let clamp_y = |y: f32| 60f32.max((vh - card_height - MARGIN).min(y));
    let Some(target) = target else {
        return (clamp_x((vw - CARD_WIDTH) / 2.), clamp_y(vh * 0.4 - card_height / 2.));
    };
    let right = target.x + target.w + GAP;
    let left = target.x - CARD_WIDTH - GAP;
    let fits_right = right + CARD_WIDTH <= vw - MARGIN;
    let fits_left = left >= MARGIN;
    let x = if (side == Side::Right && fits_right) || (side == Side::Left && fits_left) {
        if side == Side::Right { right } else { left }
    } else if fits_right {
        right
    } else if fits_left {
        left
    } else {
        target.x + target.w - CARD_WIDTH - 24.
    };
    let y = match align {
        Align::Start => target.y + 64.,
        Align::Center => target.y + target.h / 2. - card_height / 2.,
        Align::End => target.y + target.h - card_height,
    };
    (clamp_x(x), clamp_y(y))
}

/// `EASE_APPLE` progress of `since` over `over`.
fn eased(since: Instant, over: Duration, now: Instant) -> f32 {
    let t = (now.saturating_duration_since(since).as_secs_f32() / over.as_secs_f32()).clamp(0., 1.);
    EASE_APPLE.at(t)
}

/// An empty layer over its parent that notes where the parent was drawn, under `name`.
pub fn anchor(anchors: &Anchors, name: &'static str) -> impl IntoElement {
    let anchors = anchors.clone();
    canvas(move |bounds, _, _: &mut App| {
        anchors.borrow_mut().insert(name, bounds);
    }, |_, _, _, _| {})
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The words of a sentence as pieces the line may break between, with a key cap for each
/// `{n}` mark (`withKeys`): each CJK character on its own (closing punctuation kept with the
/// character before it), Latin words with the space after them.
#[derive(Debug, PartialEq)]
enum Piece {
    Text(String),
    Key(String),
}

fn pieces(sentence: &str, keys: &[String]) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut rest = sentence;
    let push_text = |out: &mut Vec<Piece>, text: &str| {
        let mut word = String::new();
        for c in text.chars() {
            let cjk = is_cjk(c);
            let closing = "，。、；：！？）」』》〉".contains(c) || ",.;:!?)".contains(c);
            if closing {
                word.push(c);
                continue;
            }
            if cjk {
                if !word.is_empty() {
                    out.push(Piece::Text(std::mem::take(&mut word)));
                }
                word.push(c);
                continue;
            }
            // Latin: a word runs to its space. A space after a CJK character stays with it, as
            // the line breaks after a space, not before it ("按 " then the key cap).
            if c != ' ' && word.chars().last().is_some_and(|l| is_cjk(l) || "，。、；：！？）」』》〉".contains(l)) {
                out.push(Piece::Text(std::mem::take(&mut word)));
            }
            word.push(c);
            if c == ' ' {
                out.push(Piece::Text(std::mem::take(&mut word)));
            }
        }
        if !word.is_empty() {
            out.push(Piece::Text(word));
        }
    };
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}').map(|e| start + e) else { break };
        let Ok(n) = rest[start + 1..end].parse::<usize>() else {
            push_text(&mut out, &rest[..=end]);
            rest = &rest[end + 1..];
            continue;
        };
        push_text(&mut out, &rest[..start]);
        out.push(Piece::Key(keys.get(n).cloned().unwrap_or_default()));
        rest = &rest[end + 1..];
    }
    push_text(&mut out, rest);
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// `Key`: `mx-0.5 inline-flex h-[19px] min-w-[19px] rounded-[5px] border border-strong bg-wash
/// px-1 align-[1px] text-[11px] font-medium`.
fn key_cap(t: &Theme, label: String) -> Div {
    div()
        .mx(px(2.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(19.))
        .min_w(px(19.))
        .mt(px(0.5))
        .rounded(px(5.))
        .border_1()
        .border_color(t.border_strong)
        .bg(t.wash)
        .px(px(4.))
        .text_size(px(12.))
        .line_height(px(18.5455))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.ink)
        .child(label)
}

/// A paragraph of text with key caps on its lines, at `line` pixels a line.
fn with_keys(t: &Theme, sentence: &str, keys: &[String], line: f32) -> Div {
    let mut row = div().flex().flex_wrap().items_center();
    for piece in pieces(sentence, keys) {
        row = match piece {
            Piece::Text(text) => row.child(div().h(px(line)).whitespace_nowrap().child(text)),
            Piece::Key(key) => row.child(div().h(px(line)).flex().items_center().child(key_cap(t, key))),
        };
    }
    row
}

/// `PressButton size="md"`: 32px tall, 12px each side, 13px medium, rounded-lg.
#[derive(Clone, Copy, PartialEq)]
enum Press {
    Ghost,
    Subtle,
    Primary,
}

fn press(t: &'static Theme, id: &'static str, label: String, variant: Press, focused: bool) -> gpui::Stateful<Div> {
    let base = div()
        .id(id)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(if variant == Press::Primary { 14. } else { 12. }))
        .rounded(px(8.))
        .text_size(px(13.))
        .line_height(px(19.5))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
        // `focus-visible:outline-2 outline-offset-[-2px] outline-accent`.
        .when(focused, |d| {
            d.child(div().absolute().top_0().left_0().size_full().rounded(px(8.)).border_2().border_color(t.accent))
        });
    match variant {
        Press::Primary => {
            let lit = Rgba { r: (t.accent.r * 1.05).min(1.), g: (t.accent.g * 1.05).min(1.), b: (t.accent.b * 1.05).min(1.), a: 1. };
            base.bg(t.accent).text_color(gpui::white()).shadow(shadows(&t.shadow_sm)).hover(move |s| s.bg(lit))
        }
        Press::Ghost => {
            let (wash, ink) = (t.wash, t.ink);
            base.text_color(t.ink_2).hover(move |s| s.bg(wash).text_color(ink))
        }
        Press::Subtle => {
            let strong = t.wash_strong;
            base.border_1().border_color(t.border_subtle).bg(t.wash).text_color(t.ink).hover(move |s| s.bg(strong))
        }
    }
}

/// What a card says and does, for the step and the mailboxes there are.
struct Wording {
    title: String,
    body: (String, Vec<String>),
    primary: String,
    dismiss: Option<String>,
    /// The primary button: next step, close, or add a mailbox.
    primary_does: Primary,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Primary {
    Next,
    Close,
    AddAccount,
}

fn wording(step: &Step, last: bool, own_account: bool, sample: bool, lang: Lang) -> Wording {
    let keys: Vec<String> = step.keys.iter().map(|k| key_label(k)).collect();
    if last && own_account {
        return Wording {
            title: lang.t("可以开始了"),
            body: (lang.t("想再看一遍，按 {0} 搜索「新手引导」。"), vec![key_label("MOD+K")]),
            primary: lang.t("开始使用"),
            dismiss: None,
            primary_does: Primary::Close,
        };
    }
    if last {
        let body = if sample {
            "现在看到的是示例邮件。登录后，你自己的邮件会同步到这台电脑上。支持 Gmail、Outlook、iCloud、QQ、163 等邮箱。"
        } else {
            "登录后，你自己的邮件会同步到这台电脑上。支持 Gmail、Outlook、iCloud、QQ、163 等邮箱。"
        };
        return Wording {
            title: lang.t(step.title),
            body: (lang.t(body), Vec::new()),
            primary: lang.t("添加邮箱"),
            dismiss: Some(lang.t("稍后再说")),
            primary_does: Primary::AddAccount,
        };
    }
    Wording {
        title: lang.t(step.title),
        body: (lang.t(step.body), keys),
        primary: lang.t("下一步"),
        dismiss: Some(lang.t("跳过引导")),
        primary_does: Primary::Next,
    }
}

impl WaftApp {
    /// Someone's own mailbox is here, not only the sample one.
    pub(super) fn own_account(&self) -> bool {
        self.mailbox.accounts.iter().any(|a| a.provider != "demo")
    }

    /// The first run's part of each frame: the mailbox asked for after the welcome, and the
    /// tour started when nothing is in its way (`FirstRunTour`'s effects).
    pub(super) fn sync_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tour.ask_for_account {
            // Open the dialog before clearing the request, so the tour never starts under it.
            if !self.own_account() && !self.add_account_open() {
                self.open_add_account(window, cx);
            }
            self.tour.ask_for_account = false;
        }
        let busy = self.add_account_open() || self.settings.open;
        if should_start_tour(self.tour.phase, self.tour.ask_for_account, self.mailbox.accounts.len(), busy) {
            self.start_tour(window, cx);
        }
    }

    /// `startTour` / `replayTour`: from the first step, over the three-pane mailbox with nothing
    /// in the way.
    fn start_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let anchors = self.tour.anchors.clone();
        self.tour = TourState {
            phase: Phase::Tour,
            index: 0,
            card_since: now,
            shown_since: now,
            anchors,
            ..TourState::new(None, None, false)
        };
        if self.palette.is_some() {
            self.close_palette(window, cx);
        }
        if self.flow.active {
            self.leave_flow(false, None, cx);
        }
        cx.notify();
    }

    /// `--demo tour-<n>`: the tour at step `index`, its card at rest.
    pub(super) fn tour_demo_step(&mut self, index: usize) {
        let past = Instant::now() - Duration::from_secs(2);
        self.tour.index = index.min(STEP_COUNT - 1);
        self.tour.leaving = None;
        self.tour.card_since = past;
        self.tour.shown_since = past;
        self.tour.focus = usize::MAX;
    }

    pub(super) fn run_tour_action(&mut self, action: TourAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            TourAction::Replay => self.start_tour(window, cx),
        }
    }

    /// The welcome is over (`finishIntro`): remembered, and the window asks for a mailbox.
    pub(super) fn finish_intro(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = &self.mailbox.core {
            core.save_ui_value(INTRO_KEY, "1");
        }
        if self.tour.phase == Phase::Intro {
            self.tour.phase = Phase::Waiting;
            self.tour.ask_for_account = true;
        }
        cx.notify();
    }

    /// `finishTour`: remembered, and the overlay fades away.
    fn finish_tour(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = &self.mailbox.core {
            core.save_ui_value(TOUR_KEY, "1");
        }
        if self.tour.phase == Phase::Tour {
            self.tour.closing = Some(Instant::now());
        }
        self.tour.phase = Phase::Done;
        cx.notify();
    }

    fn tour_go(&mut self, index: usize, cx: &mut Context<Self>) {
        let index = index.min(STEP_COUNT - 1);
        if index == self.tour.index || self.tour.phase != Phase::Tour {
            return;
        }
        let now = Instant::now();
        self.tour.leaving = Some((self.tour.index, now));
        self.tour.card_since = now + CARD_OUT;
        self.tour.index = index;
        // The new card focuses its main button.
        self.tour.focus = usize::MAX;
        cx.notify();
    }

    fn tour_primary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let w = self.tour_wording();
        match w.primary_does {
            Primary::Next => self.tour_go(self.tour.index + 1, cx),
            Primary::Close => self.finish_tour(cx),
            Primary::AddAccount => {
                self.finish_tour(cx);
                self.open_add_account(window, cx);
            }
        }
    }

    fn tour_wording(&self) -> Wording {
        let steps = steps();
        let step = &steps[self.tour.index];
        let sample = self.mailbox.accounts.iter().any(|a| a.provider == "demo");
        wording(step, self.tour.index == STEP_COUNT - 1, self.own_account(), sample, self.lang)
    }

    /// The card's buttons from the left: 跳过引导 (or 稍后再说) if there is one, 上一步 after
    /// the first step, and the main one.
    fn tour_buttons(&self) -> Vec<&'static str> {
        let w = self.tour_wording();
        let mut buttons = Vec::new();
        if w.dismiss.is_some() {
            buttons.push("tour-dismiss");
        }
        if self.tour.index > 0 {
            buttons.push("tour-back");
        }
        buttons.push("tour-primary");
        buttons
    }

    fn press_tour_button(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match id {
            "tour-dismiss" => self.finish_tour(cx),
            "tour-back" => self.tour_go(self.tour.index.saturating_sub(1), cx),
            _ => self.tour_primary(window, cx),
        }
    }

    /// The tour's keys, before anything else sees them (its `keydown` listener in the capture
    /// phase): true when the key was the tour's.
    pub(super) fn tour_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tour.phase != Phase::Tour {
            return false;
        }
        let m = &e.keystroke.modifiers;
        if m.platform || m.control || m.alt {
            // ⌘Q and the like still reach the app; the mailbox's own shortcuts do not.
            return !(m.platform && e.keystroke.key == "q");
        }
        let buttons = self.tour_buttons();
        let focused = if self.tour.focus == usize::MAX { buttons.len() - 1 } else { self.tour.focus.min(buttons.len() - 1) };
        match e.keystroke.key.as_str() {
            "escape" => self.finish_tour(cx),
            "right" => self.tour_go(self.tour.index + 1, cx),
            "left" => self.tour_go(self.tour.index.saturating_sub(1), cx),
            "tab" => {
                let n = buttons.len();
                self.tour.focus = if m.shift { (focused + n - 1) % n } else { (focused + 1) % n };
                self.tour.focus_visible = true;
                cx.notify();
            }
            // The focused button is pressed (the main one has the focus when a card comes).
            "enter" | "space" => {
                let id = buttons[focused];
                self.press_tour_button(id, window, cx);
            }
            _ => {}
        }
        true
    }

    /// The tour over the window, while it shows.
    pub(super) fn render_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tour.showing() {
            return None;
        }
        let now = Instant::now();
        let t = self.theme();
        let vw = f32::from(window.viewport_size().width);
        let vh = f32::from(window.viewport_size().height);
        // The overlay's own fade in and out.
        let opacity = match self.tour.closing {
            Some(since) => {
                let p = eased(since, OVERLAY_FADE, now);
                if p >= 1. {
                    self.tour.closing = None;
                    return None;
                }
                1. - p
            }
            None => eased(self.tour.shown_since, OVERLAY_FADE, now),
        };
        let mut moving = opacity < 1. || self.tour.closing.is_some();

        // The reading pane says little while empty: a sample letter is opened for the reader
        // step (a newcomer's own mail is left alone).
        let steps = steps();
        let step = &steps[self.tour.index];
        if step.id == "reader" && self.selected.is_none() {
            if let Some(first) = self.visible_threads().first().map(|&i| self.mailbox.threads[i].clone()) {
                let demo = self.mailbox.accounts.iter().find(|a| a.id == first.account_id).is_some_and(|a| a.provider == "demo");
                if demo {
                    self.select_thread(&first.id);
                }
            }
        }

        // Where the step's part of the window is (`useAnchorBox`).
        let target = step.anchor.and_then(|name| self.tour_anchor_box(name, vh)).filter(|r| r.w > 8. && r.h > 8.);
        let hole = match target {
            Some(r) => [r.x - step.reach, r.y - step.reach, r.w + step.reach * 2., r.h + step.reach * 2.],
            None => [vw / 2., vh * 0.4, 0., 0.],
        };
        let springs = self.tour.hole.get_or_insert_with(|| hole.map(|v| Spring::at_rest(SPRING_GENTLE, v)));
        if self.tour.hole_target != hole {
            for (spring, v) in springs.iter_mut().zip(hole) {
                spring.retarget(v, now);
            }
            self.tour.hole_target = hole;
        }
        let mut at = [0f32; 4];
        for (i, spring) in springs.iter().enumerate() {
            let (v, _, done) = spring.sample(now);
            at[i] = v;
            moving |= !done;
        }
        let [hx, hy, hw, hh] = at;
        // The ring fades in and out with the target (`transition-opacity duration-200`).
        let has_target = target.is_some();
        let ring = match self.tour.ring {
            Some((had, since)) if had == has_target => {
                let p = (now.saturating_duration_since(since).as_secs_f32() / 0.2).clamp(0., 1.);
                moving |= p < 1.;
                if has_target { p } else { 1. - p }
            }
            Some(_) | None => {
                let first = self.tour.ring.is_none();
                self.tour.ring = Some((has_target, if first { now - Duration::from_secs(1) } else { now }));
                moving = true;
                if first { if has_target { 1. } else { 0. } } else if has_target { 0. } else { 1. }
            }
        };
        // Under Reduce Motion the CSS transition ends at once (index.css's rule).
        let ring = if crate::motion::reduced_motion() { has_target as u8 as f32 } else { ring };
        let dim = if t.dark { Rgba { r: 0., g: 0., b: 0., a: 0.56 } } else { Rgba { r: 10. / 255., g: 18. / 255., b: 44. / 255., a: 0.44 } };
        // `box-shadow: 0 0 0 200vmax dim` around a 12px-rounded hole: a frame that wide, its
        // inside edge rounded.
        const FAR: f32 = 10000.;
        let shade = div()
            .absolute()
            .left(px(hx - FAR))
            .top(px(hy - FAR))
            .w(px(hw + FAR * 2.))
            .h(px(hh + FAR * 2.))
            .border(px(FAR))
            .border_color(dim)
            .rounded(px(FAR + 12.));
        // The accent's soft glow around the hole (the ring's own box-shadow is replaced by it).
        let glow = div()
            .absolute()
            .left(px(hx - 5.))
            .top(px(hy - 5.))
            .w(px(hw + 10.))
            .h(px(hh + 10.))
            .border(px(5.))
            .border_color(t.accent_soft)
            .rounded(px(17.))
            .opacity(ring);

        // The card, or the one leaving.
        let mut card = None;
        if let Some((old, since)) = self.tour.leaving {
            let p = (now.saturating_duration_since(since).as_secs_f32() / CARD_OUT.as_secs_f32()).clamp(0., 1.);
            if p < 1. {
                moving = true;
                card = Some(self.tour_card(old, 1. - p, 0., vw, vh, window, cx));
            } else {
                self.tour.leaving = None;
            }
        }
        if card.is_none() {
            let p = eased(self.tour.card_since, CARD_IN, now);
            moving |= p < 1.;
            card = Some(self.tour_card(self.tour.index, p, 8. * (1. - p), vw, vh, window, cx));
        }
        if moving {
            window.request_animation_frame();
        }
        Some(
            div()
                .id("first-run-tour")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .opacity(opacity)
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|app, _, _, cx| {
                    // A click on the page moves no focus ring.
                    app.tour.focus_visible = false;
                    cx.notify();
                }))
                .child(shade)
                .child(glow)
                // The title bar still moves the window.
                .child(div().absolute().top_0().left_0().right_0().h(px(52.)).on_mouse_down(MouseButton::Left, super::flow::drag))
                .children(card)
                .into_any_element(),
        )
    }

    /// Where `name` is on screen: the panes as their sides meet, the buttons where drawn.
    fn tour_anchor_box(&self, name: &str, vh: f32) -> Option<Rect> {
        let anchors = self.tour.anchors.borrow();
        let rect = |b: &Bounds<Pixels>| Rect { x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) };
        let panes = anchors.get("panes").map(rect);
        let list_w = self.list_pane_width();
        match name {
            // The sidebar runs from the window's left edge to the panes; the list is the first
            // pane, the reader the rest.
            "sidebar" => panes.map(|p| Rect { x: 0., y: 0., w: p.x, h: vh }),
            "list" => panes.map(|p| Rect { x: p.x, y: p.y, w: list_w.min(p.w), h: p.h }),
            "reader" => panes.map(|p| Rect { x: p.x + list_w, y: p.y, w: (p.w - list_w).max(0.), h: p.h }),
            other => anchors.get(other).map(rect),
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn tour_card(&mut self, index: usize, opacity: f32, rise: f32, vw: f32, vh: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let steps = steps();
        let step = &steps[index];
        let saved_index = self.tour.index;
        self.tour.index = index;
        let w = self.tour_wording();
        let buttons = self.tour_buttons();
        self.tour.index = saved_index;
        let focused = if self.tour.focus == usize::MAX { buttons.len() - 1 } else { self.tour.focus.min(buttons.len() - 1) };
        let ring_on = |id: &str| self.tour.focus_visible && buttons.get(focused) == Some(&id);
        // Whole pixels, with the padding and border around the label (`equal_buttons`).
        let own_width = |label: &str, around: f32| px(crate::widgets::labels_width(window, &[label], 13., FontWeight::MEDIUM) + around);
        let target = step.anchor.and_then(|name| self.tour_anchor_box(name, vh)).filter(|r| r.w > 8. && r.h > 8.);
        let height = self.tour.card_height.get();
        let (left, top) = place_card(target, step.side, step.align, height, vw, vh);
        let measured = self.tour.card_height.clone();
        let notify = cx.entity().downgrade();
        let body = if w.body.1.is_empty() {
            div().child(w.body.0.clone())
        } else {
            with_keys(t, &w.body.0, &w.body.1, 22.1)
        };
        let notifications = index == 0 && self.settings.values.new_mail_notifications;
        let dots = div().flex().items_center().gap(px(4.)).children((0..STEP_COUNT).map(|i| {
            div().h(px(3.)).w(px(16.)).rounded(px(9999.)).bg(if i <= index { t.accent } else { t.wash_strong })
        }));
        div()
            .absolute()
            .left(px(left))
            .top(px(top + rise))
            .w(px(CARD_WIDTH))
            .opacity(opacity)
            .rounded(px(16.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .p(px(16.))
            .shadow(shadows(&t.modal_shadow))
            .text_color(t.ink)
            // Its height, for placing it (`offsetHeight`).
            .child(
                canvas(
                    move |bounds, _, cx: &mut App| {
                        let h = f32::from(bounds.size.height);
                        if (measured.get() - h).abs() > 0.5 {
                            measured.set(h);
                            let _ = notify.update(cx, |_, cx| cx.notify());
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(crate::compose::mailbox_icon("demo", "", "", 22., t))
                    .child(dots),
            )
            .child(
                div()
                    .mt(px(12.))
                    .text_size(px(15.))
                    .line_height(px(20.625))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(w.title.clone()),
            )
            .child(div().mt(px(6.)).text_size(px(13.)).line_height(px(22.1)).text_color(t.ink_2).child(body))
            .when(notifications, |d| d.children(self.tour_notification_row(t, lang, cx)))
            .child(
                div()
                    .mt(px(16.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(match &w.dismiss {
                        Some(label) => press(t, "tour-dismiss", label.clone(), Press::Ghost, ring_on("tour-dismiss"))
                            .ml(px(-8.))
                            .on_click(cx.listener(|app, _, window, cx| app.press_tour_button("tour-dismiss", window, cx)))
                            .into_any_element(),
                        None => div().into_any_element(),
                    })
                    .child(
                        crate::widgets::equal_buttons(if index > 0 { 2 } else { 1 }, 6.)
                            .when(index > 0, |d| {
                                d.child(
                                    press(t, "tour-back", lang.t("上一步"), Press::Subtle, ring_on("tour-back"))
                                        .min_w(own_width(&lang.t("上一步"), 26.))
                                        .on_click(cx.listener(|app, _, window, cx| app.press_tour_button("tour-back", window, cx))),
                                )
                            })
                            .child(
                                press(t, "tour-primary", w.primary.clone(), Press::Primary, ring_on("tour-primary"))
                                    .min_w(own_width(&w.primary, 28.))
                                    .on_click(cx.listener(|app, _, window, cx| app.press_tour_button("tour-primary", window, cx))),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// `NotificationPermissionRow onboarding`: what the system allows Waft, unless it already
    /// allows notifications or the state is unknown.
    fn tour_notification_row(&self, t: &'static Theme, lang: Lang, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::system::notify::{self, Permission};
        let state = cx.try_global::<crate::system::System>()?.permission?;
        if matches!(state, Permission::Unsupported | Permission::Allowed) {
            return None;
        }
        let request = state == Permission::NotDetermined;
        let label: SharedString = lang.t(state.label()).into();
        Some(
            div()
                .mt(px(12.))
                .child(div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_2).child(label))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(4.))
                        .when(request, |d| {
                            d.child(
                                small_press(t, "tour-allow-notifications", lang.t("允许通知"), true)
                                    .on_click(cx.listener(|_, _, _, cx| notify::request_permission(cx))),
                            )
                        })
                        .child(
                            small_press(t, "tour-notification-settings", lang.t("打开系统通知设置"), !request).on_click(cx.listener(
                                |_, _, _, cx| {
                                    let _ = notify::open_settings(cx);
                                },
                            )),
                        ),
                )
                .into_any_element(),
        )
    }
}

/// A button 32px tall, 12px either side of its 13px medium text; subtle or ghost.
fn small_press(t: &'static Theme, id: &'static str, label: String, subtle: bool) -> gpui::Stateful<Div> {
    let (wash, strong, ink) = (t.wash, t.wash_strong, t.ink);
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(32.))
        .px(px(12.))
        .rounded(px(8.))
        .text_size(px(13.))
        .line_height(px(19.5))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
        .map(|d| {
            if subtle {
                d.border_1().border_color(t.border_subtle).bg(wash).text_color(ink).hover(move |s| s.bg(strong))
            } else {
                d.text_color(t.ink_2).hover(move |s| s.bg(wash).text_color(ink))
            }
        })
}

/// The palette's 新手引导.
pub fn replay_action() -> MenuAction {
    MenuAction::Tour(TourAction::Replay)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decided for people moving from the desktop app: mail already here and nothing
    /// remembered means the first run was seen; it is skipped and remembered.
    #[test]
    fn a_directory_with_mail_has_been_through_the_first_run() {
        let dir = std::env::temp_dir().join(format!("waftmail-tour-test-{}", uuid::Uuid::new_v4()));
        let core = waftmail_core::Core::open(&dir).unwrap();
        assert_eq!(TourState::new(Some(&core), None, false).phase, Phase::Intro, "a new directory");
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (fixture, mail) = waftmail_core::sample::fixture_paths(&root);
        waftmail_core::sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
        assert_eq!(TourState::new(Some(&core), None, false).phase, Phase::Done, "mail already here");
        core.flush_ui_values().unwrap();
        assert_eq!(core.ui_value(INTRO_KEY).unwrap().as_deref(), Some("1"));
        assert_eq!(core.ui_value(TOUR_KEY).unwrap().as_deref(), Some("1"));
        // What was remembered stands: the welcome seen, the tour not, still waits for the tour.
        let other = waftmail_core::Core::open(dir.join("other")).unwrap();
        waftmail_core::sample::seed_ui_fixture(&other, &fixture, &mail).unwrap();
        other.set_ui_value(INTRO_KEY, "1").unwrap();
        assert_eq!(TourState::new(Some(&other), None, false).phase, Phase::Waiting);
        drop((core, other));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_newly_seeded_desktop_shows_the_welcome_over_builtin_mail() {
        let dir = std::env::temp_dir().join(format!("waftmail-welcome-{}", uuid::Uuid::new_v4()));
        for fresh in [false, true] {
            let path = dir.join(fresh.to_string());
            waftmail_core::identity::testing::desktop_launch(&path).unwrap();
            let core = waftmail_core::Core::open(&path).unwrap();
            if fresh {
                core.set_ui_value("firstRun.freshDesktop", "1").unwrap();
            }
            let phase = || TourState::new(Some(&core), None, false).phase;
            if fresh {
                assert_eq!(phase(), Phase::Intro);
                core.set_ui_value(INTRO_KEY, "1").unwrap();
                assert_eq!(phase(), Phase::Waiting);
                core.set_ui_value(TOUR_KEY, "1").unwrap();
            }
            assert_eq!(phase(), Phase::Done);
            core.flush_ui_values().unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn each_part_of_the_first_run_is_shown_once() {
        assert_eq!(initial_phase(false, false), Phase::Intro);
        assert_eq!(initial_phase(true, false), Phase::Waiting);
        assert_eq!(initial_phase(true, true), Phase::Done);
        // The tour waits for the welcome, the mailbox request, a mailbox and no dialog.
        assert!(should_start_tour(Phase::Waiting, false, 1, false));
        assert!(!should_start_tour(Phase::Intro, false, 1, false));
        assert!(!should_start_tour(Phase::Waiting, true, 1, false));
        assert!(!should_start_tour(Phase::Waiting, false, 0, false));
        assert!(!should_start_tour(Phase::Waiting, false, 1, true));
        assert!(!should_start_tour(Phase::Done, false, 1, false));
    }

    #[test]
    fn the_card_sits_beside_its_part_and_inside_the_window() {
        let sidebar = Rect { x: 6., y: 6., w: 208., h: 808. };
        // Right of the sidebar, 64px below its top.
        assert_eq!(place_card(Some(sidebar), Side::Right, Align::Start, 200., 1280., 820.), (230., 70.));
        // The reader wants its left; no room right of a pane that reaches the window's edge.
        let reader = Rect { x: 594., y: 6., w: 680., h: 808. };
        assert_eq!(place_card(Some(reader), Side::Left, Align::Start, 200., 1280., 820.), (594. - 336. - 16., 70.));
        // Nothing to point at: centred, a little above the middle.
        assert_eq!(place_card(None, Side::Right, Align::Center, 200., 1280., 820.), ((1280. - 336.) / 2., 820. * 0.4 - 100.));
        // A bottom-aligned card stays 14px above the window's bottom and 60px below its top.
        let button = Rect { x: 5., y: 780., w: 100., h: 40. };
        assert_eq!(place_card(Some(button), Side::Right, Align::End, 300., 1280., 820.).1, 820. - 300. - 14.);
        let tiny = Rect { x: 5., y: 5., w: 100., h: 20. };
        assert_eq!(place_card(Some(tiny), Side::Right, Align::End, 300., 1280., 820.).1, 60.);
        // No room on either side: inside the part, toward its far edge.
        let wide = Rect { x: 10., y: 10., w: 1260., h: 800. };
        assert_eq!(place_card(Some(wide), Side::Right, Align::Start, 200., 1280., 820.).0, 10. + 1260. - 336. - 24.);
    }

    #[test]
    fn key_caps_go_where_the_sentence_marks_them() {
        let keys = vec!["E".to_owned(), "L".to_owned()];
        let got = pieces("按 {0} 归档、{1} 稍后", &keys);
        assert_eq!(
            got,
            vec![
                Piece::Text("按 ".into()),
                Piece::Key("E".into()),
                Piece::Text(" ".into()),
                Piece::Text("归".into()),
                Piece::Text("档、".into()),
                Piece::Key("L".into()),
                Piece::Text(" ".into()),
                Piece::Text("稍".into()),
                Piece::Text("后".into()),
            ]
        );
        let got = pieces("Press {0} to archive.", &keys);
        assert_eq!(
            got,
            vec![
                Piece::Text("Press ".into()),
                Piece::Key("E".into()),
                Piece::Text(" ".into()),
                Piece::Text("to ".into()),
                Piece::Text("archive.".into()),
            ]
        );
    }

    #[test]
    fn the_last_card_signs_in_or_says_goodbye() {
        let steps = steps();
        let last = &steps[STEP_COUNT - 1];
        let w = wording(last, true, true, false, Lang::ZhCn);
        assert_eq!((w.title.as_str(), w.primary.as_str(), w.dismiss.is_none()), ("可以开始了", "开始使用", true));
        assert_eq!(w.primary_does, Primary::Close);
        let w = wording(last, true, false, true, Lang::ZhCn);
        assert_eq!(w.primary_does, Primary::AddAccount);
        assert_eq!(w.dismiss.as_deref(), Some("稍后再说"));
        assert!(w.body.0.starts_with("现在看到的是示例邮件。"));
        let w = wording(&steps[0], false, true, false, Lang::En);
        assert_eq!(w.dismiss.as_deref(), Some("Skip tour"));
    }

    /// Every text of the tour has its translation in each language.
    #[test]
    fn every_text_is_translated() {
        let mut texts: Vec<&str> = steps().iter().flat_map(|s| [s.title, s.body]).filter(|s| !s.is_empty()).collect();
        texts.extend([
            "可以开始了",
            "想再看一遍，按 {0} 搜索「新手引导」。",
            "开始使用",
            "添加邮箱",
            "稍后再说",
            "下一步",
            "跳过引导",
            "上一步",
            "现在看到的是示例邮件。登录后，你自己的邮件会同步到这台电脑上。支持 Gmail、Outlook、iCloud、QQ、163 等邮箱。",
            "登录后，你自己的邮件会同步到这台电脑上。支持 Gmail、Outlook、iCloud、QQ、163 等邮箱。",
        ]);
        // The same in both scripts, as the desktop's zh-Hant.json has them.
        let same_in_zh_hant = ["下一步", "上一步"];
        for lang in [Lang::ZhHant, Lang::En, Lang::Ja, Lang::Fr, Lang::Es] {
            for text in &texts {
                if lang == Lang::ZhHant && same_in_zh_hant.contains(text) {
                    assert_eq!(lang.t(text), *text, "{lang:?}: {text}");
                    continue;
                }
                assert_ne!(lang.t(text), *text, "{lang:?}: {text}");
            }
        }
    }
}
