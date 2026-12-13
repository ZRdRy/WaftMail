//! Conversation actions through the core (`mutate_threads`), on a database seeded from the
//! synthetic UI fixture: where a conversation is listed after each action and its undo.

use std::path::{Path, PathBuf};

use waftmail_core::{sample, Core, ThreadChange, ThreadQuery};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("waftmail-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn listed(core: &Core, role: &str, id: &str) -> bool {
    core.list_threads(&ThreadQuery::role(role)).unwrap().iter().any(|t| t.id == id)
}

/// The folder roles that list the conversation, out of the ones the client shows.
fn roles(core: &Core, id: &str) -> Vec<&'static str> {
    ["inbox", "archive", "snoozed", "spam", "trash"].into_iter().filter(|r| listed(core, r, id)).collect()
}

#[test]
fn actions_and_their_undo_move_conversations_as_the_app_does() {
    let dir = scratch("changes");
    let core = Core::open(&dir).unwrap();
    let (fixture, mail) = sample::fixture_paths(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    sample::seed_ui_fixture(&core, &fixture, &mail).unwrap();
    let inbox = core.list_threads(&ThreadQuery::role("inbox")).unwrap();
    let id = inbox[0].id.clone();
    let ids = vec![id.clone()];
    assert_eq!(roles(&core, &id), ["inbox"]);

    core.mutate_threads(&ids, ThreadChange::Archive, false).unwrap();
    assert_eq!(roles(&core, &id), ["archive"]);
    core.mutate_threads(&ids, ThreadChange::Unarchive, false).unwrap();
    assert_eq!(roles(&core, &id), ["inbox"]);

    // Trash, then Restore puts it back where it was.
    core.mutate_threads(&ids, ThreadChange::Trash, false).unwrap();
    assert_eq!(roles(&core, &id), ["trash"]);
    core.mutate_threads(&ids, ThreadChange::Restore, false).unwrap();
    assert_eq!(roles(&core, &id), ["inbox"]);

    // Snooze until tomorrow; unsnooze brings it back now.
    let now = core.list_threads(&ThreadQuery::role("inbox")).unwrap()[0].last_date;
    core.mutate_threads(&ids, ThreadChange::Snooze { until: now + 86_400_000 }, false).unwrap();
    assert_eq!(roles(&core, &id), ["snoozed"]);
    let snoozed = core.list_threads(&ThreadQuery::role("snoozed")).unwrap();
    assert_eq!(snoozed.iter().find(|t| t.id == id).unwrap().snooze_until, Some(now + 86_400_000));
    core.mutate_threads(&ids, ThreadChange::Unsnooze, false).unwrap();
    assert_eq!(roles(&core, &id), ["inbox"]);

    // Spam, and back out of it from the spam folder.
    core.mutate_threads(&ids, ThreadChange::Spam, false).unwrap();
    assert_eq!(roles(&core, &id), ["spam"]);
    core.mutate_threads(&ids, ThreadChange::NotSpam, true).unwrap();
    assert_eq!(roles(&core, &id), ["inbox"]);

    // Each server-side move is queued for the mail server; nothing is sent.
    assert!(core.count_pending_ops(None).unwrap() > 0);
}
