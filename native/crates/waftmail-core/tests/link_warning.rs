//! The checks `open_mail_link` makes before opening a link from a message, through the core,
//! on a database seeded from the synthetic UI fixture.

use std::path::{Path, PathBuf};

use waftmail_core::{link_preview, link_warning_for_sender, sample, Core, Participant};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("waftmail-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn links_are_checked_as_the_app_checks_them() {
    let dir = scratch("links");
    let core = Core::open(&dir).unwrap();
    let (fixture, mail) = sample::fixture_paths(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let seeded = sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
    let message = seeded.threads[0].message_ids.last().unwrap();

    // Text naming one site, link to another.
    let shown_elsewhere = core.link_warning(message, "https://evil.example/login", "https://bank.example").unwrap();
    assert_eq!(shown_elsewhere.as_deref(), Some("链接文字显示的网站与实际打开的网站不同。"));
    // An address straight to a public IP.
    assert!(core.link_warning(message, "https://8.8.8.8/", "Open").unwrap().is_some());
    // A mailto with a hidden copy.
    assert!(core.link_warning(message, "mailto:a@b.example?bcc=c@d.example", "a@b.example").unwrap().is_some());
    // An ordinary link opens without asking.
    assert_eq!(core.link_warning(message, "https://lumen.example/plans", "See the new plans").unwrap(), None);
    // Other schemes are refused outright.
    assert!(core.link_warning(message, "javascript:alert(1)", "x").is_err());
    assert!(core.link_warning(message, "file:///etc/passwd", "x").is_err());

    // Without a database: the same link rules.
    let sender = Participant { name: "Lumen Cloud".into(), email: "billing@lumen-cloud.example".into() };
    assert_eq!(
        link_warning_for_sender("https://evil.example/login", "https://bank.example", &sender).unwrap().as_deref(),
        Some("链接文字显示的网站与实际打开的网站不同。")
    );
    assert_eq!(link_warning_for_sender("https://lumen.example/plans", "See the new plans", &sender).unwrap(), None);

    let preview = link_preview("https://www.lumen.example/plans").unwrap();
    assert_eq!(preview.host, "www.lumen.example");
    assert!(preview.via.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
