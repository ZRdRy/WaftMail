//! Where 移到 can take conversations, as the app works it out (src/lib/moveTargets.ts and
//! `moveThreads`, `returnTrip` in src/store/useWaftmailStore.ts): the Inbox, the archive and
//! the custom folders the source mailboxes share, the recently used ones first, the calls a
//! move makes and the ones that undo it. Nothing here draws or touches the database.

use std::collections::HashSet;

use crate::i18n::Lang;
use crate::model::{Account, Folder, Thread};

/// How many destinations the recent list keeps (`RECENT_MAX`).
pub const RECENT_MAX: usize = 12;
/// How many recently used destinations lead the picker's list (`RECENT_SHOWN`).
pub const RECENT_SHOWN: usize = 5;
/// Where the recent list is kept (`waftmail.moveTargets.v1` in the WebView's localStorage).
pub const RECENT_KEY: &str = "moveTargets.v1";

/// `MoveDestination`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Inbox,
    Archive,
    Sent { folder_ids: Vec<(String, String)> },
    /// A verified folder for each source mailbox, with that mailbox's own folder id, in the
    /// order the mailboxes first appear among the conversations.
    Folder { name: String, folder_ids: Vec<(String, String)> },
}

impl Destination {
    /// `destinationKeys`: what the recent list remembers.
    pub fn keys(&self) -> Vec<String> {
        match self {
            Destination::Inbox => vec!["inbox".into()],
            Destination::Archive => vec!["archive".into()],
            Destination::Sent { .. } => vec!["sent".into()],
            Destination::Folder { folder_ids, .. } => folder_ids.iter().map(|(_, id)| id.clone()).collect(),
        }
    }

    /// `destinationName`.
    pub fn name(&self, lang: Lang) -> String {
        match self {
            Destination::Inbox => lang.t("收件箱"),
            Destination::Archive => lang.t("归档邮件"),
            Destination::Sent { .. } => lang.t("已发送"),
            Destination::Folder { name, .. } => name.clone(),
        }
    }

    fn folder_for(&self, account: &str) -> Option<&str> {
        match self {
            Destination::Folder { folder_ids, .. } | Destination::Sent { folder_ids } => folder_ids.iter().find(|(a, _)| a == account).map(|(_, id)| id.as_str()),
            _ => None,
        }
    }
}

/// `MoveOption`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveOption {
    pub key: String,
    pub name: String,
    /// The mailbox it belongs to, or "{0} 个账号" when the conversations come from several.
    pub mailbox: Option<String>,
    pub color: Option<String>,
    pub destination: Destination,
}

impl MoveOption {
    /// The icon the menus and the picker show: Inbox, Archive or Tag.
    pub fn icon(&self) -> &'static str {
        match self.destination {
            Destination::Inbox => "inbox",
            Destination::Archive => "archive",
            Destination::Sent { .. } => "send",
            Destination::Folder { .. } => "tag",
        }
    }
}

/// What `moveOptions` and `moveThreads` read of a conversation (`ThreadSummary`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub id: String,
    pub account_id: String,
    pub folder_id: String,
    pub in_inbox: bool,
    pub in_sent: bool,
    pub is_draft: bool,
    pub is_archived: bool,
    pub is_trash: bool,
    pub is_spam: bool,
    pub snooze_until: Option<i64>,
}

impl From<&Thread> for Target {
    fn from(t: &Thread) -> Target {
        Target {
            id: t.id.clone(),
            account_id: t.account_id.clone(),
            folder_id: t.folder_id.clone(),
            in_inbox: t.folder == "inbox",
            in_sent: t.folder == "sent",
            is_draft: t.is_draft,
            is_archived: t.archived,
            is_trash: t.folder == "trash",
            is_spam: t.folder == "spam",
            snooze_until: t.snooze_until,
        }
    }
}

/// `folderSegments` (src/lib/mailboxOrganization.ts): a folder's path, from the server's
/// listing, else from a Gmail label's name, else the name whole.
pub fn folder_segments(folder: &Folder, gmail: bool) -> Vec<String> {
    let fallback = folder.imap_path.clone().unwrap_or_else(|| folder.name.clone());
    let path: Vec<String> = match &folder.path_segments {
        Some(path) => path.clone(),
        None if gmail => fallback.split('/').map(str::to_owned).collect(),
        None => vec![fallback.clone()],
    };
    if !path.is_empty() && path.iter().all(|s| !s.is_empty()) { path } else { vec![fallback] }
}

/// `moveOptions`: the Inbox when one of them is elsewhere, the archive when one isn't
/// archived, then each custom folder whose full path exists exactly once in every source
/// mailbox (each mailbox's own folder id), leaving out the folder they are all in already.
pub fn move_options(
    targets: &[Target],
    folders: &[Folder],
    current_folder_id: Option<&str>,
    mailboxes: &[Account],
    lang: Lang,
) -> Vec<MoveOption> {
    if targets.is_empty() {
        return Vec::new();
    }
    let mut accounts: Vec<&str> = Vec::new();
    for t in targets {
        if !accounts.contains(&t.account_id.as_str()) {
            accounts.push(&t.account_id);
        }
    }
    let mut options = Vec::new();
    if targets.iter().any(|t| !t.in_inbox || t.is_trash || t.is_spam) {
        options.push(MoveOption { key: "inbox".into(), name: lang.t("收件箱"), mailbox: None, color: None, destination: Destination::Inbox });
    }
    if targets.iter().any(|t| !t.is_archived || t.is_trash || t.is_spam) {
        options.push(MoveOption { key: "archive".into(), name: lang.t("归档邮件"), mailbox: None, color: None, destination: Destination::Archive });
    }
    // Gmail's API reserves SENT for delivery. IMAP accounts use the catalog's
    // actual Sent folder in preference to the initial placeholder.
    let can_file_sent = !targets.iter().any(|t| t.is_draft) && targets.iter().any(|t| !t.in_sent)
        && !mailboxes.iter().any(|a| accounts.contains(&a.id.as_str()) && a.provider == "gmail" && a.auth_method == "oauth");
    if can_file_sent {
        let folder_ids: Option<Vec<_>> = accounts.iter().map(|&account| {
            folders.iter().filter(|f| f.account_id == account && f.role == "sent")
                .min_by_key(|f| f.id == format!("{account}:sent"))
                .map(|f| (f.account_id.clone(), f.id.clone()))
        }).collect();
        if let Some(folder_ids) = folder_ids {
            options.push(MoveOption { key: "sent".into(), name: lang.t("已发送"), mailbox: None, color: None, destination: Destination::Sent { folder_ids } });
        }
    }
    let gmail: HashSet<&str> = mailboxes.iter().filter(|a| a.gmail_labels).map(|a| a.id.as_str()).collect();
    // Paths in the order they first appear, each with its folders per mailbox.
    let mut by_path: Vec<(Vec<String>, Vec<(&str, Vec<&Folder>)>)> = Vec::new();
    for folder in folders {
        if folder.role != "label" || !accounts.contains(&folder.account_id.as_str()) {
            continue;
        }
        let gmail_label = gmail.contains(folder.account_id.as_str()) && !folder.is_system;
        // A legacy catalog can hold only the leaf name: wait for a server listing before
        // treating that name as a path shared across mailboxes.
        if accounts.len() > 1 && !gmail_label && folder.path_segments.as_ref().is_none_or(|p| p.is_empty()) {
            continue;
        }
        if accounts.len() > 1 && folder.path_segments.as_ref().is_some_and(|p| p.iter().any(String::is_empty)) {
            continue;
        }
        let path = folder_segments(folder, gmail_label);
        let at = match by_path.iter().position(|(p, _)| *p == path) {
            Some(at) => at,
            None => {
                by_path.push((path, Vec::new()));
                by_path.len() - 1
            }
        };
        let owners = &mut by_path[at].1;
        match owners.iter_mut().find(|(a, _)| *a == folder.account_id) {
            Some((_, matches)) => matches.push(folder),
            None => owners.push((&folder.account_id, vec![folder])),
        }
    }
    for (_, owners) in &by_path {
        let owned = |id: &str| owners.iter().find(|(a, _)| *a == id).map(|(_, f)| f.as_slice());
        if !accounts.iter().all(|id| owned(id).is_some_and(|f| f.len() == 1)) {
            continue;
        }
        let matched: Vec<&Folder> = accounts.iter().filter_map(|id| owned(id).map(|f| f[0])).collect();
        let folder_ids: Vec<(String, String)> = matched.iter().map(|f| (f.account_id.clone(), f.id.clone())).collect();
        if folder_ids.len() == 1 && current_folder_id == Some(folder_ids[0].1.as_str()) {
            continue;
        }
        let destination = Destination::Folder { name: String::new(), folder_ids };
        if targets.iter().all(|t| destination.folder_for(&t.account_id) == Some(t.folder_id.as_str())) {
            continue;
        }
        let Destination::Folder { folder_ids, .. } = destination else { continue };
        let first = matched[0];
        let name = folder_segments(first, gmail.contains(first.account_id.as_str()) && !first.is_system).join(" › ");
        let mailbox = if accounts.len() == 1 {
            mailboxes.iter().find(|a| a.id == accounts[0]).map(|a| a.mailbox_name().to_owned())
        } else {
            Some(lang.tf("{0} 个账号", &[&accounts.len().to_string()]))
        };
        let ids: Vec<&str> = folder_ids.iter().map(|(_, id)| id.as_str()).collect();
        options.push(MoveOption {
            key: format!("folder:{}", ids.join("|")),
            name: name.clone(),
            mailbox,
            color: first.color.clone(),
            destination: Destination::Folder { name, folder_ids },
        });
    }
    options
}

/// `recentMoveTargets`: the saved list (a JSON array of destination keys), most recent first.
pub fn parse_recent(saved: Option<&str>) -> Vec<String> {
    let Some(value) = saved.and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok()) else { return Vec::new() };
    match value {
        serde_json::Value::Array(items) => items.into_iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    }
}

/// `rememberMoveTarget`: the destination's keys first, then the rest, at most twelve.
pub fn remember(destination: &Destination, recent: &[String]) -> Vec<String> {
    let keys = destination.keys();
    let mut next: Vec<String> = keys.clone();
    next.extend(recent.iter().filter(|k| !keys.contains(k)).cloned());
    next.truncate(RECENT_MAX);
    next
}

/// The recent list once the saved one has been read: what was remembered meanwhile first,
/// then the saved entries not already there, at most twelve.
pub fn merge_recent(newer: &[String], saved: &[String]) -> Vec<String> {
    let mut next = newer.to_vec();
    next.extend(saved.iter().filter(|k| !newer.contains(k)).cloned());
    next.truncate(RECENT_MAX);
    next
}

/// `recentRank`: where the option is in the recent list (`None` for never used).
pub fn recent_rank(option: &MoveOption, recent: &[String]) -> Option<usize> {
    option.destination.keys().iter().filter_map(|k| recent.iter().position(|r| r == k)).min()
}

/// The reader's 移到 submenu: every option, the recently used first (`moveChoices`).
pub fn by_recent_use(options: Vec<MoveOption>, recent: &[String]) -> Vec<MoveOption> {
    let mut ranked: Vec<(Option<usize>, MoveOption)> = options.into_iter().map(|o| (recent_rank(&o, recent), o)).collect();
    // Never used sorts last; the sort is stable, keeping the options' own order otherwise.
    ranked.sort_by_key(|(rank, _)| rank.unwrap_or(usize::MAX));
    ranked.into_iter().map(|(_, o)| o).collect()
}

/// The picker's `matchScore`: 0 = no match; a prefix beats a word start, which beats a
/// substring, which beats letters in order. `query` is already trimmed and lower-cased.
pub fn match_score(name: &str, query: &str) -> u8 {
    if query.is_empty() {
        return 1;
    }
    let text: Vec<char> = name.to_lowercase().chars().collect();
    let q: Vec<char> = query.chars().collect();
    if text.starts_with(&q) {
        return 4;
    }
    if let Some(at) = (1..=text.len().saturating_sub(q.len())).find(|&i| text[i..].starts_with(&q)) {
        let before = text[at - 1];
        return if before.is_whitespace() || matches!(before, '/' | '.' | '_' | '-') { 3 } else { 2 };
    }
    let mut from = 0;
    for ch in q {
        match text[from.min(text.len())..].iter().position(|&c| c == ch) {
            Some(i) => from += i + 1,
            None => return 0,
        }
    }
    1
}

/// The picker's two lists, as indices into `options`: the recently used ones (at most five)
/// and the rest. A query leaves one list, best matches first.
pub fn picker_rows(options: &[MoveOption], query: &str, recent: &[String]) -> (Vec<usize>, Vec<usize>) {
    let q = query.trim().to_lowercase();
    let mut scored: Vec<(usize, u8, usize)> = options
        .iter()
        .enumerate()
        .map(|(index, option)| {
            let text = match &option.mailbox {
                Some(m) if !m.is_empty() => format!("{} {m}", option.name),
                _ => option.name.clone(),
            };
            (index, match_score(&text, &q), recent_rank(option, recent).unwrap_or(usize::MAX))
        })
        .filter(|(_, score, _)| *score > 0)
        .collect();
    if !q.is_empty() {
        scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)).then(a.0.cmp(&b.0)));
        return (Vec::new(), scored.into_iter().map(|(i, _, _)| i).collect());
    }
    let mut used: Vec<(usize, u8, usize)> = scored.iter().copied().filter(|r| r.2 != usize::MAX).collect();
    used.sort_by_key(|r| r.2);
    used.truncate(RECENT_SHOWN);
    let used: Vec<usize> = used.into_iter().map(|r| r.0).collect();
    let others = scored.into_iter().map(|r| r.0).filter(|i| !used.contains(i)).collect();
    (used, others)
}

/// One call `moveThreads` makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveCall {
    /// To a folder of their account (`move` with `targetFolderId`).
    Folder(Vec<String>, String),
    /// Back to the Inbox (`unarchive`).
    Inbox(Vec<String>),
    /// To the archive (`archive`).
    Archive(Vec<String>),
}

impl MoveCall {
    pub fn ids(&self) -> &[String] {
        match self {
            MoveCall::Folder(ids, _) | MoveCall::Inbox(ids) | MoveCall::Archive(ids) => ids,
        }
    }
}

/// `moveThreads`' calls: one per target folder for the conversations not in it yet, or one
/// unarchive / archive for those not there yet. None means they are all there already.
pub fn move_calls(targets: &[Target], destination: &Destination) -> Vec<MoveCall> {
    match destination {
        Destination::Folder { .. } | Destination::Sent { .. } => {
            let mut by_folder: Vec<(String, Vec<String>)> = Vec::new();
            for t in targets {
                let Some(folder_id) = destination.folder_for(&t.account_id) else { continue };
                let already_there = match destination {
                    Destination::Sent { .. } => t.in_sent,
                    _ => t.folder_id == folder_id,
                };
                if already_there {
                    continue;
                }
                match by_folder.iter_mut().find(|(f, _)| f == folder_id) {
                    Some((_, ids)) => ids.push(t.id.clone()),
                    None => by_folder.push((folder_id.to_owned(), vec![t.id.clone()])),
                }
            }
            by_folder.into_iter().map(|(folder, ids)| MoveCall::Folder(ids, folder)).collect()
        }
        Destination::Inbox | Destination::Archive => {
            let inbox = *destination == Destination::Inbox;
            let ids: Vec<String> = targets
                .iter()
                .filter(|t| t.is_trash || t.is_spam || !(if inbox { t.in_inbox } else { t.is_archived }))
                .map(|t| t.id.clone())
                .collect();
            match (ids.is_empty(), inbox) {
                (true, _) => Vec::new(),
                (false, true) => vec![MoveCall::Inbox(ids)],
                (false, false) => vec![MoveCall::Archive(ids)],
            }
        }
    }
}

/// One action of the way back (`ReturnStep`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReturnStep {
    Trash,
    Spam,
    Unarchive,
    Snooze(i64),
    Archive,
    Move(String),
}

/// `returnTrip`: the actions that put a moved conversation back where it was.
pub fn return_trip(t: &Target) -> Vec<ReturnStep> {
    if t.is_trash {
        return vec![ReturnStep::Trash];
    }
    if t.is_spam {
        return vec![ReturnStep::Spam];
    }
    if let Some(until) = t.snooze_until.filter(|&u| u != 0) {
        return vec![if t.is_archived { ReturnStep::Archive } else { ReturnStep::Unarchive }, ReturnStep::Snooze(until)];
    }
    if t.in_inbox {
        return vec![ReturnStep::Unarchive];
    }
    if t.is_archived || t.folder_id.is_empty() {
        return vec![ReturnStep::Archive];
    }
    vec![ReturnStep::Move(t.folder_id.clone())]
}

/// `undoMove`'s groups: conversations with the same way back go together, in the order the
/// ways first appear.
pub fn group_trips(trips: &[(String, Vec<ReturnStep>)]) -> Vec<(Vec<String>, Vec<ReturnStep>)> {
    let mut groups: Vec<(Vec<String>, Vec<ReturnStep>)> = Vec::new();
    for (id, steps) in trips {
        match groups.iter_mut().find(|(_, s)| s == steps) {
            Some((ids, _)) => ids.push(id.clone()),
            None => groups.push((vec![id.clone()], steps.clone())),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, name: &str, gmail: bool) -> Account {
        Account {
            id: id.into(),
            email: format!("{id}@example.test"),
            display_name: name.into(),
            provider: if gmail { "gmail".into() } else { "customImap".into() },
            color: "#397afb".into(),
            unread: 0,
            gmail_labels: gmail,
            alias: String::new(),
            auth_method: if gmail { "oauth".into() } else { "password".into() },
            group: String::new(),
            needs_reauth: false,
            pop3: false,
        }
    }

    fn label(id: &str, account: &str, name: &str) -> Folder {
        Folder {
            id: id.into(),
            account_id: account.into(),
            role: "label".into(),
            name: name.into(),
            unread: 0,
            total: 0,
            color: None,
            path_segments: None,
            imap_path: None,
            is_system: false,
            is_hidden: false,
        }
    }

    fn inbox_thread(id: &str, account: &str) -> Target {
        Target {
            id: id.into(),
            account_id: account.into(),
            folder_id: format!("{account}:inbox"),
            in_inbox: true,
            in_sent: false,
            is_draft: false,
            is_archived: false,
            is_trash: false,
            is_spam: false,
            snooze_until: None,
        }
    }

    #[test]
    fn sent_uses_each_mailboxs_real_folder_and_skips_existing_sent_rows() {
        let boxes = [account("a", "First", false), account("b", "Second", false)];
        let sent = |id, owner| Folder { role: "sent".into(), ..label(id, owner, "Sent") };
        let folders = [sent("a:sent", "a"), sent("A", "a"), sent("B", "b")];
        let mut threads = [inbox_thread("one", "a"), inbox_thread("two", "b")];
        let options = move_options(&threads, &folders, None, &boxes, Lang::ZhCn);
        let target = options.iter().find(|o| o.key == "sent").unwrap();
        assert_eq!(target.name, "已发送");
        assert_eq!(target.icon(), "send");
        assert_eq!(move_calls(&threads, &target.destination), [
            MoveCall::Folder(vec!["one".into()], "A".into()), MoveCall::Folder(vec!["two".into()], "B".into()),
        ]);
        threads[0].in_sent = true;
        assert_eq!(move_calls(&threads, &target.destination), [MoveCall::Folder(vec!["two".into()], "B".into())]);
        threads[1].in_sent = true;
        assert!(!move_options(&threads, &folders, None, &boxes, Lang::ZhCn).iter().any(|o| o.key == "sent"));
    }

    fn names(options: &[MoveOption]) -> Vec<(String, Option<String>)> {
        options.iter().map(|o| (o.name.clone(), o.mailbox.clone())).collect()
    }

    /// The reference window: t01 in Alex Chen's (Gmail) Inbox, with the labels 旅行 and 账单.
    #[test]
    fn an_inbox_conversation_can_go_to_the_archive_and_its_mailbox_labels() {
        let mailboxes = [account("acct-personal", "Alex Chen", true), account("acct-work", "Lumen", false)];
        let mut travel = label("acct-personal:旅行", "acct-personal", "旅行");
        travel.color = Some("#2f9e44".into());
        let folders = [travel, label("acct-personal:账单", "acct-personal", "账单"), label("acct-work:x", "acct-work", "Other")];
        let options = move_options(&[inbox_thread("t01", "acct-personal")], &folders, None, &mailboxes, Lang::ZhCn);
        assert_eq!(
            names(&options),
            vec![
                ("归档邮件".into(), None),
                ("旅行".into(), Some("Alex Chen".into())),
                ("账单".into(), Some("Alex Chen".into())),
            ]
        );
        assert_eq!(options[1].key, "folder:acct-personal:旅行");
        assert_eq!(options[1].color.as_deref(), Some("#2f9e44"));
        assert_eq!(options[1].icon(), "tag");
        assert_eq!(
            options[2].destination,
            Destination::Folder { name: "账单".into(), folder_ids: vec![("acct-personal".into(), "acct-personal:账单".into())] }
        );
        // In English the fixed destinations are translated, folder names are not.
        let en = move_options(&[inbox_thread("t01", "acct-personal")], &folders, None, &mailboxes, Lang::En);
        assert_eq!(en[0].name, "Archive");
        assert_eq!(en[1].name, "旅行");
    }

    #[test]
    fn the_inbox_is_offered_to_mail_outside_it_and_the_archive_to_mail_not_archived() {
        let mut archived = inbox_thread("a", "m");
        archived.in_inbox = false;
        archived.is_archived = true;
        let options = move_options(&[archived.clone()], &[], None, &[], Lang::ZhCn);
        assert_eq!(options.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["inbox"]);
        // Trash and Junk can go to both, whatever else is marked.
        let mut trash = archived.clone();
        trash.is_trash = true;
        let options = move_options(&[trash], &[], None, &[], Lang::ZhCn);
        assert_eq!(options.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(), ["inbox", "archive"]);
        assert!(move_options(&[], &[label("f", "m", "x")], None, &[], Lang::ZhCn).is_empty());
    }

    #[test]
    fn the_folder_they_are_all_in_and_the_open_folder_are_left_out() {
        let folders = [label("f1", "m", "Projects"), label("f2", "m", "Receipts")];
        let mut t = inbox_thread("t", "m");
        t.folder_id = "f1".into();
        t.in_inbox = false;
        let keys = |o: Vec<MoveOption>| o.into_iter().map(|o| o.key).collect::<Vec<_>>();
        assert_eq!(keys(move_options(&[t.clone()], &folders, None, &[], Lang::ZhCn)), ["inbox", "archive", "folder:f2"]);
        // Looking at Receipts, it isn't offered either.
        assert_eq!(keys(move_options(&[t.clone()], &folders, Some("f2"), &[], Lang::ZhCn)), ["inbox", "archive"]);
        // One of two elsewhere: the folder is still offered.
        let other = inbox_thread("u", "m");
        assert_eq!(keys(move_options(&[t, other], &folders, None, &[], Lang::ZhCn)), ["inbox", "archive", "folder:f1", "folder:f2"]);
    }

    /// tests/browser/account-sync.test.mjs (`legacyMoveOptions`): a folder shared by two
    /// mailboxes only once both listings give its full path; then each keeps its own id.
    #[test]
    fn a_folder_shared_by_two_mailboxes_needs_a_verified_path() {
        let mut first = label("label-1", "work", "Projects");
        first.imap_path = None;
        let mut second = label("legacy-second", "personal", "Projects");
        second.imap_path = None;
        let targets = [inbox_thread("thread-1", "work"), inbox_thread("thread-2", "personal")];
        let folders_only = |o: Vec<MoveOption>| o.into_iter().filter(|o| matches!(o.destination, Destination::Folder { .. })).collect::<Vec<_>>();
        assert!(folders_only(move_options(&targets, &[first.clone(), second.clone()], None, &[], Lang::ZhCn)).is_empty());
        let path = Some(vec!["INBOX".to_owned(), "Work".to_owned(), "Projects".to_owned()]);
        first.path_segments = path.clone();
        second.path_segments = path;
        let shared = folders_only(move_options(&targets, &[first, second], None, &[], Lang::ZhCn));
        assert_eq!(shared.len(), 1);
        assert_eq!(
            shared[0].destination,
            Destination::Folder {
                name: "INBOX › Work › Projects".into(),
                folder_ids: vec![("work".into(), "label-1".into()), ("personal".into(), "legacy-second".into())],
            }
        );
        assert_eq!(shared[0].mailbox.as_deref(), Some("2 个账号"));
        assert_eq!(shared[0].key, "folder:label-1|legacy-second");
    }

    #[test]
    fn a_path_that_is_ambiguous_or_missing_in_one_mailbox_is_not_offered() {
        let path = |p: &[&str]| Some(p.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let mut a = label("a", "work", "X");
        a.path_segments = path(&["Team", "X"]);
        let mut b1 = label("b1", "home", "X");
        b1.path_segments = path(&["Team", "X"]);
        let mut b2 = b1.clone();
        b2.id = "b2".into();
        let targets = [inbox_thread("1", "work"), inbox_thread("2", "home")];
        let folders = |o: Vec<MoveOption>| o.into_iter().filter(|o| o.key.starts_with("folder:")).count();
        assert_eq!(folders(move_options(&targets, &[a.clone(), b1.clone(), b2], None, &[], Lang::ZhCn)), 0, "two in one mailbox");
        assert_eq!(folders(move_options(&targets, &[a.clone()], None, &[], Lang::ZhCn)), 0, "missing in one");
        let mut blank = b1.clone();
        blank.path_segments = path(&["Team", ""]);
        assert_eq!(folders(move_options(&targets, &[a, blank], None, &[], Lang::ZhCn)), 0, "an empty segment");
    }

    #[test]
    fn gmail_labels_split_on_slashes_and_mailboxes_use_their_alias() {
        let mut gmail = account("g", "Alex", true);
        gmail.alias = "私人".into();
        let folders = [label("g:1", "g", "Work/Receipts"), label("i:1", "i", "Work/Receipts")];
        let gm = move_options(&[inbox_thread("t", "g")], &folders, None, &[gmail], Lang::ZhCn);
        assert_eq!(names(&gm)[1], ("Work › Receipts".into(), Some("私人".into())));
        // An IMAP folder's name is one segment, and an account without a display name shows its address.
        let mut imap = account("i", "", false);
        imap.email = "me@example.test".into();
        let im = move_options(&[inbox_thread("t", "i")], &folders, None, &[imap], Lang::ZhCn);
        assert_eq!(names(&im)[1], ("Work/Receipts".into(), Some("me@example.test".into())));
        // A server listing's path wins over the name.
        let mut listed = label("x", "i", "Receipts");
        listed.path_segments = Some(vec!["Work".into(), "Receipts".into()]);
        assert_eq!(folder_segments(&listed, false), ["Work", "Receipts"]);
        let mut odd = label("y", "g", "a//b");
        odd.imap_path = None;
        assert_eq!(folder_segments(&odd, true), ["a//b"], "an empty part keeps the whole name");
    }

    #[test]
    fn gmail_is_recognised_by_oauth_or_its_imap_server() {
        use crate::model::uses_gmail_labels;
        assert!(uses_gmail_labels("gmail", "oauth", ""));
        assert!(!uses_gmail_labels("gmail", "password", "imap.example.test"));
        assert!(uses_gmail_labels("customImap", "password", " IMAP.Gmail.com. "));
        assert!(uses_gmail_labels("customImap", "password", "imap.googlemail.com"));
        assert!(!uses_gmail_labels("outlook", "oauth", "outlook.office365.com"));
    }

    fn option(key: &str, name: &str, destination: Destination) -> MoveOption {
        MoveOption { key: key.into(), name: name.into(), mailbox: None, color: None, destination }
    }

    fn folder_option(id: &str, name: &str, mailbox: &str) -> MoveOption {
        MoveOption {
            key: format!("folder:{id}"),
            name: name.into(),
            mailbox: Some(mailbox.into()),
            color: None,
            destination: Destination::Folder { name: name.into(), folder_ids: vec![("m".into(), id.into())] },
        }
    }

    #[test]
    fn the_recent_list_puts_the_last_destination_first_and_keeps_twelve() {
        let recent = vec!["archive".to_owned(), "f1".to_owned()];
        assert_eq!(remember(&Destination::Inbox, &recent), ["inbox", "archive", "f1"]);
        assert_eq!(remember(&Destination::Archive, &recent), ["archive", "f1"]);
        let shared = Destination::Folder { name: "X".into(), folder_ids: vec![("a".into(), "f1".into()), ("b".into(), "f9".into())] };
        assert_eq!(remember(&shared, &recent), ["f1", "f9", "archive"]);
        let long: Vec<String> = (0..20).map(|i| format!("f{i}")).collect();
        let kept = remember(&Destination::Inbox, &long);
        assert_eq!(kept.len(), RECENT_MAX);
        assert_eq!(kept[0], "inbox");
        assert_eq!(kept[11], "f10");
    }

    #[test]
    fn the_saved_list_is_read_leniently() {
        assert_eq!(parse_recent(Some(r#"["inbox", 3, "f1", null]"#)), ["inbox", "f1"]);
        assert!(parse_recent(Some("{}")).is_empty());
        assert!(parse_recent(Some("not json")).is_empty());
        assert!(parse_recent(None).is_empty());
    }

    #[test]
    fn a_move_made_before_the_saved_list_arrives_stays_first() {
        let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Nothing remembered yet: the saved list as it is.
        assert_eq!(merge_recent(&[], &strings(&["f1", "inbox"])), ["f1", "inbox"]);
        // Archived meanwhile: kept first, the saved ones after it without repeats.
        assert_eq!(merge_recent(&strings(&["archive"]), &strings(&["f1", "archive", "inbox"])), ["archive", "f1", "inbox"]);
        let saved: Vec<String> = (0..12).map(|i| format!("f{i}")).collect();
        let merged = merge_recent(&strings(&["new"]), &saved);
        assert_eq!(merged.len(), RECENT_MAX);
        assert_eq!((merged[0].as_str(), merged[11].as_str()), ("new", "f10"));
    }

    #[test]
    fn rank_is_the_best_position_of_any_of_the_options_folders() {
        let recent = vec!["x".to_owned(), "f9".to_owned(), "archive".to_owned()];
        let shared = option("s", "S", Destination::Folder { name: "S".into(), folder_ids: vec![("a".into(), "f1".into()), ("b".into(), "f9".into())] });
        assert_eq!(recent_rank(&shared, &recent), Some(1));
        assert_eq!(recent_rank(&option("archive", "A", Destination::Archive), &recent), Some(2));
        assert_eq!(recent_rank(&option("inbox", "I", Destination::Inbox), &recent), None);
        // The reader's submenu: used ones first by recency, then the rest in their own order.
        let options = vec![
            option("inbox", "收件箱", Destination::Inbox),
            option("archive", "归档邮件", Destination::Archive),
            folder_option("f1", "旅行", "Alex"),
            folder_option("f9", "账单", "Alex"),
        ];
        let sorted = by_recent_use(options, &recent);
        assert_eq!(sorted.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["账单", "归档邮件", "收件箱", "旅行"]);
    }

    #[test]
    fn match_scores_rank_prefix_word_start_substring_then_scattered_letters() {
        assert_eq!(match_score("Receipts", ""), 1);
        assert_eq!(match_score("Receipts", "rec"), 4);
        assert_eq!(match_score("Work/Receipts", "rec"), 3);
        assert_eq!(match_score("旅行 Alex Chen", "a"), 3);
        assert_eq!(match_score("Bills", "ll"), 2);
        assert_eq!(match_score("Receipts", "rpt"), 1);
        assert_eq!(match_score("Receipts", "zz"), 0);
        assert_eq!(match_score("归档邮件", "邮件"), 2);
        assert_eq!(match_score("账单 Alex Chen", "账"), 4);
    }

    #[test]
    fn the_picker_lists_up_to_five_recent_destinations_then_the_rest() {
        let options: Vec<MoveOption> = (0..8).map(|i| folder_option(&format!("f{i}"), &format!("F{i}"), "M")).collect();
        let recent: Vec<String> = ["f6", "f2", "x", "f0", "f7", "f5", "f1"].iter().map(|s| s.to_string()).collect();
        let (used, others) = picker_rows(&options, "", &recent);
        assert_eq!(used, [6, 2, 0, 7, 5]);
        assert_eq!(others, [1, 3, 4]);
        // Nothing used: one list in the options' order.
        assert_eq!(picker_rows(&options, "  ", &[]), (vec![], (0..8).collect()));
    }

    #[test]
    fn a_query_gives_one_list_best_match_first_then_recent_then_order() {
        let options = vec![
            option("archive", "归档邮件", Destination::Archive),
            folder_option("f1", "旅行", "Alex Chen"),
            folder_option("f2", "账单", "Alex Chen"),
            folder_option("f3", "Alerts", "Lumen"),
        ];
        // "a": Alerts starts with it; the others have it at a word start (in the mailbox).
        assert_eq!(picker_rows(&options, " A ", &[]), (vec![], vec![3, 1, 2]));
        // Among equals, the recently used one first.
        assert_eq!(picker_rows(&options, "a", &["f2".to_owned()]), (vec![], vec![3, 2, 1]));
        assert_eq!(picker_rows(&options, "zz", &[]), (vec![], vec![]));
    }

    #[test]
    fn a_move_makes_one_call_per_folder_for_what_is_not_there_yet() {
        let mut a = inbox_thread("a", "work");
        let b = inbox_thread("b", "home");
        let mut c = inbox_thread("c", "work");
        c.folder_id = "w-proj".into();
        let shared = Destination::Folder {
            name: "Projects".into(),
            folder_ids: vec![("work".into(), "w-proj".into()), ("home".into(), "h-proj".into())],
        };
        let targets = [a.clone(), b.clone(), c.clone()];
        assert_eq!(
            move_calls(&targets, &shared),
            vec![MoveCall::Folder(vec!["a".into()], "w-proj".into()), MoveCall::Folder(vec!["b".into()], "h-proj".into())]
        );
        assert!(move_calls(&[c], &shared).is_empty(), "already there: 已在「Projects」中");
        // The Inbox and the archive take what isn't there yet, and anything in Trash or Junk.
        assert!(move_calls(&[a.clone()], &Destination::Inbox).is_empty());
        assert_eq!(move_calls(&[a.clone(), b.clone()], &Destination::Archive), vec![MoveCall::Archive(vec!["a".into(), "b".into()])]);
        a.is_trash = true;
        a.in_inbox = false;
        assert_eq!(move_calls(&[a, b], &Destination::Inbox), vec![MoveCall::Inbox(vec!["a".into()])]);
        assert_eq!(Destination::Archive.name(Lang::ZhCn), "归档邮件");
        assert_eq!(shared.name(Lang::En), "Projects");
    }

    #[test]
    fn the_way_back_depends_on_where_each_conversation_was() {
        let inbox = inbox_thread("i", "m");
        assert_eq!(return_trip(&inbox), [ReturnStep::Unarchive]);
        let mut trash = inbox.clone();
        trash.is_trash = true;
        trash.snooze_until = Some(5);
        assert_eq!(return_trip(&trash), [ReturnStep::Trash]);
        let mut spam = inbox.clone();
        spam.is_spam = true;
        assert_eq!(return_trip(&spam), [ReturnStep::Spam]);
        let mut snoozed = inbox.clone();
        snoozed.in_inbox = false;
        snoozed.snooze_until = Some(1_800_000_000_000);
        assert_eq!(return_trip(&snoozed), [ReturnStep::Unarchive, ReturnStep::Snooze(1_800_000_000_000)]);
        snoozed.is_archived = true;
        assert_eq!(return_trip(&snoozed), [ReturnStep::Archive, ReturnStep::Snooze(1_800_000_000_000)]);
        let mut archived = inbox.clone();
        archived.in_inbox = false;
        archived.is_archived = true;
        archived.folder_id = "m:label".into();
        assert_eq!(return_trip(&archived), [ReturnStep::Archive]);
        let mut nowhere = inbox.clone();
        nowhere.in_inbox = false;
        nowhere.folder_id = String::new();
        assert_eq!(return_trip(&nowhere), [ReturnStep::Archive]);
        let mut filed = inbox.clone();
        filed.in_inbox = false;
        filed.folder_id = "m:旅行".into();
        assert_eq!(return_trip(&filed), [ReturnStep::Move("m:旅行".into())]);
    }

    #[test]
    fn conversations_with_the_same_way_back_are_undone_together() {
        let trips = vec![
            ("a".to_owned(), vec![ReturnStep::Unarchive]),
            ("b".to_owned(), vec![ReturnStep::Move("f".into())]),
            ("c".to_owned(), vec![ReturnStep::Unarchive]),
            ("d".to_owned(), vec![ReturnStep::Unarchive, ReturnStep::Snooze(7)]),
        ];
        assert_eq!(
            group_trips(&trips),
            vec![
                (vec!["a".to_owned(), "c".to_owned()], vec![ReturnStep::Unarchive]),
                (vec!["b".to_owned()], vec![ReturnStep::Move("f".into())]),
                (vec!["d".to_owned()], vec![ReturnStep::Unarchive, ReturnStep::Snooze(7)]),
            ]
        );
    }

    #[test]
    fn a_threads_marks_become_its_targets_flags() {
        let thread = |folder: &str, archived: bool| Thread {
            id: "t".into(),
            account_id: "m".into(),
            sender_name: String::new(),
            sender_email: String::new(),
            subject: String::new(),
            snippet: String::new(),
            date_ms: 0,
            unread: false,
            starred: false,
            attachments: false,
            message_count: 1,
            labels: Vec::new(),
            otp: None,
            body: crate::model::BodySource::Stored,
            folder: folder.into(),
            snooze_until: None,
            previous_folder: None,
            is_draft: false,
            folder_id: "m:inbox".into(),
            archived,
            needs_reply: false,
            triage_category: None,
            security_risk: None,
            answered: false,
        };
        let t = Target::from(&thread("inbox", false));
        assert!(t.in_inbox && !t.is_archived && !t.is_trash && !t.is_spam);
        let t = Target::from(&thread("snoozed", true));
        assert!(!t.in_inbox && t.is_archived);
        assert!(Target::from(&thread("trash", false)).is_trash);
        assert!(Target::from(&thread("spam", false)).is_spam);
    }
}
