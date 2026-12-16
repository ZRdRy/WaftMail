//! A 2D canvas on tiny-skia with the calls the scene makes, drawing as Skia draws an HTML canvas:
//!
//! - Paths keep `float` points and fill with the non-zero rule, anti-aliased. `arcTo` and `arc`
//!   follow the canvas's definitions (Skia draws them as conics; here they are cubics, within
//!   a thousandth of a pixel at the scene's radii).
//! - Colours keep their alpha as a float, as Blink parses `rgba(…, a)`; `globalAlpha` scales
//!   every fill, stroke and shadow.
//! - Gradients interpolate unpremultiplied sRGB and pad beyond their ends.
//! - `shadowBlur` is a Gaussian of standard deviation blur / 2 (Blink's `BlurRadiusToStdDev`),
//!   approximated by three box blurs as browsers blur; its offset is in device pixels, untouched
//!   by the transform.
//! - `destination-out` takes coverage away.

use std::cell::RefCell;
use std::rc::Rc;

use tiny_skia::{
    BlendMode, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, PathBuilder, Pixmap, Point as SkPoint,
    RadialGradient, Rect, Shader, SpreadMode, Stroke, Transform,
};

/// Canvas path points and gradient points are `float`.
#[inline]
fn fl(v: f64) -> f32 {
    v as f32
}

/// A canvas colour: 8-bit sRGB channels and the alpha as Blink keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

/// The colour of the string `rgba(r, g, b, ${alpha})`, which is how the scene writes them.
pub(crate) fn color(rgb: [u8; 3], alpha: f64) -> Color {
    Color { r: rgb[0], g: rgb[1], b: rgb[2], a: css_alpha(alpha) }
}

/// The alpha of `rgba(…, ${alpha})` as Blink's CSS parser keeps it: clamped to 0–1, a `float`
/// (Skia paints with float colours, so there is no rounding to 8 bits as in WebKit on macOS).
pub(crate) fn css_alpha(alpha: f64) -> f32 {
    if alpha.is_nan() {
        0.0
    } else {
        alpha.clamp(0.0, 1.0) as f32
    }
}

impl Color {
    fn sk(self, alpha: f32) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba(
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            (self.a * alpha).clamp(0.0, 1.0),
        )
        .unwrap_or(tiny_skia::Color::TRANSPARENT)
    }
}

#[derive(Clone, Copy)]
enum Cmd {
    Move(f32, f32),
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

/// A canvas path, in user space.
pub(crate) struct Path {
    cmds: Vec<Cmd>,
    current: Option<(f32, f32)>,
    start: Option<(f32, f32)>,
}

impl Path {
    pub fn new() -> Self {
        Path { cmds: Vec::new(), current: None, start: None }
    }

    pub fn move_to(&mut self, x: f64, y: f64) {
        let p = (fl(x), fl(y));
        self.cmds.push(Cmd::Move(p.0, p.1));
        self.current = Some(p);
        self.start = Some(p);
    }

    /// `lineTo`; with no subpath yet, a `moveTo`.
    pub fn line_to(&mut self, x: f64, y: f64) {
        if self.current.is_none() {
            return self.move_to(x, y);
        }
        let p = (fl(x), fl(y));
        self.cmds.push(Cmd::Line(p.0, p.1));
        self.current = Some(p);
    }

    /// `arcTo(x1, y1, x2, y2, r)`: a line to where a circle of radius `r` touches the line from
    /// the current point to (x1, y1), then round that circle to where it touches the line from
    /// (x1, y1) to (x2, y2). A straight line to (x1, y1) when the points leave no corner.
    pub fn arc_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, r: f64) {
        let Some((x0, y0)) = self.current else {
            return self.move_to(x1, y1);
        };
        let (x0, y0) = (x0 as f64, y0 as f64);
        let (x1, y1, x2, y2, r) = (fl(x1) as f64, fl(y1) as f64, fl(x2) as f64, fl(y2) as f64, fl(r) as f64);
        let (ax, ay) = (x0 - x1, y0 - y1);
        let (bx, by) = (x2 - x1, y2 - y1);
        let (la, lb) = (ax.hypot(ay), bx.hypot(by));
        let cross = ax * by - ay * bx;
        if r <= 0.0 || la == 0.0 || lb == 0.0 || cross.abs() <= 1e-9 * la * lb {
            return self.line_to(x1, y1);
        }
        let (ua, va) = (ax / la, ay / la);
        let (ub, vb) = (bx / lb, by / lb);
        // The angle at the corner, between the two lines.
        let corner = (ua * ub + va * vb).clamp(-1.0, 1.0).acos();
        let along = r / (corner / 2.0).tan();
        let (t0x, t0y) = (x1 + ua * along, y1 + va * along);
        let (t1x, t1y) = (x1 + ub * along, y1 + vb * along);
        let (mx, my) = (ua + ub, va + vb);
        let ml = mx.hypot(my);
        let to_centre = r / (corner / 2.0).sin();
        let (cx, cy) = (x1 + mx / ml * to_centre, y1 + my / ml * to_centre);
        let from = (t0y - cy).atan2(t0x - cx);
        let to = (t1y - cy).atan2(t1x - cx);
        let mut sweep = to - from;
        while sweep > std::f64::consts::PI {
            sweep -= std::f64::consts::TAU;
        }
        while sweep < -std::f64::consts::PI {
            sweep += std::f64::consts::TAU;
        }
        self.line_to(t0x, t0y);
        self.arc_segments(cx, cy, r, from, sweep);
    }

    /// A whole circle, as `arc(x, y, r, 0, 2π)`: joined by a line to the path so far.
    pub fn circle(&mut self, x: f64, y: f64, r: f64) {
        let (x, y, r) = (fl(x) as f64, fl(y) as f64, fl(r) as f64);
        self.line_to(x + r, y);
        self.arc_segments(x, y, r, 0.0, std::f64::consts::TAU);
    }

    pub fn close(&mut self) {
        if self.current.is_some() {
            self.cmds.push(Cmd::Close);
            self.current = self.start;
        }
    }

    /// The arc of the circle at (cx, cy) from angle `from` through `sweep`, as cubics of at most
    /// a quarter turn, from the current point (which is the arc's start).
    fn arc_segments(&mut self, cx: f64, cy: f64, r: f64, from: f64, sweep: f64) {
        let n = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
        let step = sweep / n as f64;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        let mut a = from;
        for _ in 0..n {
            let b = a + step;
            let (sa, ca) = a.sin_cos();
            let (sb, cb) = b.sin_cos();
            let (p0x, p0y) = (cx + r * ca, cy + r * sa);
            let (p3x, p3y) = (cx + r * cb, cy + r * sb);
            let c1 = (p0x - k * r * sa, p0y + k * r * ca);
            let c2 = (p3x + k * r * sb, p3y - k * r * cb);
            self.cmds.push(Cmd::Cubic(fl(c1.0), fl(c1.1), fl(c2.0), fl(c2.1), fl(p3x), fl(p3y)));
            self.current = Some((fl(p3x), fl(p3y)));
            a = b;
        }
    }

    fn build(&self) -> Option<tiny_skia::Path> {
        let mut pb = PathBuilder::new();
        for &cmd in &self.cmds {
            match cmd {
                Cmd::Move(x, y) => pb.move_to(x, y),
                Cmd::Line(x, y) => pb.line_to(x, y),
                Cmd::Cubic(a, b, c, d, e, f) => pb.cubic_to(a, b, c, d, e, f),
                Cmd::Close => pb.close(),
            }
        }
        pb.finish()
    }
}

/// A gradient's colour stops (offset, colour), as `addColorStop` gives them.
pub(crate) type Stops<'a> = &'a [(f64, Color)];

pub(crate) enum Gradient {
    Linear { x0: f64, y0: f64, x1: f64, y1: f64 },
    Radial { x0: f64, y0: f64, r0: f64, x1: f64, y1: f64, r1: f64 },
}

/// A drop shadow in device pixels, as the canvas's `shadow*` attributes give it.
pub(crate) struct Shadow {
    pub offset_x: f64,
    pub offset_y: f64,
    pub blur: f64,
    pub color: Color,
}

#[derive(Clone)]
struct State {
    transform: Transform,
    alpha: f32,
    destination_out: bool,
    round: bool,
    clip: Option<Rc<Mask>>,
}

impl Default for State {
    fn default() -> Self {
        State { transform: Transform::identity(), alpha: 1.0, destination_out: false, round: false, clip: None }
    }
}

/// A drawing surface the size of the canvas, kept from frame to frame.
pub(crate) struct Canvas {
    pixmap: RefCell<Pixmap>,
    state: RefCell<State>,
    saved: RefCell<Vec<State>>,
    width: usize,
    height: usize,
}

impl Canvas {
    /// A transparent canvas of `width` by `height` pixels, y growing down.
    pub fn new(width: usize, height: usize) -> Option<Canvas> {
        let pixmap = Pixmap::new(u32::try_from(width).ok()?, u32::try_from(height).ok()?)?;
        Some(Canvas {
            pixmap: RefCell::new(pixmap),
            state: RefCell::new(State::default()),
            saved: RefCell::new(Vec::new()),
            width,
            height,
        })
    }

    // Used where this is the backend; on macOS it is only built for the comparison test.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Starts a frame: everything transparent, the drawing state as new.
    pub fn begin(&self) {
        self.pixmap.borrow_mut().fill(tiny_skia::Color::TRANSPARENT);
        *self.state.borrow_mut() = State::default();
        self.saved.borrow_mut().clear();
    }

    /// Ends the frame and copies its pixels (premultiplied BGRA, `width * 4` per row, top row
    /// first) into `out`.
    pub fn finish(&self, out: &mut [u8]) {
        let pixmap = self.pixmap.borrow();
        let data = pixmap.data();
        assert!(out.len() >= data.len());
        for (to, from) in out.chunks_exact_mut(4).zip(data.chunks_exact(4)) {
            to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
        }
    }

    pub fn save(&self) {
        let state = self.state.borrow().clone();
        self.saved.borrow_mut().push(state);
    }

    pub fn restore(&self) {
        if let Some(state) = self.saved.borrow_mut().pop() {
            *self.state.borrow_mut() = state;
        }
    }

    /// `ctx.transform(a, b, c, d, e, f)`.
    pub fn transform(&self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) {
        let mut state = self.state.borrow_mut();
        state.transform = state.transform.pre_concat(Transform::from_row(fl(a), fl(b), fl(c), fl(d), fl(e), fl(f)));
    }

    pub fn translate(&self, x: f64, y: f64) {
        self.transform(1.0, 0.0, 0.0, 1.0, x, y);
    }

    pub fn rotate(&self, angle: f64) {
        let (s, c) = angle.sin_cos();
        self.transform(c, s, -s, c, 0.0, 0.0);
    }

    pub fn scale(&self, x: f64, y: f64) {
        self.transform(x, 0.0, 0.0, y, 0.0, 0.0);
    }

    pub fn set_global_alpha(&self, alpha: f64) {
        if (0.0..=1.0).contains(&alpha) {
            self.state.borrow_mut().alpha = alpha as f32;
        }
    }

    /// `globalCompositeOperation`: "source-over" or "destination-out".
    pub fn set_destination_out(&self, on: bool) {
        self.state.borrow_mut().destination_out = on;
    }

    /// `lineCap = lineJoin = "round"`.
    pub fn set_round_lines(&self) {
        self.state.borrow_mut().round = true;
    }

    fn rect_path(x: f64, y: f64, w: f64, h: f64) -> Option<tiny_skia::Path> {
        Rect::from_xywh(fl(x), fl(y), fl(w), fl(h)).map(PathBuilder::from_rect)
    }

    fn paint<'a>(state: &State, shader: Shader<'a>) -> Paint<'a> {
        Paint {
            shader,
            blend_mode: if state.destination_out { BlendMode::DestinationOut } else { BlendMode::SourceOver },
            anti_alias: true,
            ..Paint::default()
        }
    }

    fn shader(gradient: &Gradient, stops: Stops, alpha: f32) -> Option<Shader<'static>> {
        let stops: Vec<GradientStop> = stops.iter().map(|&(offset, c)| GradientStop::new(offset as f32, c.sk(alpha))).collect();
        match *gradient {
            Gradient::Linear { x0, y0, x1, y1 } => LinearGradient::new(
                SkPoint::from_xy(fl(x0), fl(y0)),
                SkPoint::from_xy(fl(x1), fl(y1)),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ),
            Gradient::Radial { x0, y0, r0, x1, y1, r1 } => RadialGradient::new(
                SkPoint::from_xy(fl(x0), fl(y0)),
                fl(r0),
                SkPoint::from_xy(fl(x1), fl(y1)),
                fl(r1),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ),
        }
    }

    fn fill(&self, path: &tiny_skia::Path, shader: Shader, transform: Option<Transform>) {
        let state = self.state.borrow();
        let paint = Self::paint(&state, shader);
        let transform = transform.unwrap_or(state.transform);
        self.pixmap.borrow_mut().fill_path(path, &paint, FillRule::Winding, transform, state.clip.as_deref());
    }

    /// `fillRect` with a solid colour.
    pub fn fill_rect(&self, x: f64, y: f64, w: f64, h: f64, color: Color) {
        let Some(path) = Self::rect_path(x, y, w, h) else { return };
        let alpha = self.state.borrow().alpha;
        self.fill(&path, Shader::SolidColor(color.sk(alpha)), None);
    }

    /// `fillRect` with a gradient.
    pub fn fill_rect_gradient(&self, x: f64, y: f64, w: f64, h: f64, gradient: &Gradient, stops: Stops) {
        let Some(path) = Self::rect_path(x, y, w, h) else { return };
        let alpha = self.state.borrow().alpha;
        if let Some(shader) = Self::shader(gradient, stops, alpha) {
            self.fill(&path, shader, None);
        }
    }

    /// `fill()` with a solid colour (non-zero winding).
    pub fn fill_path(&self, path: &Path, color: Color) {
        let Some(path) = path.build() else { return };
        let alpha = self.state.borrow().alpha;
        self.fill(&path, Shader::SolidColor(color.sk(alpha)), None);
    }

    /// `fill()` with a gradient, and optionally a shadow under it.
    pub fn fill_path_gradient(&self, path: &Path, gradient: &Gradient, stops: Stops, shadow: Option<&Shadow>) {
        let Some(path) = path.build() else { return };
        if let Some(shadow) = shadow {
            self.cast_shadow(&path, shadow);
        }
        let alpha = self.state.borrow().alpha;
        if let Some(shader) = Self::shader(gradient, stops, alpha) {
            self.fill(&path, shader, None);
        }
    }

    fn stroke_with(&self, path: &Path, shader: Shader, width: f64) {
        let Some(path) = path.build() else { return };
        let state = self.state.borrow();
        let stroke = Stroke {
            width: fl(width),
            line_cap: if state.round { LineCap::Round } else { LineCap::Butt },
            line_join: if state.round { LineJoin::Round } else { LineJoin::Miter },
            ..Stroke::default()
        };
        let paint = Self::paint(&state, shader);
        self.pixmap.borrow_mut().stroke_path(&path, &paint, &stroke, state.transform, state.clip.as_deref());
    }

    /// `stroke()` with a solid colour, at `lineWidth` = `width`.
    pub fn stroke_path(&self, path: &Path, color: Color, width: f64) {
        let alpha = self.state.borrow().alpha;
        self.stroke_with(path, Shader::SolidColor(color.sk(alpha)), width);
    }

    /// `stroke()` with a gradient.
    pub fn stroke_path_gradient(&self, path: &Path, gradient: &Gradient, stops: Stops, width: f64) {
        let alpha = self.state.borrow().alpha;
        if let Some(shader) = Self::shader(gradient, stops, alpha) {
            self.stroke_with(path, shader, width);
        }
    }

    /// `clip()` (non-zero winding), within the clip already set.
    pub fn clip(&self, path: &Path) {
        let Some(path) = path.build() else { return };
        let mut state = self.state.borrow_mut();
        let mask = match state.clip.as_deref() {
            Some(clip) => {
                let mut mask = clip.clone();
                mask.intersect_path(&path, FillRule::Winding, true, state.transform);
                mask
            }
            None => {
                let Some(mut mask) = Mask::new(self.width as u32, self.height as u32) else { return };
                mask.fill_path(&path, FillRule::Winding, true, state.transform);
                mask
            }
        };
        state.clip = Some(Rc::new(mask));
    }

    /// Fills a glyph's outline (pixels, y down, its origin at 0, 0) with its origin at (x, y) in
    /// user space.
    pub(crate) fn fill_glyph(&self, outline: &tiny_skia::Path, x: f64, y: f64, color: Color, embolden: f32) {
        let state = self.state.borrow();
        let paint = Self::paint(&state, Shader::SolidColor(color.sk(state.alpha)));
        let transform = state.transform.pre_translate(fl(x), fl(y));
        let mut pixmap = self.pixmap.borrow_mut();
        pixmap.fill_path(outline, &paint, FillRule::Winding, transform, state.clip.as_deref());
        if embolden > 0.0 {
            // Skia's fake bold: the outline stroked as well as filled.
            let stroke = Stroke { width: embolden, line_join: LineJoin::Miter, ..Stroke::default() };
            pixmap.stroke_path(outline, &paint, &stroke, transform, state.clip.as_deref());
        }
    }

    /// The shadow `path` casts with the current transform: its coverage, offset and blurred,
    /// in the shadow's colour (times `globalAlpha`), under the clip.
    fn cast_shadow(&self, path: &tiny_skia::Path, shadow: &Shadow) {
        let state = self.state.borrow();
        let color = shadow.color.sk(state.alpha);
        if color.alpha() <= 0.0 {
            return;
        }
        let offset = Transform::from_translate(fl(shadow.offset_x), fl(shadow.offset_y));
        let Some(device) = path.clone().transform(offset.pre_concat(state.transform)) else { return };
        let sigma = (shadow.blur / 2.0) as f32;
        let margin = (3.0 * sigma).ceil() as i64 + 2;
        let b = device.bounds();
        let x0 = (b.left().floor() as i64 - margin).max(0);
        let y0 = (b.top().floor() as i64 - margin).max(0);
        let x1 = (b.right().ceil() as i64 + margin).min(self.width as i64);
        let y1 = (b.bottom().ceil() as i64 + margin).min(self.height as i64);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        // Coverage over a margin wider than the blur reaches, so its edges blur in from nothing.
        let (ex0, ey0) = (b.left().floor() as i64 - margin, b.top().floor() as i64 - margin);
        let (ew, eh) = ((b.right().ceil() as i64 + margin - ex0) as usize, (b.bottom().ceil() as i64 + margin - ey0) as usize);
        let Some(mut coverage) = Mask::new(ew as u32, eh as u32) else { return };
        coverage.fill_path(&device, FillRule::Winding, true, Transform::from_translate(-(ex0 as f32), -(ey0 as f32)));
        let mut values: Vec<f32> = coverage.data().iter().map(|&v| v as f32 / 255.0).collect();
        blur(&mut values, ew, eh, sigma);

        let premultiplied = color.premultiply();
        let src = [premultiplied.red(), premultiplied.green(), premultiplied.blue(), premultiplied.alpha()];
        let width = self.width;
        let clip = state.clip.as_deref().map(|m| m.data());
        let mut pixmap = self.pixmap.borrow_mut();
        let data = pixmap.data_mut();
        for y in y0..y1 {
            let row = (y - ey0) as usize * ew;
            for x in x0..x1 {
                let mut a = values[row + (x - ex0) as usize];
                if let Some(clip) = clip {
                    a *= clip[y as usize * width + x as usize] as f32 / 255.0;
                }
                if a <= 0.0 {
                    continue;
                }
                let i = (y as usize * width + x as usize) * 4;
                let px = &mut data[i..i + 4];
                if state.destination_out {
                    let keep = 1.0 - src[3] * a;
                    for v in px.iter_mut() {
                        *v = (*v as f32 * keep).round() as u8;
                    }
                } else {
                    let keep = 1.0 - src[3] * a;
                    for (c, v) in px.iter_mut().enumerate() {
                        *v = (src[c] * a * 255.0 + *v as f32 * keep).round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
}

/// A Gaussian blur of standard deviation `sigma` over `values` (`width` by `height`), as three
/// box blurs each way (the approximation of the Filter Effects spec, which Skia and WebKit use
/// for large blurs).
fn blur(values: &mut [f32], width: usize, height: usize, sigma: f32) {
    if sigma <= 0.0 {
        return;
    }
    let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor() as usize;
    if d < 1 {
        return;
    }
    // (size, reach left, reach right) of each pass.
    let passes: [(usize, usize, usize); 3] = if d % 2 == 1 {
        let h = (d - 1) / 2;
        [(d, h, h), (d, h, h), (d, h, h)]
    } else {
        let h = d / 2;
        [(d, h, h - 1), (d, h - 1, h), (d + 1, h, h)]
    };
    let mut line = Vec::new();
    for &(size, left, right) in &passes {
        for y in 0..height {
            let row = &mut values[y * width..(y + 1) * width];
            box_pass(row, 1, width, size, left, right, &mut line);
        }
    }
    for &(size, left, right) in &passes {
        for x in 0..width {
            box_pass(&mut values[x..], width, height, size, left, right, &mut line);
        }
    }
}

/// One box blur over `count` values `stride` apart, starting at `values[0]`.
fn box_pass(values: &mut [f32], stride: usize, count: usize, size: usize, left: usize, right: usize, line: &mut Vec<f32>) {
    line.clear();
    line.extend((0..count).map(|i| values[i * stride]));
    let at = |i: isize| if i < 0 || i as usize >= count { 0.0 } else { line[i as usize] };
    let mut sum: f32 = (-(left as isize)..=right as isize).map(at).sum();
    for i in 0..count {
        values[i * stride] = sum / size as f32;
        let i = i as isize;
        sum += at(i + right as isize + 1) - at(i - left as isize);
    }
}
