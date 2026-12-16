//! Draws the frames listed by scripts/intro-reference.mjs (frames.tsv) with the Rust port and
//! writes them as PNGs, for comparison with WebKit's canvas (scripts/intro-webkit.swift); or
//! times the renderer.
//!
//!   cargo run --release -p waftmail-launch-intro --example frames -- <frames.tsv> <out-dir> [filter]
//!   cargo run --release -p waftmail-launch-intro --example frames -- --bench <frames.tsv> [rounds] [filter]
//!
//! frames.tsv: name width height dpr time exitAt|inf drift pointerX pointerY dark(0|1) tagline
//!
//! The PNGs are drawn by one `Renderer` in turn, as an animation draws them, and each is checked
//! against a fresh `render` of the same frame.

use std::time::Instant;
use waftmail_launch_intro::{render, Bitmap, Frame, Renderer};

struct Spec {
    name: String,
    width: f32,
    height: f32,
    dpr: f32,
    time: f32,
    exit_at: f32,
    drift: f32,
    pointer_x: f32,
    pointer_y: f32,
    dark: bool,
    tagline: String,
}

impl Spec {
    fn frame(&self) -> Frame<'_> {
        Frame {
            width: self.width,
            height: self.height,
            dpr: self.dpr,
            time: self.time,
            exit_at: self.exit_at,
            drift: self.drift,
            pointer_x: self.pointer_x,
            pointer_y: self.pointer_y,
            tagline: &self.tagline,
            dark: self.dark,
        }
    }
}

fn read_frames(path: &str, filter: Option<&str>) -> Vec<Spec> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let number = |s: &str| if s == "inf" { f32::INFINITY } else { s.parse::<f32>().expect(s) };
    text.lines()
        .filter_map(|line| {
            let c: Vec<&str> = line.split('\t').collect();
            (c.len() == 11).then(|| Spec {
                name: c[0].to_string(),
                width: number(c[1]),
                height: number(c[2]),
                dpr: number(c[3]),
                time: number(c[4]),
                exit_at: number(c[5]),
                drift: number(c[6]),
                pointer_x: number(c[7]),
                pointer_y: number(c[8]),
                dark: c[9] == "1",
                tagline: c[10].to_string(),
            })
        })
        .filter(|s| filter.is_none_or(|f| s.name.contains(f)))
        .collect()
}

#[cfg(target_os = "macos")]
mod png {
    //! PNG through ImageIO (`CGImageDestination`), tagged sRGB like WebKit's `toDataURL`.
    use core_foundation::base::{CFRelease, TCFType};
    use core_foundation::string::CFString;
    use core_foundation::url::CFURL;
    use std::ffi::c_void;
    type Ref = *mut c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGColorSpaceSRGB: Ref;
        fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
        fn CGColorSpaceRelease(space: Ref);
        fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
        fn CGBitmapContextCreateImage(c: Ref) -> Ref;
        fn CGContextRelease(c: Ref);
        fn CGImageRelease(image: Ref);
    }
    #[link(name = "ImageIO", kind = "framework")]
    unsafe extern "C" {
        fn CGImageDestinationCreateWithURL(url: Ref, kind: Ref, count: usize, options: Ref) -> Ref;
        fn CGImageDestinationAddImage(dest: Ref, image: Ref, properties: Ref);
        fn CGImageDestinationFinalize(dest: Ref) -> bool;
    }

    pub fn write(bitmap: &mut super::Bitmap, path: &std::path::Path) -> bool {
        unsafe {
            let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let ctx = CGBitmapContextCreate(
                bitmap.bgra.as_mut_ptr().cast(),
                bitmap.width as usize,
                bitmap.height as usize,
                8,
                bitmap.width as usize * 4,
                space,
                2 | (2 << 12),
            );
            let image = CGBitmapContextCreateImage(ctx);
            let url = CFURL::from_path(path, false).expect("url");
            let kind = CFString::from_static_string("public.png");
            let dest = CGImageDestinationCreateWithURL(
                url.as_concrete_TypeRef() as Ref,
                kind.as_concrete_TypeRef() as Ref,
                1,
                std::ptr::null_mut(),
            );
            CGImageDestinationAddImage(dest, image, std::ptr::null_mut());
            let ok = CGImageDestinationFinalize(dest);
            CFRelease(dest as _);
            CGImageRelease(image);
            CGContextRelease(ctx);
            CGColorSpaceRelease(space);
            ok
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--bench") {
        let frames = read_frames(&args[1], args.get(3).map(String::as_str));
        let rounds: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(30);
        let mut bitmap = Bitmap::default();
        let mut renderer = Renderer::new();
        println!(
            "{:<26} {:>8} {:>8} {:>8} {:>8}   (ms, {rounds} rounds; Renderer::render_into, then render)",
            "frame", "median", "min", "max", "fresh"
        );
        for spec in &frames {
            let frame = spec.frame();
            renderer.render_into(&frame, &mut bitmap); // warm up: surface, fonts, sky
            let mut times: Vec<f64> = (0..rounds)
                .map(|_| {
                    let start = Instant::now();
                    renderer.render_into(&frame, &mut bitmap);
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let mut fresh: Vec<f64> = (0..rounds.min(10))
                .map(|_| {
                    let start = Instant::now();
                    let b = render(&frame);
                    let ms = start.elapsed().as_secs_f64() * 1000.0;
                    drop(b);
                    ms
                })
                .collect();
            fresh.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!(
                "{:<26} {:>8.2} {:>8.2} {:>8.2} {:>8.2}",
                spec.name,
                times[times.len() / 2],
                times[0],
                times[times.len() - 1],
                fresh[fresh.len() / 2]
            );
        }
        return;
    }
    let (Some(tsv), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!("usage: frames <frames.tsv> <out-dir> [filter] | --bench <frames.tsv> [rounds] [filter]");
        std::process::exit(2);
    };
    let out = std::path::Path::new(out);
    std::fs::create_dir_all(out).expect("out dir");
    let frames = read_frames(tsv, args.get(2).map(String::as_str));
    // The first frame a process draws can come out a level off in a few pixels; draw one first.
    if let Some(first) = frames.first() {
        let _ = render(&first.frame());
    }
    let mut renderer = Renderer::new();
    for spec in frames {
        let start = Instant::now();
        let mut bitmap = renderer.render(&spec.frame());
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if render(&spec.frame()).bgra != bitmap.bgra {
            eprintln!("{}: the renderer's frame differs from a fresh render", spec.name);
            std::process::exit(1);
        }
        #[cfg(target_os = "macos")]
        if !png::write(&mut bitmap, &out.join(format!("{}.png", spec.name))) {
            eprintln!("{}: could not write", spec.name);
        }
        println!("{} {}x{} {ms:.1}ms", spec.name, bitmap.width, bitmap.height);
    }
}
