//! The welcome scene shown the first time Waft opens (`src/lib/launchIntro/scene.ts`): a letter
//! carried in on a breeze, held aloft until the newcomer chooses to enter, then the sky blown
//! aside to uncover the mailbox. Every value is a pure function of the frame it is given, so a
//! frame can be drawn at any window size or frozen for inspection.
//!
//! The scene is drawn with Core Graphics and Core Text into a premultiplied BGRA bitmap, call for
//! call as WebKit's 2D canvas draws `drawIntro` on macOS (see `canvas.rs` and `text.rs` for
//! what that means in detail), so the two agree to within anti-aliasing. Arithmetic is done in
//! `f64` in the same order as the JavaScript, so positions match to the last bit where the
//! inputs do.
//!
//! On other platforms `render` returns a transparent bitmap of the right size.

// The scene's geometry is only drawn on macOS.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

#[cfg(target_os = "macos")]
mod canvas;
#[cfg(target_os = "macos")]
mod text;

use std::f64::consts::PI;
use std::sync::OnceLock;

/// Seconds. The enter button comes in at `BUTTON_AT`; nothing moves into place after
/// `SETTLED_AT`.
pub const BUTTON_AT: f32 = 2.8;
pub const SETTLED_AT: f32 = 3.4;
/// Seconds from the click until the sky has cleared.
pub const EXIT_DURATION: f32 = 0.85;

const EXIT: f64 = 0.85;
const ENTER_START: f64 = 0.5;
const ENTER_DURATION: f64 = 1.3;
const SWOOSH_START: f64 = 1.5;
const SWOOSH_DURATION: f64 = 0.55;
const WORD_START: f64 = 1.7;
const LETTER_STAGGER: f64 = 0.07;
const LETTER_DURATION: f64 = 0.55;
const TAGLINE_START: f64 = 2.3;
const TAGLINE_DURATION: f64 = 0.6;
const WORDMARK: &str = "Waft";
/// The letter leans into the wind, as it does in the icon; the wordmark leans with it.
const LEAN: f64 = -0.14;
const REST_ANGLE: f64 = -0.113;

/// An sRGB colour: 8-bit channels and an alpha from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl Rgba {
    const fn hex(rgb: u32) -> Rgba {
        Rgba { r: (rgb >> 16) as u8, g: (rgb >> 8) as u8, b: rgb as u8, a: 1.0 }
    }
    const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
        Rgba { r, g, b, a }
    }
    /// The channels as 0–1 floats (red, green, blue, alpha).
    pub fn to_f32(self) -> [f32; 4] {
        [self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0, self.a]
    }
    fn rgb(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }
    /// The alpha as the decimal written in scene.ts (`0.38`, not `0.3799999952`).
    fn alpha(self) -> f64 {
        self.a.to_string().parse().unwrap_or(0.0)
    }
}

/// The scene's colours. Daylight uses the app icon's own blues; the night sky keeps a dark
/// window dark.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub sky_top: Rgba,
    pub sky_bottom: Rgba,
    /// Soft light behind the letter (its alpha is `glow_alpha`).
    pub glow: Rgba,
    pub glow_alpha: f64,
    pub paper_top: Rgba,
    pub paper_bottom: Rgba,
    pub fold: Rgba,
    /// The crease's shadow on the paper (drawn at its own alphas).
    pub crease: Rgba,
    pub shadow: Rgba,
    /// Wind and wordmark ink (drawn at its own alphas).
    pub ink: Rgba,
    /// Label colour of the enter button, which sits on a paper-white pill.
    pub button_text: Rgba,
}

pub static DAY: Palette = Palette {
    sky_top: Rgba::hex(0x01aefb),
    sky_bottom: Rgba::hex(0x0033e9),
    glow: Rgba::rgba(150, 222, 255, 1.0),
    glow_alpha: 0.34,
    paper_top: Rgba::hex(0xffffff),
    paper_bottom: Rgba::hex(0xe8f1ff),
    fold: Rgba::hex(0x0a86fb),
    crease: Rgba::rgba(0, 60, 170, 1.0),
    shadow: Rgba::rgba(0, 24, 130, 0.38),
    ink: Rgba::rgba(255, 255, 255, 1.0),
    button_text: Rgba::hex(0x0a4fe6),
};

pub static NIGHT: Palette = Palette {
    sky_top: Rgba::hex(0x123a94),
    sky_bottom: Rgba::hex(0x050a22),
    glow: Rgba::rgba(70, 132, 255, 1.0),
    glow_alpha: 0.3,
    paper_top: Rgba::hex(0xf7f9ff),
    paper_bottom: Rgba::hex(0xd3e0fb),
    fold: Rgba::hex(0x2057c4),
    crease: Rgba::rgba(10, 30, 100, 1.0),
    shadow: Rgba::rgba(0, 3, 22, 0.6),
    ink: Rgba::rgba(232, 240, 255, 1.0),
    button_text: Rgba::hex(0x143c9c),
};

/// `paletteFor`: the night sky for a dark window, daylight otherwise.
pub fn palette(dark: bool) -> &'static Palette {
    if dark {
        &NIGHT
    } else {
        &DAY
    }
}

/// Where things sit, in CSS pixels of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// One unit is a CSS pixel at the default window size; small windows scale the scene down.
    pub unit: f32,
    pub center_x: f32,
    /// Centre of the letter.
    pub center_y: f32,
    pub word_baseline: f32,
    pub tagline_baseline: f32,
    /// Centre of the enter button.
    pub button_y: f32,
}

#[derive(Clone, Copy)]
struct Layout64 {
    unit: f64,
    center_x: f64,
    center_y: f64,
    word_baseline: f64,
    tagline_baseline: f64,
    button_y: f64,
}

fn layout64(width: f64, height: f64) -> Layout64 {
    let unit = (width / 1180.0).min(height / 760.0).max(0.7).min(1.2);
    let center_y = height / 2.0 - 110.0 * unit;
    Layout64 {
        unit,
        center_x: width / 2.0,
        center_y,
        word_baseline: center_y + 178.0 * unit,
        tagline_baseline: center_y + 216.0 * unit,
        button_y: center_y + 290.0 * unit,
    }
}

/// `introLayout`.
pub fn layout(width: f32, height: f32) -> Layout {
    let l = layout64(width as f64, height as f64);
    Layout {
        unit: l.unit as f32,
        center_x: l.center_x as f32,
        center_y: l.center_y as f32,
        word_baseline: l.word_baseline as f32,
        tagline_baseline: l.tagline_baseline as f32,
        button_y: l.button_y as f32,
    }
}

/// One frame of the scene.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// CSS pixel size of the window.
    pub width: f32,
    pub height: f32,
    /// Device pixels per CSS pixel; shadows are specified in device pixels.
    pub dpr: f32,
    /// Scene time in seconds.
    pub time: f32,
    /// Scene time at which the sky starts to clear; `f32::INFINITY` while it holds.
    pub exit_at: f32,
    /// Extra distance the wind has travelled, e.g. while the enter button is hovered.
    pub drift: f32,
    /// Where the pointer is, -1..1 from the window centre; the scene leans toward it.
    pub pointer_x: f32,
    pub pointer_y: f32,
    /// The line under the wordmark, in the interface language.
    pub tagline: &'a str,
    pub dark: bool,
}

/// A drawn frame: premultiplied BGRA, top row first, `width * 4` bytes per row; transparent
/// where the sky has been blown away.
#[derive(Clone, Debug, Default)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// `Math.round` for the positive sizes it is used on.
fn js_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// `drawIntro` into a bitmap of `round(width * dpr)` by `round(height * dpr)` pixels, the size
/// the app gives its canvas. Each call sets up a drawing surface and fonts afresh; an animation
/// should keep a [`Renderer`] instead.
pub fn render(frame: &Frame) -> Bitmap {
    Renderer::new().render(frame)
}

/// Draws frame after frame, keeping what doesn't change between them: the surface drawn into
/// (while the size holds), the fonts and the laid-out text. Frames come out byte for byte as
/// `render` draws them, except that the very first frame a process draws, by either, can be a
/// level off in a few pixels.
#[derive(Default)]
pub struct Renderer {
    #[cfg(target_os = "macos")]
    canvas: Option<canvas::Canvas>,
    #[cfg(target_os = "macos")]
    text: text::TextCache,
}

// SAFETY: the Core Graphics and Core Text objects a renderer holds are its own and are only
// used through `&mut self`, so from one thread at a time.
unsafe impl Send for Renderer {}

impl Renderer {
    pub fn new() -> Renderer {
        Renderer::default()
    }

    pub fn render(&mut self, frame: &Frame) -> Bitmap {
        let mut bitmap = Bitmap::default();
        self.render_into(frame, &mut bitmap);
        bitmap
    }

    /// Draws `frame` into `bitmap`, reusing its buffer when the size is unchanged.
    pub fn render_into(&mut self, frame: &Frame, bitmap: &mut Bitmap) {
        let dpr = frame.dpr as f64;
        let size = |v: f32| {
            let v = js_round(v as f64 * dpr);
            if v.is_finite() && v > 0.0 {
                v.min(16384.0) as u32
            } else {
                0
            }
        };
        let (width, height) = (size(frame.width), size(frame.height));
        let len = width as usize * height as usize * 4;
        bitmap.width = width;
        bitmap.height = height;
        bitmap.bgra.resize(len, 0);
        if len == 0 {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let (w, h) = (width as usize, height as usize);
            if self.canvas.as_ref().map(|c| c.size()) != Some((w, h)) {
                self.canvas = None;
                self.canvas = canvas::Canvas::new(w, h);
            }
            if let Some(cv) = &self.canvas {
                cv.begin();
                draw(cv, frame, &mut self.text);
                cv.finish(&mut bitmap.bgra);
                return;
            }
        }
        bitmap.bgra.fill(0);
    }
}

// --- Easing ------------------------------------------------------------------------------

fn clamp01(v: f64) -> f64 {
    if v < 0.0 {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}
fn lerp(a: f64, b: f64, p: f64) -> f64 {
    a + (b - a) * p
}
fn ease_out_cubic(p: f64) -> f64 {
    1.0 - (1.0 - p).powi(3)
}
fn ease_in_cubic(p: f64) -> f64 {
    p * p * p
}
fn ease_in_out_quad(p: f64) -> f64 {
    if p < 0.5 {
        2.0 * p * p
    } else {
        1.0 - (-2.0 * p + 2.0).powi(2) / 2.0
    }
}
fn smoothstep(from: f64, to: f64, v: f64) -> f64 {
    let p = clamp01((v - from) / (to - from));
    p * p * (3.0 - 2.0 * p)
}
fn wrap(v: f64) -> f64 {
    v - v.floor()
}

// --- The sky's fixed parts ------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Streak {
    y: f64,
    speed: f64,
    length: f64,
    width: f64,
    alpha: f64,
    offset: f64,
    phase: f64,
    wave: f64,
}

#[derive(Clone, Copy, Debug)]
struct Mote {
    y: f64,
    speed: f64,
    offset: f64,
    radius: f64,
    alpha: f64,
    phase: f64,
}

/// A fixed seed keeps the sky identical every time. Bit for bit the JavaScript generator:
/// `Math.imul` is a wrapping 32-bit multiply, `>>>` a logical shift, and the sum before the
/// second xor wraps as `ToInt32` does.
fn seeded(seed: u32) -> impl FnMut() -> f64 {
    let mut s = seed;
    move || {
        s = s.wrapping_add(0x6d2b_79f5);
        let mut v = (s ^ (s >> 15)).wrapping_mul(1 | s);
        v = v.wrapping_add((v ^ (v >> 7)).wrapping_mul(61 | v)) ^ v;
        (v ^ (v >> 14)) as f64 / 4294967296.0
    }
}

struct Sky {
    streaks: Vec<Streak>,
    motes: Vec<Mote>,
}

fn make_sky() -> Sky {
    let mut rand = seeded(20261130);
    let mut streaks = Vec::with_capacity(37);
    let mut add = |rand: &mut dyn FnMut() -> f64, count: usize, near: bool| {
        for i in 0..count {
            // Spread evenly down the window, then jitter, so no band is left empty. The draws
            // are taken in the order the JavaScript object literal takes them.
            let y = (i as f64 + 0.15 + rand() * 0.7) / count as f64;
            let speed = if near { lerp(0.4, 0.6, rand()) } else { lerp(0.2, 0.32, rand()) };
            let length = if near { lerp(0.2, 0.36, rand()) } else { lerp(0.09, 0.2, rand()) };
            let width = if near { lerp(1.5, 2.3, rand()) } else { lerp(0.8, 1.2, rand()) };
            let alpha = if near { lerp(0.3, 0.52, rand()) } else { lerp(0.12, 0.26, rand()) };
            let offset = rand();
            let phase = rand() * PI * 2.0;
            let wave = if near { lerp(7.0, 16.0, rand()) } else { lerp(4.0, 10.0, rand()) };
            streaks.push(Streak { y, speed, length, width, alpha, offset, phase, wave });
        }
    };
    add(&mut rand, 26, false);
    add(&mut rand, 11, true);

    // Specks of light adrift in the air.
    let mut motes = Vec::with_capacity(18);
    for _ in 0..18 {
        let y = rand();
        let speed = lerp(0.05, 0.13, rand());
        let offset = rand();
        let radius = lerp(0.8, 2.1, rand());
        let alpha = lerp(0.18, 0.5, rand());
        let phase = rand() * PI * 2.0;
        motes.push(Mote { y, speed, offset, radius, alpha, phase });
    }
    Sky { streaks, motes }
}

fn sky() -> &'static Sky {
    static SKY: OnceLock<Sky> = OnceLock::new();
    SKY.get_or_init(make_sky)
}

struct Current {
    path: [f64; 8],
    width: f64,
    alpha: f64,
    speed: f64,
    delay: f64,
}

/// Broad, faint currents behind everything, in window fractions. Each crosses the sky, leaves,
/// and comes round again.
const CURRENTS: [Current; 3] = [
    Current { path: [-0.25, 0.25, 0.22, 0.08, 0.62, 0.36, 1.25, 0.13], width: 54.0, alpha: 0.085, speed: 0.5, delay: -0.75 },
    Current { path: [-0.25, 0.76, 0.3, 0.95, 0.6, 0.6, 1.25, 0.82], width: 72.0, alpha: 0.07, speed: 0.46, delay: -0.2 },
    Current { path: [-0.25, 0.47, 0.24, 0.6, 0.7, 0.38, 1.25, 0.55], width: 38.0, alpha: 0.075, speed: 0.56, delay: 0.5 },
];
const CURRENT_CYCLE: f64 = 2.7;

struct FarLetter {
    y: f64,
    size: f64,
    speed: f64,
    offset: f64,
    alpha: f64,
    tilt: f64,
    sway: f64,
    depth: f64,
}

/// Other letters, far off, riding the same wind. Kept clear of the words in the middle.
const FAR_LETTERS: [FarLetter; 4] = [
    FarLetter { y: 0.135, size: 0.15, speed: 0.05, offset: 0.16, alpha: 0.3, tilt: -0.3, sway: 1.1, depth: 0.5 },
    FarLetter { y: 0.35, size: 0.1, speed: 0.034, offset: 0.77, alpha: 0.2, tilt: -0.16, sway: 0.8, depth: 0.25 },
    FarLetter { y: 0.87, size: 0.19, speed: 0.062, offset: 0.4, alpha: 0.27, tilt: -0.22, sway: 1.3, depth: 0.7 },
    FarLetter { y: 0.93, size: 0.11, speed: 0.04, offset: 0.93, alpha: 0.18, tilt: -0.1, sway: 0.9, depth: 0.3 },
];

#[derive(Clone, Copy, Debug)]
struct Point {
    x: f64,
    y: f64,
}

fn cubic(a: Point, b: Point, c: Point, d: Point, s: f64) -> Point {
    let m = 1.0 - s;
    let k0 = m * m * m;
    let k1 = 3.0 * m * m * s;
    let k2 = 3.0 * m * s * s;
    let k3 = s * s * s;
    Point {
        x: a.x * k0 + b.x * k1 + c.x * k2 + d.x * k3,
        y: a.y * k0 + b.y * k1 + c.y * k2 + d.y * k3,
    }
}

// The mark under the letter in the icon: a short brush stroke, fullest a third of the way in.
const SWOOSH: [Point; 4] = [
    Point { x: -176.0, y: 124.0 },
    Point { x: -142.0, y: 152.0 },
    Point { x: -96.0, y: 150.0 },
    Point { x: -50.0, y: 133.0 },
];

// --- Drawing ----------------------------------------------------------------------------------

#[cfg(target_os = "macos")]
use canvas::{color, Canvas, Gradient, Path, Shadow};

/// Fills a brush stroke along `at` between `s0` and `s1` whose thickness follows `width_at`
/// (0..1 over the drawn part), so it tapers to a point at both ends.
#[cfg(target_os = "macos")]
fn ribbon(
    cv: &Canvas,
    fill: canvas::Color,
    at: impl Fn(f64) -> Point,
    width_at: impl Fn(f64) -> f64,
    s0: f64,
    s1: f64,
    steps: usize,
) {
    if s1 - s0 < 0.002 {
        return;
    }
    let mut left = Vec::with_capacity(steps + 1);
    let mut right = Vec::with_capacity(steps + 1);
    let eps = 0.004;
    for i in 0..=steps {
        let v = i as f64 / steps as f64;
        let s = lerp(s0, s1, v);
        let p = at(s);
        let a = at(s - eps);
        let b = at(s + eps);
        let tx = b.x - a.x;
        let ty = b.y - a.y;
        let len = match tx.hypot(ty) {
            l if l == 0.0 || l.is_nan() => 1.0,
            l => l,
        };
        let half = width_at(v) / 2.0;
        let nx = (-ty / len) * half;
        let ny = (tx / len) * half;
        left.push(Point { x: p.x + nx, y: p.y + ny });
        right.push(Point { x: p.x - nx, y: p.y - ny });
    }
    let mut path = Path::new();
    path.move_to(left[0].x, left[0].y);
    for p in &left[1..] {
        path.line_to(p.x, p.y);
    }
    for p in right.iter().rev() {
        path.line_to(p.x, p.y);
    }
    path.close();
    cv.fill_path(&path, fill);
}

#[cfg(target_os = "macos")]
fn rounded_rect(x: f64, y: f64, w: f64, h: f64, r: f64) -> Path {
    let mut p = Path::new();
    p.move_to(x + r, y);
    p.arc_to(x + w, y, x + w, y + h, r);
    p.arc_to(x + w, y + h, x, y + h, r);
    p.arc_to(x, y + h, x, y, r);
    p.arc_to(x, y, x + w, y, r);
    p.close();
    p
}

#[cfg(target_os = "macos")]
fn fold_path(p: &mut Path, drop: f64) {
    p.move_to(-168.0, -92.0 + drop);
    p.arc_to(0.0, 30.0 + drop, 168.0, -92.0 + drop, 24.0);
    p.line_to(168.0, -92.0 + drop);
}

/// The letter, 300 by 200 around the origin. `shadow_scale` is device pixels per unit of
/// shadow; pass 0 for the distant letters, which cast none and carry no fine detail.
#[cfg(target_os = "macos")]
fn draw_letter(cv: &Canvas, palette: &Palette, shadow_scale: f64) {
    cv.save();
    cv.transform(1.0, 0.0, LEAN, 1.0, 0.0, 0.0);
    let paper = Gradient::Linear { x0: 0.0, y0: -100.0, x1: 0.0, y1: 100.0 };
    let stops = [(0.0, color(palette.paper_top.rgb(), 1.0)), (1.0, color(palette.paper_bottom.rgb(), 1.0))];
    let body = rounded_rect(-150.0, -100.0, 300.0, 200.0, 31.0);
    if shadow_scale > 0.0 {
        let shadow = Shadow {
            offset_x: 0.0,
            offset_y: 16.0 * shadow_scale,
            blur: 34.0 * shadow_scale,
            color: color(palette.shadow.rgb(), palette.shadow.alpha()),
        };
        cv.fill_path_gradient(&body, &paper, &stops, Some(&shadow));
    } else {
        cv.fill_path_gradient(&body, &paper, &stops, None);
    }

    cv.clip(&body);
    cv.set_round_lines();
    if shadow_scale > 0.0 {
        // The flap sits on top of the body: it catches the light and shades what is under it.
        let mut flap = Path::new();
        fold_path(&mut flap, 0.0);
        flap.line_to(168.0, -120.0);
        flap.line_to(-168.0, -120.0);
        flap.close();
        cv.fill_path(&flap, color(palette.paper_top.rgb(), 1.0));
        for (drop, width, alpha) in [(13.0, 16.0, 0.045), (8.0, 12.0, 0.07)] {
            let mut crease = Path::new();
            fold_path(&mut crease, drop);
            cv.stroke_path(&crease, color(palette.crease.rgb(), alpha), width);
        }
    }
    let mut fold = Path::new();
    fold_path(&mut fold, 0.0);
    cv.stroke_path(&fold, color(palette.fold.rgb(), 1.0), 13.0);
    cv.restore();
}

#[cfg(target_os = "macos")]
fn draw(cv: &Canvas, frame: &Frame, text: &mut text::TextCache) {
    let w = frame.width as f64;
    let h = frame.height as f64;
    let dpr = frame.dpr as f64;
    let t = frame.time as f64;
    let exit_at = frame.exit_at as f64;
    let palette = palette(frame.dark);
    let ink = palette.ink.rgb();
    let out = (t - exit_at).max(0.0);
    let leaving = clamp01(out / EXIT);

    cv.transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
    if leaving >= 1.0 {
        return;
    }

    let Layout64 { unit: u, center_x: cx, center_y: cy, word_baseline, tagline_baseline, .. } = layout64(w, h);
    let env_width = 216.0 * u;
    let k = env_width / 300.0;
    // The scene only answers the pointer once everything has landed.
    let lean = smoothstep(2.2, 3.2, t) * (1.0 - smoothstep(0.0, 0.3, out));
    let px = frame.pointer_x as f64 * lean;
    let py = frame.pointer_y as f64 * lean;

    // --- Sky -------------------------------------------------------------------------------
    cv.fill_rect_gradient(
        0.0,
        0.0,
        w,
        h,
        &Gradient::Linear { x0: 0.0, y0: 0.0, x1: 0.0, y1: h },
        &[(0.0, color(palette.sky_top.rgb(), 1.0)), (1.0, color(palette.sky_bottom.rgb(), 1.0))],
    );
    // It opens a shade darker and brightens, like a morning.
    let dusk = 0.3 * (1.0 - smoothstep(0.0, 1.1, t));
    if dusk > 0.004 {
        cv.fill_rect(0.0, 0.0, w, h, color([0, 6, 40], dusk));
    }

    // --- Where the letter is -----------------------------------------------------------------
    let enter = clamp01((t - ENTER_START) / ENTER_DURATION);
    let glide = 1.0 - (1.0 - enter).powf(3.6);
    let flight = |s: f64| {
        cubic(
            Point { x: -0.75 * env_width, y: cy + 0.34 * h },
            Point { x: 0.16 * w, y: cy + 0.44 * h },
            Point { x: cx - 0.2 * w, y: cy - 0.09 * h },
            Point { x: cx, y: cy },
            s,
        )
    };
    let landed = (t - (ENTER_START + 0.62)).max(0.0);
    // A sheet of paper settling: it overshoots its tilt, then rocks to rest.
    let rock = (-3.2 * landed).exp() * (6.8 * landed).sin();
    let hover = smoothstep(1.3, 2.2, t);
    let blown = ease_in_cubic(clamp01(out / 0.72));

    let pos = flight(glide);
    let env_x = pos.x + rock * 9.0 * u + px * 10.0 * u + blown * (0.62 * w + env_width);
    let env_y = pos.y + hover * (t * 2.1).sin() * 3.4 * u - rock * 8.0 * u + py * 7.0 * u - blown * 0.13 * h;
    let env_angle = lerp(-0.5, REST_ANGLE, ease_out_cubic(enter))
        + rock * 0.09
        + hover * (t * 1.55 + 0.8).sin() * 0.013
        + px * 0.024
        - blown * 0.3;
    let env_scale = lerp(0.7, 1.0, ease_out_cubic(enter)) * k;
    let env_alpha = smoothstep(0.0, 0.07, enter) * (1.0 - smoothstep(0.44, 0.72, out));

    // Light gathers behind the letter once it arrives.
    let glow_alpha = palette.glow_alpha * smoothstep(0.7, 1.9, t) * (1.0 - leaving);
    if glow_alpha > 0.004 {
        let radius = 360.0 * u;
        let gx = cx + px * 18.0 * u;
        let gy = cy + 30.0 * u + py * 12.0 * u;
        let glow = palette.glow.rgb();
        cv.fill_rect_gradient(
            gx - radius,
            gy - radius,
            radius * 2.0,
            radius * 2.0,
            &Gradient::Radial { x0: gx, y0: gy, r0: 0.0, x1: gx, y1: gy, r1: radius },
            &[
                (0.0, color(glow, glow_alpha)),
                (0.55, color(glow, glow_alpha * 0.32)),
                (1.0, color(glow, 0.0)),
            ],
        );
    }

    // --- Wind ----------------------------------------------------------------------------------
    // The breeze picks up into a gust as the sky clears.
    let wind = t + frame.drift as f64 + 1.9 * out * out + 0.5 * out;
    let breeze = smoothstep(0.0, 0.7, t);
    for current in &CURRENTS {
        let turn = (wind - current.delay) * current.speed;
        if turn < 0.0 {
            continue;
        }
        let head = (turn % CURRENT_CYCLE) - 0.1;
        let from = (head - 0.62).max(0.0);
        let to = head.min(1.0);
        if to - from < 0.02 {
            continue;
        }
        let [ax, ay, bx, by, c1x, c1y, dx, dy] = current.path;
        let along = |s: f64| {
            cubic(
                Point { x: ax * w, y: ay * h },
                Point { x: bx * w, y: by * h },
                Point { x: c1x * w, y: c1y * h },
                Point { x: dx * w, y: dy * h },
                s,
            )
        };
        // Nested strokes stand in for a soft edge.
        for core in [1.0, 0.82, 0.64, 0.46, 0.28] {
            ribbon(
                cv,
                color(ink, (current.alpha / 3.4) * breeze),
                along,
                |v| current.width * core * u * (PI * v.powf(0.75)).sin().powf(1.4),
                from,
                to,
                36,
            );
        }
    }

    for mote in &sky().motes {
        let x = -0.05 * w + wrap(wind * mote.speed + mote.offset) * 1.1 * w;
        let y = mote.y * h + (wind * 0.9 + mote.phase).sin() * 16.0 * u;
        let twinkle = 0.62 + 0.38 * (wind * 2.2 + mote.phase * 3.0).sin();
        let alpha = mote.alpha * twinkle * smoothstep(0.0, 0.5, t - 0.4 * (x / w));
        if alpha < 0.01 {
            continue;
        }
        let mut dot = Path::new();
        dot.circle(x - px * 4.0 * u, y - py * 3.0 * u, mote.radius * u);
        cv.fill_path(&dot, color(ink, alpha));
    }

    for (i, far) in FAR_LETTERS.iter().enumerate() {
        let i = i as f64;
        let size = far.size * env_width;
        let x = -0.12 * w + wrap(wind * far.speed + far.offset) * 1.24 * w;
        let y = far.y * h + (wind * far.sway + i * 1.7).sin() * 9.0 * u;
        let alpha = far.alpha * smoothstep(0.1, 1.0, t);
        if alpha < 0.01 {
            continue;
        }
        cv.save();
        cv.set_global_alpha(alpha);
        // Farther letters shift less against the pointer than the one in front.
        cv.translate(x - px * 14.0 * u * far.depth, y - py * 9.0 * u * far.depth);
        cv.rotate(far.tilt + (wind * far.sway * 0.7 + i).sin() * 0.14);
        cv.scale(size / 300.0, size / 300.0);
        draw_letter(cv, palette, 0.0);
        cv.restore();
    }

    let part = 58.0 * u * smoothstep(0.8, 1.7, t) * (1.0 - smoothstep(0.0, 0.4, out));
    let part_radius = env_width * 0.8;
    cv.set_round_lines();
    for streak in &sky().streaks {
        let length = streak.length * w;
        let travel = w * 1.2 + length;
        let head = -0.1 * w + wrap(wind * streak.speed + streak.offset) * travel;
        let tail = head - length;
        if tail > w || head < 0.0 {
            continue;
        }
        // The wind arrives from the left edge rather than appearing everywhere at once.
        let arrive = smoothstep(0.0, 0.42, t - 0.34 * (head / w).max(0.0));
        let alpha = streak.alpha * arrive;
        if alpha < 0.01 {
            continue;
        }

        let base_y = streak.y * h;
        let line_at = |x: f64| {
            let mut y = base_y + streak.wave * u * (x * 0.0052 + streak.phase + wind * 0.9).sin();
            if part > 0.5 {
                // Air parts around the letter and closes behind it.
                let dx = x - env_x;
                let dy = y - env_y;
                let side = dy / (dy * dy + (part_radius * 0.3).powi(2)).sqrt();
                y += (part * side * part_radius * part_radius)
                    / (dx * dx * 0.55 + dy * dy + part_radius * part_radius * 0.6);
            }
            y
        };
        let tail_y = line_at(tail);
        let head_y = line_at(head);
        let mut path = Path::new();
        path.move_to(tail, tail_y);
        let segments = 12;
        for i in 1..=segments {
            let x = lerp(tail, head, i as f64 / segments as f64);
            path.line_to(x, line_at(x));
        }
        cv.stroke_path_gradient(
            &path,
            &Gradient::Linear { x0: tail, y0: tail_y, x1: head, y1: head_y },
            &[(0.0, color(ink, 0.0)), (0.7, color(ink, alpha * 0.75)), (1.0, color(ink, alpha))],
            streak.width * u,
        );
    }

    // --- The draught that carries the letter in ------------------------------------------------
    let wake = 1.0 - smoothstep(1.3, 1.85, t);
    if wake > 0.01 && enter > 0.0 {
        // (shift, lag, reach, width, alpha)
        let trails = [(-42.0, 0.06, 0.36, 5.5, 0.5), (4.0, 0.02, 0.46, 8.5, 0.62), (46.0, 0.1, 0.32, 4.5, 0.42)];
        for (shift, lag, reach, width, alpha) in trails {
            let progress = |lag: f64| 1.0 - (1.0 - clamp01((t - ENTER_START - lag) / ENTER_DURATION)).powf(3.6);
            let head = progress(lag);
            let tail = progress(lag + reach);
            let along = |s: f64| {
                let p = flight(s);
                let q = flight((s + 0.01).min(1.0));
                let len = match (q.x - p.x).hypot(q.y - p.y) {
                    l if l == 0.0 || l.is_nan() => 1.0,
                    l => l,
                };
                // Offset sideways from the flight path, converging on the letter.
                let spread = shift * u * (1.0 - s * 0.55);
                Point { x: p.x - ((q.y - p.y) / len) * spread, y: p.y + ((q.x - p.x) / len) * spread }
            };
            ribbon(
                cv,
                color(ink, alpha * wake),
                along,
                |v| width * u * (PI * v.powf(0.8)).sin().powf(1.25),
                tail,
                head,
                30,
            );
        }
    }

    // --- Letter and the mark beneath it ---------------------------------------------------------
    if env_alpha > 0.004 {
        cv.save();
        cv.set_global_alpha(env_alpha);
        cv.translate(env_x, env_y);
        cv.rotate(env_angle);
        cv.scale(env_scale, env_scale);

        let stroke = ease_out_cubic(clamp01((t - SWOOSH_START) / SWOOSH_DURATION));
        if stroke > 0.0 {
            ribbon(
                cv,
                color(ink, 1.0),
                |s| cubic(SWOOSH[0], SWOOSH[1], SWOOSH[2], SWOOSH[3], s),
                |v| {
                    let s = v * stroke;
                    let body = 10.5 * (PI * s.powf(0.62)).sin().powf(1.15);
                    // Keep the moving tip pointed while the stroke is still being drawn.
                    body * ((1.0 - v) / 0.16 + if stroke > 0.995 { 1.0 } else { 0.0 }).min(1.0)
                },
                0.0,
                stroke,
                26,
            );
        }
        draw_letter(cv, palette, u * dpr);
        cv.restore();
    }

    // --- Wordmark ------------------------------------------------------------------------------
    let size = 46.0 * u;
    let tracking = size * 0.035;
    let letters: Vec<char> = WORDMARK.chars().collect();
    let total = text.wordmark(size, WORDMARK).width + tracking * (letters.len() - 1) as f64;
    cv.save();
    cv.translate(cx - total / 2.0 + px * 4.0 * u, word_baseline + py * 3.0 * u);
    cv.transform(1.0, 0.0, LEAN, 1.0, 0.0, 0.0);
    for (i, letter) in letters.iter().enumerate() {
        let n = i as f64;
        let rise = ease_out_cubic(clamp01((t - WORD_START - n * LETTER_STAGGER) / LETTER_DURATION));
        if rise <= 0.0 {
            continue;
        }
        // The gust takes the last letter first, so the word peels away downwind.
        let gone = ease_in_cubic(clamp01((out - (letters.len() - 1 - i) as f64 * 0.035) / 0.42));
        let alpha = rise * (1.0 - gone);
        if alpha < 0.01 {
            continue;
        }
        // Each letter sits where `measureText` of the letters before it ends.
        let prefix: String = letters[..i].iter().collect();
        let x = text.wordmark(size, &prefix).width + tracking * n - (1.0 - rise) * 22.0 * u + gone * 130.0 * u;
        let mut buf = [0u8; 4];
        text.wordmark(size, letter.encode_utf8(&mut buf)).draw(cv, x, -gone * 10.0 * u, color(ink, alpha));
    }
    cv.restore();

    // --- Tagline -------------------------------------------------------------------------------
    let said = ease_out_cubic(clamp01((t - TAGLINE_START) / TAGLINE_DURATION));
    let unsaid = ease_in_cubic(clamp01(out / 0.36));
    let tagline_alpha = 0.86 * said * (1.0 - unsaid);
    if tagline_alpha > 0.01 {
        let small = 15.5 * u;
        let y = tagline_baseline + (1.0 - said) * 8.0 * u + py * 2.0 * u;
        let shift = px * 3.0 * u + unsaid * 70.0 * u;
        let fill = color(ink, tagline_alpha);
        let tagline = frame.tagline;
        let mut buf = [0u8; 4];
        if tagline.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}')) {
            // Chinese and Japanese are set with air between the characters.
            let gap = small * 0.34;
            let chars: Vec<char> = tagline.chars().collect();
            let span = chars.iter().fold(0.0, |sum, c| sum + text.tagline(small, c.encode_utf8(&mut buf)).width)
                + gap * (chars.len() - 1) as f64;
            let mut x = cx - span / 2.0 + shift;
            for c in &chars {
                let l = text.tagline(small, c.encode_utf8(&mut buf));
                l.draw(cv, x, y, fill);
                x += l.width + gap;
            }
        } else {
            // Latin text keeps its own letter fit.
            let l = text.tagline(small, tagline);
            l.draw(cv, (cx + shift) as f32 as f64 - (l.width as f32 / 2.0) as f64, y, fill);
        }
    }

    // --- The sky is blown aside -----------------------------------------------------------------
    if leaving > 0.0 {
        // Mostly even, so the click is answered on the very next frame.
        let sweep = lerp(leaving, ease_in_out_quad(leaving), 0.4);
        let angle: f64 = -0.2;
        let dx = angle.cos();
        let dy = angle.sin();
        // Extent of the window along the wind direction.
        let corners = [0.0, w * dx, h * dy, w * dx + h * dy];
        let near = corners.iter().copied().fold(f64::INFINITY, f64::min);
        let far = corners.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let feather = (far - near) * 0.46;
        let edge = near + sweep * (far - near + feather);
        let black = [0, 0, 0];
        cv.set_destination_out(true);
        cv.fill_rect_gradient(
            0.0,
            0.0,
            w,
            h,
            &Gradient::Linear { x0: dx * (edge - feather), y0: dy * (edge - feather), x1: dx * edge, y1: dy * edge },
            &[
                (0.0, color(black, 1.0)),
                (0.3, color(black, 0.8)),
                (0.62, color(black, 0.32)),
                (0.86, color(black, 0.07)),
                (1.0, color(black, 0.0)),
            ],
        );
        cv.set_destination_out(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// First values of `seeded(20261130)` and `seeded(1)`, from scene.ts's generator run with
    /// node (v22): `node -e '…seeded(20261130)…'`.
    #[test]
    fn generator_matches_javascript() {
        let mut r = seeded(20261130);
        let expected = [
            0.5090388669632375,
            0.4547965507954359,
            0.49726691213436425,
            0.30061579844914377,
            0.39974604779854417,
            0.5414682182017714,
            0.1602065374609083,
            0.4596045871730894,
        ];
        for e in expected {
            assert_eq!(r(), e);
        }
        let mut r = seeded(1);
        for e in [0.6270739405881613, 0.002735721180215478, 0.5274470399599522] {
            assert_eq!(r(), e);
        }
    }

    #[test]
    fn sky_is_built_from_the_seed() {
        let sky = sky();
        assert_eq!(sky.streaks.len(), 37);
        assert_eq!(sky.motes.len(), 18);
        // The first lane: (0 + 0.15 + rand() * 0.7) / 26 with the first draw.
        assert_eq!(sky.streaks[0].y, (0.15 + 0.5090388669632375 * 0.7) / 26.0);
        assert_eq!(sky.streaks[0].speed, lerp(0.2, 0.32, 0.4547965507954359));
    }

    #[test]
    fn layout_matches_intro_layout() {
        // introLayout(1280, 820) in node: unit 1.0789473684210527, centerY 291.3157894736842.
        let l = layout64(1280.0, 820.0);
        assert_eq!(l.unit, 1.0789473684210527);
        assert_eq!(l.center_y, 291.3157894736842);
        assert_eq!(l.center_x, 640.0);
        assert_eq!(l.word_baseline, 291.3157894736842 + 178.0 * 1.0789473684210527);
        let small = layout(800.0, 500.0);
        assert_eq!(small.unit, 0.7);
        assert_eq!(small.center_y, 250.0 - 77.0);
        assert_eq!(small.button_y, 173.0 + 203.0);
        assert_eq!(layout(3000.0, 2000.0).unit, 1.2);
    }

    #[test]
    fn palettes() {
        assert_eq!(palette(false).sky_top, Rgba { r: 0x01, g: 0xae, b: 0xfb, a: 1.0 });
        assert_eq!(palette(true).button_text, Rgba { r: 0x14, g: 0x3c, b: 0x9c, a: 1.0 });
        assert_eq!(palette(false).button_text.to_f32()[2], 0xe6 as f32 / 255.0);
    }

    fn frame(time: f32, exit_at: f32) -> Frame<'static> {
        Frame {
            width: 640.0,
            height: 410.0,
            dpr: 2.0,
            time,
            exit_at,
            drift: 0.0,
            pointer_x: 0.0,
            pointer_y: 0.0,
            tagline: "让邮件轻一点",
            dark: false,
        }
    }

    fn pixel(b: &Bitmap, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * b.width + x) * 4) as usize;
        [b.bgra[i], b.bgra[i + 1], b.bgra[i + 2], b.bgra[i + 3]]
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn renders_the_settled_scene() {
        let b = render(&frame(SETTLED_AT, f32::INFINITY));
        assert_eq!((b.width, b.height, b.bgra.len()), (1280, 820, 1280 * 820 * 4));
        // Opaque sky everywhere, blue at the top (#01aefb, BGRA), deeper at the bottom.
        assert!(b.bgra.chunks(4).all(|p| p[3] == 255));
        let [bl, g, r, _] = pixel(&b, 2, 1);
        assert!(bl >= 245 && (165..=180).contains(&g) && r <= 8, "{:?}", pixel(&b, 2, 1));
        let [bl, g, _, _] = pixel(&b, 2, 818);
        assert!(bl >= 225 && g <= 60, "{:?}", pixel(&b, 2, 818));
        // Paper at the letter's centre, a little below the fold.
        let l = layout(640.0, 410.0);
        let [bl, g, r, _] = pixel(&b, (l.center_x * 2.0) as u32, (l.center_y * 2.0 + 60.0) as u32);
        assert!(bl > 230 && g > 225 && r > 215, "paper {:?}", [bl, g, r]);
        // Some ink of the wordmark on its baseline row band.
        let y0 = (l.word_baseline * 2.0) as u32 - 40;
        let white = (y0..y0 + 36)
            .flat_map(|y| (500..780).map(move |x| (x, y)))
            .filter(|&(x, y)| pixel(&b, x, y)[2] > 240)
            .count();
        assert!(white > 500, "wordmark pixels {white}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_exit_clears_the_sky() {
        let start = render(&frame(3.4, 3.4));
        assert!(start.bgra.chunks(4).all(|p| p[3] == 255));
        let mid = render(&frame(3.4 + 0.5, 3.4));
        let clear = mid.bgra.chunks(4).filter(|p| p[3] == 0).count();
        assert!(clear > 0 && clear < 1280 * 820, "{clear}");
        // The wind blows from the left: the left edge clears first.
        assert_eq!(pixel(&mid, 0, 410)[3], 0);
        assert_eq!(pixel(&mid, 1279, 0)[3], 255);
        let gone = render(&frame(3.4 + EXIT_DURATION, 3.4));
        assert!(gone.bgra.iter().all(|&v| v == 0));
    }

    /// Alphas written into `rgba()` strings and the 8-bit alpha WebKit drew them with (read back
    /// from white over black with `intro-webkit --probe`).
    #[cfg(target_os = "macos")]
    #[test]
    fn colour_alphas_round_as_in_webkit() {
        let measured = [
            (0.001, 0), (0.002, 1), (0.1, 26), (0.3, 77), (0.333, 85), (0.00196078431372549, 0),
            (0.0058823529411764705, 1), (0.22941176470588234, 58), (0.2294118320240694, 58),
            (0.6725490196078432, 172), (0.5666676666666667, 145), (0.7431362549019608, 189),
            (0.8261552518152211, 211), (0.0019609803921568627, 0), (0.0019611764705882353, 1),
            (0.005882549019607844, 1), (0.6725490199999999, 172), (0.9980588235294118, 255),
            (5e-7, 0), (0.0000123, 0), (1.0, 255), (0.999, 255), (0.9999999, 255), (0.05, 13),
            (0.25, 64), (0.0734117862477022, 19), (0.34, 87),
        ];
        for (alpha, expected) in measured {
            assert_eq!(canvas::css_alpha(alpha), expected, "alpha {alpha}");
        }
        assert_eq!(canvas::css_alpha(-0.2), 0);
        assert_eq!(DAY.shadow.alpha(), 0.38);
    }

    /// The Rust side of `intro-webkit --probe`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn probe_faint_fills() {
        let mut data = vec![0u8; 64 * 4 * 4];
        for bg in [[8u8, 20, 59], [200, 100, 50]] {
            for a8 in [1u32, 2, 3, 5, 6, 10, 50, 128] {
                for layers in [1, 5] {
                    data.iter_mut().for_each(|v| *v = 0);
                    {
                        let cv = canvas::Canvas::new(64, 4).unwrap();
                        cv.begin();
                        cv.fill_rect(0.0, 0.0, 64.0, 4.0, color(bg, 1.0));
                        for _ in 0..layers {
                            cv.fill_rect(0.0, 0.0, 64.0, 4.0, color([232, 240, 255], a8 as f64 / 255.0));
                        }
                        cv.finish(&mut data);
                    }
                    let i = (2 * 64 + 8) * 4;
                    println!("rgb({}, {}, {}) a={a8} x{layers}: {} {} {}", bg[0], bg[1], bg[2], data[i + 2], data[i + 1], data[i]);
                }
            }
        }
        for alpha in [0.2294118320240694, 0.3, 0.34, 0.0734117862477022, 0.5 / 255.0, 1.5 / 255.0, 58.5 / 255.0, 76.5 / 255.0] {
            for kind in ["fill", "gradient"] {
                {
                    let cv = canvas::Canvas::new(64, 4).unwrap();
                    cv.begin();
                    cv.fill_rect(0.0, 0.0, 64.0, 4.0, color([0, 0, 0], 1.0));
                    let c = color([255, 255, 255], alpha);
                    if kind == "fill" {
                        cv.fill_rect(0.0, 0.0, 64.0, 4.0, c);
                    } else {
                        let g = canvas::Gradient::Linear { x0: 0.0, y0: 0.0, x1: 64.0, y1: 0.0 };
                        cv.fill_rect_gradient(0.0, 0.0, 64.0, 4.0, &g, &[(0.0, c), (1.0, c)]);
                    }
                    cv.finish(&mut data);
                }
                let row: Vec<u32> = (0..64).map(|x| data[(2 * 64 + x) * 4 + 2] as u32).collect();
                let (lo, hi) = (row.iter().min().unwrap(), row.iter().max().unwrap());
                println!("{kind} {alpha}: {lo}..{hi} mean {:.2}", row.iter().sum::<u32>() as f64 / 64.0);
            }
        }
    }

    /// A renderer drawing frame after frame (changing time, palette, tagline and size) gives
    /// exactly what a fresh `render` gives.
    #[test]
    fn a_renderer_draws_as_render_does() {
        // The first frame a process draws comes out a level off in a few pixels from every later
        // one, renderer or not (4 bytes of 1280x820, in the far letter's shadow); draw one first.
        let _ = render(&frame(3.4, f32::INFINITY));
        let mut renderer = Renderer::new();
        let mut bitmap = Bitmap::default();
        let steps: [(f32, f32, bool, &str, f32); 6] = [
            (3.4, f32::INFINITY, false, "让邮件轻一点", 640.0),
            (2.4, f32::INFINITY, true, "让邮件轻一点", 640.0),
            (3.6, 3.4, true, "Email, made lighter", 640.0),
            (3.4, f32::INFINITY, false, "メールを、もっと軽やかに", 500.0),
            (1.0, f32::INFINITY, false, "Email, made lighter", 500.0),
            (3.4, f32::INFINITY, false, "让邮件轻一点", 640.0),
        ];
        for (time, exit_at, dark, tagline, width) in steps {
            let mut f = frame(time, exit_at);
            f.dark = dark;
            f.tagline = tagline;
            f.width = width;
            renderer.render_into(&f, &mut bitmap);
            let fresh = render(&f);
            assert_eq!((bitmap.width, bitmap.height), (fresh.width, fresh.height));
            assert!(bitmap.bgra == fresh.bgra, "t={time} dark={dark} {tagline} {width}");
        }
    }

    #[test]
    fn size_follows_the_device_pixel_ratio() {
        let mut f = frame(0.0, f32::INFINITY);
        f.width = 100.25;
        f.height = 50.0;
        f.dpr = 2.0;
        let b = render(&f);
        assert_eq!((b.width, b.height), (201, 100));
        f.width = 0.0;
        assert_eq!(render(&f).bgra.len(), 0);
    }
}
