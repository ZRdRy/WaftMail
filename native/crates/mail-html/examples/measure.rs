//! Lays out a mail document headlessly and reports size, paint command counts and timings.
//! Usage: cargo run --release -p waftmail-mail-html --example measure -- <file.html> [width]
use std::sync::Arc;
use std::time::Instant;
use waftmail_mail_html::*;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("html file");
    let width: f32 = args.next().map(|w| w.parse().unwrap()).unwrap_or(800.0);
    let html = std::fs::read_to_string(&path).unwrap();
    let t = Instant::now();
    let mut doc = MailDocument::new(&html, MailDocumentOptions {
        appearance: Appearance::Light,
        policy: ResourcePolicy::default(),
        fetcher: None,
        on_resource: Arc::new(|| {}),
    });
    let parsed = t.elapsed();
    let t = Instant::now();
    let size = doc.layout(width);
    println!("  layout: {size:?}");
    let laid = t.elapsed();
    let t = Instant::now();
    let scene = doc.scene();
    let painted = t.elapsed();
    let mut fills = 0; let mut glyph_runs = 0; let mut glyphs = 0; let mut clips = 0; let mut other = 0;
    for c in &scene.commands {
        match c {
            RenderCommand::Fill(_) => fills += 1,
            RenderCommand::GlyphRun(g) => { glyph_runs += 1; glyphs += g.glyphs.len() }
            RenderCommand::PushClipLayer(_) | RenderCommand::PushLayer(_) => clips += 1,
            _ => other += 1,
        }
    }
    let t = Instant::now();
    let relaid = doc.layout(width + 37.0);
    let relayout = t.elapsed();
    println!("{path}: column {width} -> frame {:.0} (scale {:.3}, content {:.0}, scroll {:.0}); parse {:?} layout {:?} paint {:?} relayout@{} {:?} -> frame {:.0}",
        size.frame_height, size.scale, size.content_width, size.max_scroll_x, parsed, laid, painted, width + 37.0, relayout, relaid.frame_height);
    println!("  commands {} (fills {fills}, glyph runs {glyph_runs} / {glyphs} glyphs, layers {clips}, other {other}); blocked remote {}",
        scene.commands.len(), doc.blocked_remote_urls().len());
}
