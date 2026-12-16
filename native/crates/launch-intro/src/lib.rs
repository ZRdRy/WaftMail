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
//! Elsewhere it is drawn with tiny-skia and the system's own fonts (`skia/`), as Chromium's
//! canvas draws it on Windows (WebView2) and WebKitGTK's on Linux: the same paths, gradients,
//! blurred shadow and compositing, the text in the fonts those engines pick from the scene's
//! font lists. macOS builds that canvas for its tests too.

#[cfg(target_os = "macos")]
mod canvas;
#[cfg(target_os = "macos")]
mod text;
#[cfg(any(not(target_os = "macos"), test))]
mod skia;

/// The scene drawn with Core Graphics.
#[cfg(target_os = "macos")]
mod scene_cg {
    use super::*;
    use crate::canvas::{self, color, Canvas, Gradient, Path, Shadow};
    use crate::text;
    include!("draw.rs");
}

/// The scene drawn with tiny-skia.
#[cfg(any(not(target_os = "macos"), test))]
mod scene_skia {
    use super::*;
    use crate::skia::canvas::{self, color, Canvas, Gradient, Path, Shadow};
    use crate::skia::text;
    include!("draw.rs");
}

#[cfg(target_os = "macos")]
use {canvas as backend, scene_cg as scene, text as backend_text};
#[cfg(not(target_os = "macos"))]
use {scene_skia as scene, skia::canvas as backend, skia::text as backend_text};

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

/// Reads the system's font list where the scene sets its text in it (Windows and Linux), so the
/// first frame doesn't wait for it. Call it from a background thread; nothing to do on macOS.
pub fn warm_up() {
    #[cfg(not(target_os = "macos"))]
    skia::text::warm_up();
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
    canvas: Option<backend::Canvas>,
    text: backend_text::TextCache,
}

// SAFETY: the Core Graphics and Core Text objects (or the tiny-skia canvas) a renderer holds
// are its own and are only used through `&mut self`, so from one thread at a time.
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
        let (w, h) = (width as usize, height as usize);
        if self.canvas.as_ref().map(|c| c.size()) != Some((w, h)) {
            self.canvas = None;
            self.canvas = backend::Canvas::new(w, h);
        }
        if let Some(cv) = &self.canvas {
            cv.begin();
            scene::draw(cv, frame, &mut self.text);
            cv.finish(&mut bitmap.bgra);
            return;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::canvas::color;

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

    /// The frame drawn with the tiny-skia canvas Windows and Linux use.
    #[cfg(target_os = "macos")]
    fn render_skia(frame: &Frame) -> Bitmap {
        let size = |v: f32| js_round(v as f64 * frame.dpr as f64) as usize;
        let (w, h) = (size(frame.width), size(frame.height));
        let cv = skia::canvas::Canvas::new(w, h).unwrap();
        let mut text = skia::text::TextCache::default();
        cv.begin();
        scene_skia::draw(&cv, frame, &mut text);
        let mut bitmap = Bitmap { width: w as u32, height: h as u32, bgra: vec![0; w * h * 4] };
        cv.finish(&mut bitmap.bgra);
        bitmap
    }

    /// The tiny-skia canvas draws the scene as Core Graphics does, apart from the text (set in
    /// other fonts there) and anti-aliasing: outside the wordmark and the tagline, at a few
    /// moments of the scene in both palettes, nearly every pixel is within a few levels.
    /// `WAFT_INTRO_SKIA_OUT=<dir>` writes both renders as PNGs.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_skia_canvas_draws_as_core_graphics_does() {
        let out = std::env::var_os("WAFT_INTRO_SKIA_OUT").map(std::path::PathBuf::from);
        for (time, exit_at, dark) in [(1.0, f32::INFINITY, false), (SETTLED_AT, f32::INFINITY, false), (SETTLED_AT, f32::INFINITY, true), (3.8, 3.4, false)] {
            let mut f = frame(time, exit_at);
            f.dark = dark;
            f.tagline = "";
            let cg = render(&f);
            let sk = render_skia(&f);
            assert_eq!((cg.width, cg.height), (sk.width, sk.height));
            let l = layout(f.width, f.height);
            // The wordmark's band, in device pixels.
            let (top, bottom) = (((l.word_baseline - 60.0) * 2.0) as u32, ((l.word_baseline + 30.0) * 2.0) as u32);
            let (mut compared, mut off, mut worst) = (0usize, 0usize, 0u8);
            for y in (0..cg.height).filter(|y| *y < top || *y > bottom) {
                for x in 0..cg.width {
                    let (a, b) = (pixel(&cg, x, y), pixel(&sk, x, y));
                    let d = (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap();
                    compared += 1;
                    worst = worst.max(d);
                    if d > 6 {
                        off += 1;
                    }
                }
            }
            if let Some(dir) = &out {
                std::fs::create_dir_all(dir).unwrap();
                for (name, b) in [("cg", &cg), ("skia", &sk)] {
                    let mut rgba: Vec<u8> = b.bgra.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
                    let pixmap = tiny_skia::Pixmap::from_vec(std::mem::take(&mut rgba), tiny_skia::IntSize::from_wh(b.width, b.height).unwrap()).unwrap();
                    pixmap.save_png(dir.join(format!("{name}-{time}-{dark}.png"))).unwrap();
                }
            }
            let share = off as f64 / compared as f64;
            println!("t={time} exit={exit_at} dark={dark}: {:.3}% of pixels more than 6 levels off, worst {worst}", share * 100.0);
            assert!(share < 0.01, "t={time} dark={dark}: {:.3}% off", share * 100.0);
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
