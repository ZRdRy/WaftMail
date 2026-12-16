//! Compares two snapshots (WebView baseline vs native) of the same mail.
//!
//! Usage: image-diff <baseline.png> <native.png> <out-prefix>
//! Writes `<out-prefix>.side.png` (baseline | native | difference) and prints one JSON line:
//! sizes, the share of pixels that differ visibly (any channel > 48), mean absolute difference,
//! and the height difference.
use image::{GenericImageView, Rgba, RgbaImage};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a = image::open(&args[0]).expect("baseline").to_rgba8();
    let b = image::open(&args[1]).expect("native").to_rgba8();
    let prefix = &args[2];
    let (aw, ah) = a.dimensions();
    let (bw, bh) = b.dimensions();
    let w = aw.min(bw);
    let h = ah.min(bh);
    let mut diff = RgbaImage::new(w, h);
    let mut differing = 0u64;
    let mut total = 0u64;
    let mut sum = 0f64;
    for y in 0..h {
        for x in 0..w {
            let pa = a.get_pixel(x, y);
            let pb = b.get_pixel(x, y);
            let d = (0..3).map(|i| (pa[i] as i32 - pb[i] as i32).unsigned_abs()).max().unwrap();
            sum += d as f64;
            total += 1;
            if d > 48 {
                differing += 1;
                diff.put_pixel(x, y, Rgba([255, 0, 80, 255]));
            } else {
                let g = 255 - (d as u8).saturating_mul(3);
                diff.put_pixel(x, y, Rgba([g, g, g, 255]));
            }
        }
    }
    let gap = 12;
    let side_w = aw + bw + w + gap * 2;
    let side_h = ah.max(bh).max(h);
    let mut side = RgbaImage::from_pixel(side_w, side_h, Rgba([128, 128, 128, 255]));
    image::imageops::overlay(&mut side, &a, 0, 0);
    image::imageops::overlay(&mut side, &b, (aw + gap) as i64, 0);
    image::imageops::overlay(&mut side, &diff, (aw + bw + gap * 2) as i64, 0);
    side.save(format!("{prefix}.side.png")).expect("write side-by-side");
    let _ = b.dimensions();
    println!(
        "{{\"baseline\":[{aw},{ah}],\"native\":[{bw},{bh}],\"heightDelta\":{},\"differingPct\":{:.3},\"meanAbsDiff\":{:.3}}}",
        bh as i64 - ah as i64,
        differing as f64 * 100.0 / total.max(1) as f64,
        sum / total.max(1) as f64
    );
    let _ = a.view(0, 0, 1, 1);
}
