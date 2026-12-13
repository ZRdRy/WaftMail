//! Full-text search through the core (`search_messages`, the ⌘K palette's mail results), on a
//! database seeded from the synthetic UI fixture.

use std::path::{Path, PathBuf};

use waftmail_core::models::SearchRequest;
use waftmail_core::{sample, Core};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("waftmail-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn request(query: &str, account_id: Option<&str>) -> SearchRequest {
    SearchRequest { query: query.into(), account_id: account_id.map(Into::into), only_unread: false, has_attachment: false, limit: Some(20) }
}

#[test]
fn search_finds_seeded_mail_and_marks_the_match() {
    let dir = scratch("search");
    let core = Core::open(&dir).unwrap();
    let (fixture, mail) = sample::fixture_paths(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();

    let found = core.search_messages(&request("包裹", None)).unwrap();
    let hit = found.iter().find(|r| r.subject.contains("包裹")).expect("the shipping notice");
    assert!(hit.highlighted_snippet.contains('\u{1}') && hit.highlighted_snippet.contains('\u{2}'), "{:?}", hit.highlighted_snippet);
    assert!(!hit.thread_id.is_empty() && !hit.account_color.is_empty());

    // Limited to one account, only that account's mail comes back.
    let account = hit.account_id.clone();
    let scoped = core.search_messages(&request("包裹", Some(&account))).unwrap();
    assert!(!scoped.is_empty() && scoped.iter().all(|r| r.account_id == account));

    assert!(core.search_messages(&request("zzqqxxnotthere", None)).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
