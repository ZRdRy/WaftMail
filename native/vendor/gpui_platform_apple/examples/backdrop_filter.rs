//! WAFTMAIL: renders the scene `scripts/compare-backdrop-filter.sh` compares with WebKit, and
//! times backdrop filters on the GPU. Not part of the published crate: `scripts/test-vendor.sh`
//! builds it in its copy of this crate, with the `test-support` and `bench-support` features.
//!
//! ```text
//! backdrop_filter render <base.png> <out.png> <scale> [--plain] [--nested]
//! backdrop_filter bench <base.png> <scale> [frames]
//! ```
//!
//! `base.png` is the page beneath the filters, as WebKit drew it (800 by 600 CSS pixels at
//! `scale`), so that only the filters differ. `render` paints, over it, a full-window scrim
//! (`rgba(0,0,0,.3)`, `backdrop-filter: blur(4px)`) and a centred panel 400 by 300 with 16
//! pixel corners (`rgba(255,255,255,.84)`, `backdrop-filter: blur(22px) saturate(165%)`), with
//! GPUI's elements. `--plain` leaves out the filters, `--nested` puts the panel in the scrim.
//! `bench` draws the same scene `frames` times without the filters, with them, and with the
//! panel in the scrim, and prints the GPU time of a frame.

use std::{borrow::Cow, sync::Arc};

use anyhow::{Context as _, Result, bail};
use gpui::{
    AppContext as _, AtlasKey, Backdrop, Bounds, ContentMask, Context, Corners, DevicePixels,
    HeadlessAppContext, Hsla, IntoElement, NoopTextSystem, ObjectFit, ParentElement as _,
    PlatformHeadlessRenderer, PolychromeSprite, Render, RenderImage, RenderImageParams,
    ScaledPixels, Scene, Styled as _, StyledImage as _, Window, black, div, img, point, px, size,
    white,
};
use gpui_platform_apple::metal_renderer::MetalHeadlessRenderer;
use smallvec::SmallVec;

const WIDTH: f32 = 800.;
const HEIGHT: f32 = 600.;
const PANEL: (f32, f32, f32, f32) = (200., 150., 400., 300.);
const PANEL_RADIUS: f32 = 16.;
const SCRIM_BLUR: f32 = 4.;
const PANEL_BLUR: f32 = 22.;
const PANEL_SATURATION: f32 = 1.65;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("render") if args.len() >= 4 => render(
            &args[1],
            &args[2],
            args[3].parse().context("scale")?,
            args.iter().any(|arg| arg == "--plain"),
            args.iter().any(|arg| arg == "--nested"),
        ),
        Some("bench") if args.len() >= 3 => bench(
            &args[1],
            args[2].parse().context("scale")?,
            args.get(3)
                .map_or(Ok(300), |frames| frames.parse())
                .context("frames")?,
        ),
        _ => bail!(
            "usage: backdrop_filter render <base.png> <out.png> <scale> [--plain] [--nested]\n       backdrop_filter bench <base.png> <scale> [frames]"
        ),
    }
}

/// The PNG at `path` as GPUI's images hold it (BGRA).
fn load_image(path: &str) -> Result<Arc<RenderImage>> {
    let mut image = image::open(path)
        .with_context(|| format!("reading {path}"))?
        .to_rgba8();
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(RenderImage::new(SmallVec::from_elem(
        image::Frame::new(image),
        1,
    ))))
}

struct FilterScene {
    base: Arc<RenderImage>,
    filtered: bool,
    nested: bool,
}

impl Render for FilterScene {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (left, top, width, height) = PANEL;
        let mut panel = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .rounded(px(PANEL_RADIUS))
            .bg(white().opacity(0.84));
        let mut scrim = div()
            .absolute()
            .left_0()
            .top_0()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .bg(black().opacity(0.3));
        if self.filtered {
            panel = panel
                .backdrop_blur(px(PANEL_BLUR))
                .backdrop_saturate(PANEL_SATURATION);
            scrim = scrim.backdrop_blur(px(SCRIM_BLUR));
        }
        let base = img(self.base.clone())
            .absolute()
            .left_0()
            .top_0()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .object_fit(ObjectFit::Fill);
        let root = div().size_full().relative().child(base);
        if self.nested {
            root.child(scrim.child(panel))
        } else {
            root.child(scrim).child(panel)
        }
    }
}

fn render(base: &str, out: &str, scale: f32, plain: bool, nested: bool) -> Result<()> {
    let base = load_image(base)?;
    let mut cx = HeadlessAppContext::with_platform(
        // The scene has no text.
        Arc::new(NoopTextSystem),
        Arc::new(()),
        || {
            Ok(Some(
                Box::new(MetalHeadlessRenderer::new()?) as Box<dyn PlatformHeadlessRenderer>
            ))
        },
    );
    let window = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, cx| {
        cx.new(|_| FilterScene {
            base,
            filtered: !plain,
            nested,
        })
    })?;
    cx.simulate_window_scale_factor_change(window.into(), scale);
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })?;
    cx.run_until_parked();
    let image = cx.capture_screenshot(window.into())?;
    image.save(out).with_context(|| format!("writing {out}"))?;
    Ok(())
}

/// The scene of `render`, built directly so that it can be drawn by a renderer of our own.
#[derive(Clone, Copy, PartialEq)]
enum Filters {
    None,
    Sibling,
    Nested,
}

fn bench_scene(
    renderer: &MetalHeadlessRenderer,
    base: &RenderImage,
    scale: f32,
    filters: Filters,
) -> Result<Scene> {
    let filtered = filters != Filters::None;
    let device = |x: f32, y: f32, width: f32, height: f32| Bounds {
        origin: point(ScaledPixels(x * scale), ScaledPixels(y * scale)),
        size: size(ScaledPixels(width * scale), ScaledPixels(height * scale)),
    };
    let window = device(0., 0., WIDTH, HEIGHT);
    let mask = ContentMask { bounds: window };
    let tile = renderer
        .sprite_atlas()
        .get_or_insert_with(
            AtlasKey::Image(RenderImageParams {
                image_id: base.id,
                frame_index: 0,
            }),
            &mut || {
                Ok(Some((
                    base.size(0),
                    Cow::Borrowed(base.as_bytes(0).unwrap()),
                )))
            },
        )?
        .context("inserting the base image")?;

    let mut scene = Scene::default();
    scene.insert_primitive(PolychromeSprite {
        order: 0,
        pad: 0,
        tile,
        grayscale: false.into(),
        opacity: 1.,
        bounds: window,
        content_mask: mask,
        corner_radii: Corners::default(),
    });
    let quad = |bounds: Bounds<ScaledPixels>, color: Hsla, radius: f32| gpui::Quad {
        bounds,
        content_mask: mask,
        background: color.into(),
        corner_radii: Corners::all(ScaledPixels(radius * scale)),
        ..Default::default()
    };
    let backdrop =
        |bounds: Bounds<ScaledPixels>, blur: f32, saturation: f32, radius: f32| Backdrop {
            order: 0,
            composite_order: 0,
            bounds,
            content_mask: mask,
            corner_radii: Corners::all(ScaledPixels(radius * scale)),
            blur_radius: ScaledPixels(blur * scale),
            saturation,
            opacity: 1.,
            root_order: None,
        };
    // As `render` paints them: each element's backdrop, then its background, then (if
    // nested) the panel in the scrim's Backdrop Root.
    if filtered {
        scene.start_backdrop(backdrop(window, SCRIM_BLUR, 1., 0.));
        scene.end_backdrop();
    }
    scene.insert_primitive(quad(window, black().opacity(0.3), 0.));
    if filters == Filters::Sibling {
        scene.end_backdrop_root();
    }
    let (left, top, width, height) = PANEL;
    let panel = device(left, top, width, height);
    if filtered {
        scene.start_backdrop(backdrop(panel, PANEL_BLUR, PANEL_SATURATION, PANEL_RADIUS));
        scene.end_backdrop();
    }
    scene.insert_primitive(quad(panel, white().opacity(0.84), PANEL_RADIUS));
    if filtered {
        scene.end_backdrop_root();
    }
    if filters == Filters::Nested {
        scene.end_backdrop_root();
    }
    scene.finish();
    Ok(scene)
}

fn bench(base: &str, scale: f32, frames: usize) -> Result<()> {
    let base = load_image(base)?;
    let mut renderer = MetalHeadlessRenderer::new()?;
    let device_size: gpui::Size<DevicePixels> = size(
        DevicePixels((WIDTH * scale).round() as i32),
        DevicePixels((HEIGHT * scale).round() as i32),
    );
    use Filters::*;
    for filters in [None, Sibling, Nested, None, Sibling, Nested] {
        let scene = bench_scene(&renderer, &base, scale, filters)?;
        // Warm up: pipelines, textures, the instance buffer.
        for _ in 0..20 {
            renderer.render_scene(&scene, device_size)?;
        }
        renderer.take_gpu_stats()?;
        let mut times = Vec::with_capacity(frames);
        for _ in 0..frames {
            objc2::rc::autoreleasepool(|_| renderer.render_scene(&scene, device_size))?;
            // One frame at a time: a frame's GPU time spans other frames' work while they
            // overlap.
            times.extend(renderer.take_gpu_stats()?.frame_times);
        }
        times.sort();
        let millis = |index: usize| times[index.min(times.len() - 1)].as_secs_f64() * 1000.;
        println!(
            "{}x {}: {} frames, GPU median {:.3} ms, p90 {:.3} ms, min {:.3} ms",
            scale,
            match filters {
                None => "without backdrop filters",
                Sibling => "with backdrop filters",
                Nested => "with backdrop filters, panel in the scrim",
            },
            times.len(),
            millis(times.len() / 2),
            millis(times.len() * 9 / 10),
            millis(0),
        );
    }
    Ok(())
}
