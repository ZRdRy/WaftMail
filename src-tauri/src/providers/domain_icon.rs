//! Website icons for accounts on custom mail domains.
//!
//! The icon is read from the domain's own website (no third-party icon service), decoded,
//! trimmed of empty margins and redrawn at a fixed size, so every account icon in the
//! interface has the same visual weight as the bundled provider logos.

use crate::providers::discovery::is_host_name;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// Output canvas, drawn at 4x the 16 px sidebar size for sharp Retina rendering.
pub(crate) const ICON_SIZE: u32 = 64;
/// Visible area inside the canvas. The bundled provider logos fill 20 of their 24 units.
pub(crate) const CONTENT_SIZE: u32 = 54;

const CACHE_VERSION: &str = "v1";
const ICON_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
const MISS_TTL: Duration = Duration::from_secs(3 * 24 * 3600);
const MAX_PAGE_BYTES: usize = 1024 * 1024;
const MAX_ICON_BYTES: usize = 512 * 1024;
const MAX_SOURCE_SIDE: u32 = 1024;
const MAX_CANDIDATES_PER_SITE: usize = 5;

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_cache_dir(dir: PathBuf) {
    let _ = CACHE_DIR.set(dir.join(CACHE_VERSION));
}

/// Returns the domain's icon as a PNG data URL, from the cache when it is fresh.
pub async fn domain_icon(domain: &str) -> Option<String> {
    let domain = normalize_domain(domain)?;
    let dir = CACHE_DIR.get()?;
    let icon_path = dir.join(format!("{domain}.png"));
    let miss_path = dir.join(format!("{domain}.miss"));

    if is_fresh(&icon_path, ICON_TTL).await {
        if let Ok(png) = tokio::fs::read(&icon_path).await {
            return Some(data_url(&png));
        }
    }
    if is_fresh(&miss_path, MISS_TTL).await {
        return tokio::fs::read(&icon_path).await.ok().map(|png| data_url(&png));
    }
    let cached = tokio::fs::read(&icon_path).await.ok();

    match fetch_icon(&domain).await {
        Fetched::Icon(png) => {
            let _ = tokio::fs::create_dir_all(dir).await;
            let _ = tokio::fs::write(&icon_path, &png).await;
            let _ = tokio::fs::remove_file(&miss_path).await;
            Some(data_url(&png))
        }
        Fetched::NoIcon => {
            let _ = tokio::fs::create_dir_all(dir).await;
            let _ = tokio::fs::write(&miss_path, b"").await;
            cached.map(|png| data_url(&png))
        }
        // Offline: keep whatever we had and try again next time.
        Fetched::Unreachable => cached.map(|png| data_url(&png)),
    }
}

async fn is_fresh(path: &PathBuf, ttl: Duration) -> bool {
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return false;
    };
    meta.modified()
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age < ttl)
}

fn data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", BASE64.encode(png))
}

pub(crate) fn normalize_domain(domain: &str) -> Option<String> {
    let domain = idna::domain_to_ascii(domain.trim().trim_end_matches('.')).ok()?;
    (is_host_name(&domain) && domain.contains('.')).then_some(domain)
}

enum Fetched {
    Icon(Vec<u8>),
    NoIcon,
    Unreachable,
}

static ICON_CLIENT: OnceLock<Option<reqwest::Client>> = OnceLock::new();

fn icon_client() -> Option<&'static reqwest::Client> {
    ICON_CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::limited(5))
                .proxy(crate::net_proxy::of_client(crate::net_proxy::Traffic::Web))
                .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Waft")
                .build()
                .ok()
        })
        .as_ref()
}

async fn fetch_icon(domain: &str) -> Fetched {
    let Some(client) = icon_client() else {
        return Fetched::Unreachable;
    };

    let mut sites = vec![domain.to_string()];
    if !domain.starts_with("www.") {
        sites.push(format!("www.{domain}"));
    }
    // Addresses on a subdomain (mail.example.com, dept.example.edu) use the main site's icon.
    if let Some(registrable) = psl::domain_str(domain).filter(|r| *r != domain) {
        sites.push(registrable.to_string());
        sites.push(format!("www.{registrable}"));
    }

    let mut reached = false;
    for site in sites {
        let Some((page_url, html)) = fetch_home_page(client, &site).await else {
            continue;
        };
        reached = true;
        let mut candidates = icon_links(&html, &page_url);
        if let Ok(favicon) = page_url.join("/favicon.ico") {
            if !candidates.contains(&favicon) {
                candidates.push(favicon);
            }
        }
        for url in candidates.into_iter().take(MAX_CANDIDATES_PER_SITE) {
            let Some(bytes) = fetch_bytes(client, &url).await else {
                continue;
            };
            let png = tokio::task::spawn_blocking(move || {
                decode_image(&bytes).and_then(normalize_icon)
            })
            .await
            .ok()
            .flatten();
            if let Some(png) = png {
                return Fetched::Icon(png);
            }
        }
    }
    if reached { Fetched::NoIcon } else { Fetched::Unreachable }
}

async fn fetch_home_page(client: &reqwest::Client, site: &str) -> Option<(url::Url, String)> {
    for scheme in ["https", "http"] {
        let Ok(response) = client.get(format!("{scheme}://{site}/")).send().await else {
            continue;
        };
        if !response.status().is_success() {
            continue;
        }
        let final_url = response.url().clone();
        if let Some(body) = read_limited(response, MAX_PAGE_BYTES).await {
            return Some((final_url, String::from_utf8_lossy(&body).into_owned()));
        }
    }
    None
}

async fn fetch_bytes(client: &reqwest::Client, url: &url::Url) -> Option<Vec<u8>> {
    if url.scheme() == "data" {
        return decode_data_url(url.as_str());
    }
    let response = client.get(url.clone()).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    read_limited(response, MAX_ICON_BYTES).await
}

async fn read_limited(mut response: reqwest::Response, limit: usize) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > limit {
            return None;
        }
    }
    Some(body)
}

fn decode_data_url(url: &str) -> Option<Vec<u8>> {
    let (meta, payload) = url.strip_prefix("data:")?.split_once(',')?;
    if !meta.ends_with(";base64") || payload.len() > MAX_ICON_BYTES * 2 {
        return None;
    }
    BASE64.decode(payload.trim()).ok()
}

/// Icon links declared by the page, best first. SVG icons are skipped: they cannot be
/// measured and redrawn here, and `/favicon.ico` is tried as the last resort anyway.
pub(crate) fn icon_links(html: &str, page_url: &url::Url) -> Vec<url::Url> {
    let document = dom_query::Document::from(html);
    let mut links: Vec<(i32, url::Url)> = Vec::new();
    for link in document.select("link[rel][href]").iter() {
        let rel = link.attr("rel").map(|r| r.to_ascii_lowercase()).unwrap_or_default();
        let tokens: Vec<&str> = rel.split_whitespace().collect();
        let touch = tokens.iter().any(|t| t.starts_with("apple-touch-icon"));
        if !(touch || tokens.contains(&"icon")) || tokens.contains(&"mask-icon") {
            continue;
        }
        let href = link.attr("href").map(|h| h.trim().to_string()).unwrap_or_default();
        let kind = link.attr("type").map(|t| t.to_ascii_lowercase()).unwrap_or_default();
        let Ok(url) = page_url.join(&href) else {
            continue;
        };
        if !matches!(url.scheme(), "https" | "http" | "data")
            || kind.contains("svg")
            || url.path().to_ascii_lowercase().ends_with(".svg")
            || href.starts_with("data:image/svg")
        {
            continue;
        }
        let size = link
            .attr("sizes")
            .and_then(|s| s.split_whitespace().filter_map(|s| s.split(['x', 'X']).next()?.parse::<i32>().ok()).max());
        // Prefer a transparent site icon of at least 32 px; touch icons are opaque tiles.
        let mut score = if touch { 60 } else { 100 };
        score += match size {
            Some(s) if s >= 64 => 30,
            Some(s) if s >= 32 => 20,
            Some(_) => 0,
            None => 10,
        };
        if !links.iter().any(|(_, existing)| *existing == url) {
            links.push((score, url));
        }
    }
    links.sort_by(|a, b| b.0.cmp(&a.0));
    links.into_iter().map(|(_, url)| url).collect()
}

/// An RGBA image with straight (non-premultiplied) alpha.
#[derive(Debug, Clone)]
pub(crate) struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub(crate) fn decode_image(bytes: &[u8]) -> Option<Rgba> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.starts_with(&[0, 0, 1, 0]) {
        decode_ico(bytes)
    } else {
        None
    }
}

fn decode_png(bytes: &[u8]) -> Option<Rgba> {
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: 32 * 1024 * 1024 });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if width == 0 || height == 0 || width > MAX_SOURCE_SIDE || height > MAX_SOURCE_SIDE {
        return None;
    }
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(frame.buffer_size());
    let pixels = match frame.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buffer.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    (pixels.len() == (width * height * 4) as usize).then_some(Rgba { width, height, pixels })
}

fn decode_ico(bytes: &[u8]) -> Option<Rgba> {
    let dir = ico::IconDir::read(Cursor::new(bytes)).ok()?;
    let mut entries: Vec<_> = dir.entries().iter().collect();
    entries.sort_by_key(|e| std::cmp::Reverse((e.width(), e.bits_per_pixel())));
    entries.into_iter().find_map(|entry| {
        if entry.is_png() {
            decode_png(entry.data())
        } else {
            let image = entry.decode().ok()?;
            Some(Rgba { width: image.width(), height: image.height(), pixels: image.rgba_data().to_vec() })
        }
    })
}

/// Trims empty margins, fits the artwork into the shared content box and returns a PNG.
pub(crate) fn normalize_icon(image: Rgba) -> Option<Vec<u8>> {
    let (x0, y0, x1, y1) = visible_bounds(&image)?;
    let (w, h) = (x1 - x0, y1 - y0);
    if w.max(h) < 8 {
        return None;
    }
    let opaque = (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| image.pixels[((y * image.width + x) * 4 + 3) as usize] >= 250)
        .count();
    let is_tile = opaque as f64 >= (w * h) as f64 * 0.92;

    let scale = CONTENT_SIZE as f64 / w.max(h) as f64;
    let out_w = ((w as f64 * scale).round() as u32).clamp(1, CONTENT_SIZE);
    let out_h = ((h as f64 * scale).round() as u32).clamp(1, CONTENT_SIZE);
    let mut art = resample(&image, (x0, y0, w, h), out_w, out_h);
    if is_tile {
        // Opaque artwork is a filled square: round it like the bundled tile logos.
        round_corners(&mut art, out_w, out_h, out_w.min(out_h) as f64 * 0.22);
    }

    let mut canvas = vec![0u8; (ICON_SIZE * ICON_SIZE * 4) as usize];
    let (left, top) = ((ICON_SIZE - out_w) / 2, (ICON_SIZE - out_h) / 2);
    for y in 0..out_h {
        let src = (y * out_w * 4) as usize;
        let dst = (((top + y) * ICON_SIZE + left) * 4) as usize;
        canvas[dst..dst + (out_w * 4) as usize].copy_from_slice(&art[src..src + (out_w * 4) as usize]);
    }
    encode_png(&canvas, ICON_SIZE, ICON_SIZE)
}

/// The smallest rectangle holding all clearly visible pixels, as (x0, y0, x1, y1).
fn visible_bounds(image: &Rgba) -> Option<(u32, u32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..image.height {
        for x in 0..image.width {
            if image.pixels[((y * image.width + x) * 4 + 3) as usize] > 24 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

/// Resamples a region with bilinear filtering and supersampling, in premultiplied alpha
/// so transparent edges do not darken.
fn resample(image: &Rgba, region: (u32, u32, u32, u32), out_w: u32, out_h: u32) -> Vec<u8> {
    let (rx, ry, rw, rh) = region;
    let fetch = |x: i64, y: i64| -> [f64; 4] {
        let x = x.clamp(rx as i64, (rx + rw - 1) as i64) as u32;
        let y = y.clamp(ry as i64, (ry + rh - 1) as i64) as u32;
        let i = ((y * image.width + x) * 4) as usize;
        let a = image.pixels[i + 3] as f64 / 255.0;
        [image.pixels[i] as f64 * a, image.pixels[i + 1] as f64 * a, image.pixels[i + 2] as f64 * a, a]
    };
    let sx = rw as f64 / out_w as f64;
    let sy = rh as f64 / out_h as f64;
    let samples = sx.max(sy).ceil().max(1.0) as u32;
    let mut out = vec![0u8; (out_w * out_h * 4) as usize];
    for oy in 0..out_h {
        for ox in 0..out_w {
            let mut acc = [0.0f64; 4];
            for sy_i in 0..samples {
                for sx_i in 0..samples {
                    let fx = rx as f64 + (ox as f64 + (sx_i as f64 + 0.5) / samples as f64) * sx - 0.5;
                    let fy = ry as f64 + (oy as f64 + (sy_i as f64 + 0.5) / samples as f64) * sy - 0.5;
                    let (ix, iy) = (fx.floor(), fy.floor());
                    let (tx, ty) = (fx - ix, fy - iy);
                    let (ix, iy) = (ix as i64, iy as i64);
                    let p00 = fetch(ix, iy);
                    let p10 = fetch(ix + 1, iy);
                    let p01 = fetch(ix, iy + 1);
                    let p11 = fetch(ix + 1, iy + 1);
                    for c in 0..4 {
                        let top = p00[c] + (p10[c] - p00[c]) * tx;
                        let bottom = p01[c] + (p11[c] - p01[c]) * tx;
                        acc[c] += top + (bottom - top) * ty;
                    }
                }
            }
            let n = (samples * samples) as f64;
            let a = acc[3] / n;
            let i = ((oy * out_w + ox) * 4) as usize;
            if a > 0.0 {
                for c in 0..3 {
                    out[i + c] = (acc[c] / n / a).round().clamp(0.0, 255.0) as u8;
                }
            }
            out[i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn round_corners(pixels: &mut [u8], width: u32, height: u32, radius: f64) {
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let cx = px.clamp(radius, width as f64 - radius);
            let cy = py.clamp(radius, height as f64 - radius);
            let distance = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let coverage = (radius + 0.5 - distance).clamp(0.0, 1.0);
            let i = ((y * width + x) * 4 + 3) as usize;
            pixels[i] = (pixels[i] as f64 * coverage).round() as u8;
        }
    }
}

fn encode_png(pixels: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(pixels).ok()?;
        writer.finish().ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, margin: u32, rgba: [u8; 4]) -> Rgba {
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for y in margin..height - margin {
            for x in margin..width - margin {
                let i = ((y * width + x) * 4) as usize;
                pixels[i..i + 4].copy_from_slice(&rgba);
            }
        }
        Rgba { width, height, pixels }
    }

    fn decoded(png: &[u8]) -> Rgba {
        decode_image(png).expect("normalized output is a readable PNG")
    }

    #[test]
    fn icons_of_any_size_and_margin_fill_the_same_box() {
        for source in [solid(16, 16, 0, [200, 30, 30, 255]), solid(180, 180, 40, [20, 90, 200, 255]), solid(32, 32, 3, [0, 0, 0, 200])] {
            let out = decoded(&normalize_icon(source).unwrap());
            assert_eq!((out.width, out.height), (ICON_SIZE, ICON_SIZE));
            let (x0, y0, x1, y1) = visible_bounds(&out).unwrap();
            assert_eq!((x1 - x0, y1 - y0), (CONTENT_SIZE, CONTENT_SIZE));
            assert_eq!((x0, y0), ((ICON_SIZE - CONTENT_SIZE) / 2, (ICON_SIZE - CONTENT_SIZE) / 2));
        }
    }

    #[test]
    fn opaque_tiles_get_rounded_corners_and_keep_their_colour() {
        let out = decoded(&normalize_icon(solid(48, 48, 0, [10, 120, 240, 255])).unwrap());
        let at = |x: u32, y: u32| &out.pixels[((y * ICON_SIZE + x) * 4) as usize..][..4];
        let corner = (ICON_SIZE - CONTENT_SIZE) / 2;
        assert!(at(corner, corner)[3] < 40, "corner should be cut away");
        assert_eq!(at(ICON_SIZE / 2, ICON_SIZE / 2), [10, 120, 240, 255]);
    }

    #[test]
    fn wide_logos_keep_their_proportions() {
        let mut wide = solid(90, 30, 0, [0, 0, 0, 0]);
        for y in 5..25 {
            for x in 0..90 {
                let i = ((y * 90 + x) * 4) as usize;
                wide.pixels[i..i + 4].copy_from_slice(&[30, 30, 30, 255]);
            }
        }
        let out = decoded(&normalize_icon(wide).unwrap());
        let (x0, y0, x1, y1) = visible_bounds(&out).unwrap();
        assert_eq!(x1 - x0, CONTENT_SIZE);
        assert_eq!(y1 - y0, 12);
    }

    #[test]
    fn blank_or_unknown_images_are_rejected() {
        assert!(normalize_icon(solid(32, 32, 0, [0, 0, 0, 0])).is_none());
        assert!(decode_image(b"<html>not found</html>").is_none());
    }

    #[test]
    fn page_icons_are_ranked_and_resolved_against_the_final_page() {
        let html = r#"<html><head>
            <link rel="apple-touch-icon" href="/touch.png" sizes="180x180">
            <link rel="mask-icon" href="/mask.svg">
            <link rel="icon" type="image/svg+xml" href="/icon.svg">
            <link rel="shortcut icon" href="favicon-16.ico" sizes="16x16">
            <link rel="icon" type="image/png" sizes="32x32" href="/resources/images/icon.png">
        </head></html>"#;
        let page = url::Url::parse("https://www.example.com/zh/").unwrap();
        let links: Vec<String> = icon_links(html, &page).into_iter().map(String::from).collect();
        assert_eq!(
            links,
            vec![
                "https://www.example.com/resources/images/icon.png",
                "https://www.example.com/zh/favicon-16.ico",
                "https://www.example.com/touch.png",
            ]
        );
    }

    /// Fetches a real website icon: `WAFT_ICON_DOMAIN=example.com WAFT_ICON_OUT=/path/icon.png
    /// cargo test fetches_a_live_icon -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "contacts a real website"]
    async fn fetches_a_live_icon() {
        let Ok(domain) = std::env::var("WAFT_ICON_DOMAIN") else {
            return;
        };
        match fetch_icon(&normalize_domain(&domain).unwrap()).await {
            Fetched::Icon(png) => {
                println!("icon: {} bytes", png.len());
                if let Ok(out) = std::env::var("WAFT_ICON_OUT") {
                    std::fs::write(out, png).unwrap();
                }
            }
            Fetched::NoIcon => println!("site reached, no usable icon"),
            Fetched::Unreachable => println!("site unreachable"),
        }
    }

    #[test]
    fn domains_are_validated_before_touching_the_cache() {
        assert_eq!(normalize_domain("Example.COM").as_deref(), Some("example.com"));
        assert_eq!(normalize_domain("../etc/passwd"), None);
        assert_eq!(normalize_domain("localhost"), None);
        assert_eq!(normalize_domain("10.0.0.1"), None);
    }
}
