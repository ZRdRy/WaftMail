//! The fixtures (made for these tests from tests/fixtures/gradient.png and gradient-alpha.png,
//! synthetic gradients with four flat colour blocks):
//! - gradient-8bit-420.avif: macOS's encoder (`sips -s format avif -s formatOptions 90`), 8-bit
//!   4:2:0, full range, `colr` BT.601;
//! - gradient-8bit-444.avif: ravif 0.13, 8-bit 4:4:4, no `colr` box;
//! - gradient-alpha-10bit-444.avif: ravif 0.13, 10-bit 4:4:4, with an alpha item.
//!
//! Each decodes close to its source (lossy coding; mean difference per channel). On macOS the
//! pictures are also compared with what ImageIO, which WebKit shows AVIF with, makes of them.

use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn png(path: &Path) -> (u32, u32, Vec<u8>) {
    let image = image::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())).into_rgba8();
    (image.width(), image.height(), image.into_raw())
}

/// The mean and largest difference of the colour channels (alpha weighted: a transparent
/// pixel's colour doesn't show), and of alpha.
fn difference(a: &[u8], b: &[u8]) -> (f64, u8, f64) {
    assert_eq!(a.len(), b.len());
    let (mut colour, mut weight, mut largest, mut alpha) = (0f64, 0f64, 0u8, 0f64);
    for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let w = p[3].min(q[3]) as f64 / 255.;
        for c in 0..3 {
            let d = p[c].abs_diff(q[c]);
            colour += d as f64 * w;
            if w > 0.5 {
                largest = largest.max(d);
            }
        }
        weight += 3. * w;
        alpha += p[3].abs_diff(q[3]) as f64;
    }
    (colour / weight.max(1.), largest, alpha / (a.len() / 4) as f64)
}

fn decoded(name: &str) -> waftmail_avif::Picture {
    let bytes = std::fs::read(fixture(name)).unwrap();
    assert!(waftmail_avif::is_avif(&bytes), "{name}");
    waftmail_avif::decode(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn each_fixture_decodes_close_to_its_source() {
    for (name, source, colour_limit, alpha_limit) in [
        ("gradient-8bit-420.avif", "gradient.png", 2.5, 0.),
        ("gradient-8bit-444.avif", "gradient.png", 2.5, 0.),
        ("gradient-alpha-10bit-444.avif", "gradient-alpha.png", 2.5, 1.),
    ] {
        let picture = decoded(name);
        let (w, h, expected) = png(&fixture(source));
        assert_eq!((picture.width, picture.height), (w, h), "{name}");
        let (colour, largest, alpha) = difference(&picture.rgba, &expected);
        println!("{name}: colour {colour:.3} (largest {largest}), alpha {alpha:.3}");
        assert!(colour <= colour_limit && alpha <= alpha_limit, "{name}: colour {colour:.3}, alpha {alpha:.3}");
        // The flat blocks along the bottom keep their colours (red, green, blue, yellow).
        for (block, rgb) in [(220u8, 40u8, 40u8), (40, 170, 60), (40, 80, 210), (240, 200, 40)].into_iter().enumerate() {
            let i = ((54 * w + block as u32 * 24 + 12) * 4) as usize;
            let got = &picture.rgba[i..i + 3];
            assert!(got.iter().zip([rgb.0, rgb.1, rgb.2]).all(|(g, e)| g.abs_diff(e) <= 6), "{name} block {block}: {got:?}");
        }
    }
}

/// What ImageIO (macOS's decoder, which WebKit shows AVIF with) makes of a fixture, through
/// `sips`, as RGBA.
#[cfg(target_os = "macos")]
fn image_io(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let sips = Path::new("/usr/bin/sips");
    if !sips.exists() {
        eprintln!("skipping the ImageIO comparison: /usr/bin/sips is missing");
        return None;
    }
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.imageio.png"));
    let status = std::process::Command::new(sips)
        .args(["-s", "format", "png"])
        .arg(fixture(name))
        .arg("--out")
        .arg(&out)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "sips {name}");
    Some(png(&out))
}

#[cfg(target_os = "macos")]
#[test]
fn pictures_match_what_image_io_shows() {
    for name in ["gradient-8bit-420.avif", "gradient-8bit-444.avif", "gradient-alpha-10bit-444.avif"] {
        let Some((w, h, theirs)) = image_io(name) else { return };
        let ours = decoded(name);
        assert_eq!((ours.width, ours.height), (w, h), "{name}");
        let (colour, largest, alpha) = difference(&ours.rgba, &theirs);
        println!("{name} vs ImageIO: colour {colour:.3} (largest {largest}), alpha {alpha:.3}");
        assert!(colour <= 1.0 && largest <= 8 && alpha <= 1.0, "{name} vs ImageIO: colour {colour:.3} (largest {largest}), alpha {alpha:.3}");
    }
}
