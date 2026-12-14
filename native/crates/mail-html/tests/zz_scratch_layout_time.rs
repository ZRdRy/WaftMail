//! TEMPORARY scratch probe (removed after use): layout time of large reader frames, with
//! Parley's advance fractions on and off in turn.
use std::sync::Arc;
use std::time::Instant;

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

fn layout_ms(html: &str) -> f64 {
    let mut doc = MailDocument::new(
        html,
        MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        },
    );
    let start = Instant::now();
    doc.layout(716.0);
    start.elapsed().as_secs_f64() * 1000.0
}

#[test]
#[allow(unused_unsafe)]
fn scratch_layout_time() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/frames/");
    for slug in ["corpus-beyond-4000-elements", "fixture-14-long-reply-thread", "fixture-16-multilingual", "fixture-10-newsletter-articles-en", "fixture-21-translation-sample-en"] {
        let html = std::fs::read_to_string(format!("{dir}{slug}.light.html")).expect("frame");
        let (mut on, mut off) = (Vec::new(), Vec::new());
        layout_ms(&html);
        for round in 0..30 {
            if round % 2 == 0 {
                unsafe { std::env::remove_var("WAFTMAIL_FRACTIONS_AB_OFF") };
                on.push(layout_ms(&html));
            } else {
                unsafe { std::env::set_var("WAFTMAIL_FRACTIONS_AB_OFF", "1") };
                off.push(layout_ms(&html));
            }
        }
        unsafe { std::env::remove_var("WAFTMAIL_FRACTIONS_AB_OFF") };
        for v in [&mut on, &mut off] {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        }
        println!(
            "{slug}: fractions on median {:.2} ms (min {:.2}), off median {:.2} ms (min {:.2}), {:+.1}%",
            on[on.len() / 2], on[0], off[off.len() / 2], off[0],
            100.0 * (on[on.len() / 2] / off[off.len() / 2] - 1.0)
        );
    }
}
