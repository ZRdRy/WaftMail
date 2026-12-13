//! Dumps paint commands whose bounds intersect a vertical band.
//! Usage: dump <frame.html> <width> <y0> <y1>
use std::sync::Arc;
use waftmail_mail_html::kurbo::Shape;
use waftmail_mail_html::*;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let html = std::fs::read_to_string(&a[0]).unwrap();
    let width: f32 = a[1].parse().unwrap();
    let (y0, y1): (f64, f64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let mut doc = MailDocument::new(&html, MailDocumentOptions {
        appearance: Appearance::Light, policy: ResourcePolicy::default(), fetcher: None, on_resource: Arc::new(|| {}),
    });
    let layout = doc.layout(width);
    println!("{layout:?}");
    let scene = doc.scene();
    for (i, c) in scene.commands.iter().enumerate() {
        match c {
            RenderCommand::Fill(f) => {
                let b = f.transform.transform_rect_bbox(f.shape.bounding_box());
                if b.y1 >= y0 && b.y0 <= y1 {
                    let brush = match &f.brush { Paint::Solid(c) => format!("{:?}", c.to_rgba8()), _ => "other".into() };
                    println!("{i:4} fill {:.1},{:.1} {:.1}x{:.1} {brush}", b.x0, b.y0, b.width(), b.height());
                }
            }
            RenderCommand::GlyphRun(g) => {
                let p = g.transform * waftmail_mail_html::kurbo::Point::new(g.glyphs[0].x as f64, g.glyphs[0].y as f64);
                if p.y >= y0 && p.y <= y1 {
                    let brush = match &g.brush { Paint::Solid(c) => format!("{:?}", c.to_rgba8()), _ => "other".into() };
                    let family = {
                        use waftmail_mail_html::skrifa::{string::StringId, MetadataProvider};
                        waftmail_mail_html::skrifa::FontRef::from_index(g.font_data.data.data(), g.font_data.index)
                            .ok()
                            .and_then(|f| f.localized_strings(StringId::FAMILY_NAME).english_or_first().map(|s| s.to_string()))
                            .unwrap_or_default()
                    };
                    let ids: Vec<u32> = g.glyphs.iter().take(4).map(|gl| gl.id).collect();
                    println!("{i:4} glyphs n={} at {:.3},{:.3} size {} {brush} font {family} ids {ids:?}", g.glyphs.len(), p.x, p.y, g.font_size);
                }
            }
            RenderCommand::PushClipLayer(c) => { let b = c.transform.transform_rect_bbox(c.clip.bounding_box()); println!("{i:4} clip {:.1},{:.1} {:.1}x{:.1}", b.x0, b.y0, b.width(), b.height()); }
            RenderCommand::PushLayer(l) => { let b = l.transform.transform_rect_bbox(l.clip.bounding_box()); println!("{i:4} layer alpha {} {:.1},{:.1} {:.1}x{:.1}", l.alpha, b.x0, b.y0, b.width(), b.height()); }
            RenderCommand::PopLayer => println!("{i:4} pop"),
            _ => {}
        }
    }
}
