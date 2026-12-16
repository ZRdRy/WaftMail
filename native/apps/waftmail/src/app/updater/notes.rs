//! What an update changes, as the notes dialog lists it (src/lib/updateNotes.ts):
//! `updateNotePoints`, the plain notes as separate points, and `updateHistory`, the manifest's
//! notes of every version since the installed one, grouped by kind. Tests: the desktop's
//! tests/unit/updateNotes.test.mjs, case by case.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

/// "- text", "1. text", "2) text", "3、text"; a mark with nothing after it is an empty point.
static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[-*•·](?:\s+|$)|\d+[.)]\s+|\d+、\s*)(.*)$").unwrap());
/// Headings ("## 更新内容") only label the list.
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#{1,6}\s").unwrap());
static VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^v?(\d+)\.(\d+)\.(\d+)$").unwrap());

/// `updateNotePoints`: each point of the notes without its list mark. A line that does not
/// start a new point belongs to the one before it; a blank line ends a point.
pub(crate) fn update_note_points(notes: Option<&str>) -> Vec<String> {
    let mut points: Vec<String> = Vec::new();
    let mut open = false;
    for raw in notes.unwrap_or_default().split('\n') {
        // `split(/\r?\n/)`, then `trim()`: the `\r` goes with the rest of the white space.
        let line = js_trim(raw);
        if line.is_empty() {
            open = false;
            continue;
        }
        if let Some(mark) = MARK.captures(line) {
            let text = js_trim(mark.get(1).map_or("", |m| m.as_str()));
            if !text.is_empty() {
                points.push(text.to_owned());
                open = true;
            }
        } else if HEADING.is_match(line) {
            open = false;
        } else if open {
            let last = points.last_mut().expect("an open point");
            if needs_space(last, line) {
                last.push(' ');
            }
            last.push_str(line);
        } else {
            points.push(line.to_owned());
            open = true;
        }
    }
    points
}

/// JavaScript's `trim()`: white space and line ends, which Rust's `trim` also removes.
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// Latin text is joined with a space; Chinese and Japanese text continues without one.
fn needs_space(before: &str, after: &str) -> bool {
    let cjk = |c: Option<char>| {
        c.is_some_and(|c| matches!(c, '\u{3000}'..='\u{303f}' | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ff00}'..='\u{ffef}'))
    };
    !cjk(before.chars().last()) && !cjk(after.chars().next())
}

/// The kinds of change, in reading order (`UPDATE_NOTE_KINDS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteKind {
    New,
    Improved,
    Fixed,
}

impl NoteKind {
    const ALL: [NoteKind; 3] = [NoteKind::New, NoteKind::Improved, NoteKind::Fixed];

    fn key(self) -> &'static str {
        match self {
            NoteKind::New => "new",
            NoteKind::Improved => "improved",
            NoteKind::Fixed => "fixed",
        }
    }

    /// `kindLabel`.
    pub(crate) fn label(self) -> &'static str {
        match self {
            NoteKind::New => "新功能",
            NoteKind::Improved => "改进",
            NoteKind::Fixed => "修复",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Note {
    pub text: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    pub kind: NoteKind,
    pub notes: Vec<Note>,
}

/// `UpdateHistory`: the versions the notes come from, newest first, and the kinds that have
/// notes, each note naming the version it shipped in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct History {
    pub versions: Vec<String>,
    pub groups: Vec<Group>,
}

fn version_parts(version: &Value) -> Option<[u64; 3]> {
    let text = version.as_str()?;
    let parts = VERSION.captures(js_trim(text))?;
    let n = |i: usize| parts.get(i).and_then(|m| m.as_str().parse::<u64>().ok());
    Some([n(1)?, n(2)?, n(3)?])
}

/// `updateHistory`: what changed in every version after `installed`, up to `offered`, in the
/// interface's language (Chinese for Chinese interfaces, English otherwise, each falling back
/// to the other). None when the manifest has no usable history for this update: the dialog
/// shows the plain notes then.
pub(crate) fn update_history(history: &Value, installed: Option<&str>, offered: &str, language: &str) -> Option<History> {
    let newest = version_parts(&Value::String(offered.to_owned()))?;
    let history = history.as_array()?;
    let current = installed.and_then(|v| version_parts(&Value::String(v.to_owned())));
    let order: [&str; 2] = if language.to_lowercase().starts_with("zh") { ["zh", "en"] } else { ["en", "zh"] };

    let mut entries: Vec<([u64; 3], &serde_json::Map<String, Value>)> = Vec::new();
    for entry in history {
        let Some(entry) = entry.as_object() else { continue };
        let Some(parts) = entry.get("version").and_then(version_parts) else { continue };
        let Some(notes) = entry.get("notes").and_then(Value::as_object) else { continue };
        if parts > newest {
            continue;
        }
        // Without a known installed version only the offered one is certain to be new.
        let new = match current {
            Some(current) => parts > current,
            None => parts == newest,
        };
        if !new || entries.iter().any(|(seen, _)| *seen == parts) {
            continue;
        }
        if let Some(chosen) = order.iter().find_map(|name| notes.get(*name).and_then(Value::as_object)) {
            entries.push((parts, chosen));
        }
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0));

    let mut versions: Vec<String> = Vec::new();
    let mut groups: Vec<Group> = NoteKind::ALL.iter().map(|&kind| Group { kind, notes: Vec::new() }).collect();
    for (parts, notes) in entries {
        let version = format!("{}.{}.{}", parts[0], parts[1], parts[2]);
        let mut listed = false;
        for group in &mut groups {
            let Some(lines) = notes.get(group.kind.key()).and_then(Value::as_array) else { continue };
            for line in lines {
                let text = line.as_str().map(js_trim).unwrap_or_default();
                if text.is_empty() {
                    continue;
                }
                group.notes.push(Note { text: text.to_owned(), version: version.clone() });
                listed = true;
            }
        }
        if listed {
            versions.push(version);
        }
    }
    // The offered version itself must be described; otherwise the plain notes say more.
    if versions.first().map(String::as_str) != Some(&format!("{}.{}.{}", newest[0], newest[1], newest[2])) {
        return None;
    }
    Some(History { versions, groups: groups.into_iter().filter(|g| !g.notes.is_empty()).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn points(notes: Option<&str>) -> Vec<String> {
        update_note_points(notes)
    }

    #[test]
    fn each_change_of_the_release_notes_becomes_one_point_without_its_list_mark() {
        let notes = ["- 新邮件到得更快。", "- 打开邮件更快。再次打开看过的邮件不再重新处理正文。", "* Outlook 邮箱先同步收件箱。", "• 写信时输入更顺。"].join("\n");
        assert_eq!(
            points(Some(&notes)),
            ["新邮件到得更快。", "打开邮件更快。再次打开看过的邮件不再重新处理正文。", "Outlook 邮箱先同步收件箱。", "写信时输入更顺。"]
        );
    }

    #[test]
    fn a_line_that_continues_a_point_stays_with_it() {
        assert_eq!(
            points(Some("- 修复首次打开后没有新手引导的问题：\n  现在回到邮箱界面就开始引导。\n- 第二项")),
            ["修复首次打开后没有新手引导的问题：现在回到邮箱界面就开始引导。", "第二项"]
        );
        // Latin text is joined with a space, as a line break in a sentence reads.
        assert_eq!(points(Some("- New mail arrives\n  sooner.\n- Second")), ["New mail arrives sooner.", "Second"]);
    }

    #[test]
    fn headings_blank_lines_and_windows_line_endings_do_not_become_points() {
        assert_eq!(points(Some("## 更新内容\r\n\r\n- 第一项\r\n\r\n- 第二项\r\n\r\n")), ["第一项", "第二项"]);
    }

    #[test]
    fn numbered_lists_and_plain_paragraphs_are_kept() {
        assert_eq!(points(Some("1. 第一项\n2) 第二项\n3、第三项")), ["第一项", "第二项", "第三项"]);
        assert_eq!(points(Some("这一版主要修复问题。\n\n另外更新了翻译。")), ["这一版主要修复问题。", "另外更新了翻译。"]);
        // A hyphen inside the text is not a list mark.
        assert_eq!(points(Some("- 支持 IMAP-IDLE 推送\n- 1 - 2 项")), ["支持 IMAP-IDLE 推送", "1 - 2 项"]);
    }

    #[test]
    fn missing_or_empty_notes_give_no_points() {
        for notes in [None, Some(""), Some("  \n \n"), Some("- \n-  ")] {
            assert!(points(notes).is_empty(), "{notes:?}");
        }
    }

    #[test]
    fn nothing_of_the_text_is_lost_or_reordered() {
        assert_eq!(points(Some("- 甲\n- 乙\n继续\n\n丙\n- 丁")), ["甲", "乙继续", "丙", "丁"]);
    }

    fn history() -> Value {
        json!([
            {
                "version": "0.4.7",
                "notes": {
                    "zh": { "new": ["废纸篓里的邮件可以放回原处。"], "fixed": ["修复草稿删不掉的问题。"] },
                    "en": { "new": ["Mail in the Trash can be put back."], "fixed": ["Fixed drafts that could not be deleted."] },
                },
            },
            {
                "version": "0.4.6",
                "notes": {
                    "zh": { "improved": ["打开邮件更快。", "搜索更准。"], "fixed": ["修复附件名乱码。"] },
                    "en": { "improved": ["Mail opens sooner.", "Search is more accurate."], "fixed": ["Fixed garbled attachment names."] },
                },
            },
            {
                "version": "0.4.5",
                "notes": { "zh": { "new": ["更新前先看更新内容。"] }, "en": { "new": ["See what changed before updating."] } },
            },
        ])
    }

    fn note(text: &str, version: &str) -> Note {
        Note { text: text.into(), version: version.into() }
    }

    #[test]
    fn an_update_across_several_versions_lists_every_missed_version_by_kind_newest_first() {
        assert_eq!(
            update_history(&history(), Some("0.4.5"), "0.4.7", "zh-CN"),
            Some(History {
                versions: vec!["0.4.7".into(), "0.4.6".into()],
                groups: vec![
                    Group { kind: NoteKind::New, notes: vec![note("废纸篓里的邮件可以放回原处。", "0.4.7")] },
                    Group { kind: NoteKind::Improved, notes: vec![note("打开邮件更快。", "0.4.6"), note("搜索更准。", "0.4.6")] },
                    Group { kind: NoteKind::Fixed, notes: vec![note("修复草稿删不掉的问题。", "0.4.7"), note("修复附件名乱码。", "0.4.6")] },
                ],
            })
        );
    }

    #[test]
    fn the_history_leaves_out_the_installed_version_older_ones_and_anything_newer_than_the_offer() {
        let versions = |h: &Value, installed: &str, offered: &str| update_history(h, Some(installed), offered, "zh-CN").unwrap().versions;
        assert_eq!(update_history(&history(), Some("0.4.6"), "0.4.7", "zh-Hant").unwrap().versions, ["0.4.7"]);
        assert_eq!(versions(&history(), "0.4.4", "0.4.6"), ["0.4.6", "0.4.5"]);
        // 0.4.10 is newer than 0.4.9: versions compare as numbers, not as text.
        let later = json!([{ "version": "0.4.10", "notes": { "zh": { "fixed": ["甲"] } } }, { "version": "0.4.9", "notes": { "zh": { "fixed": ["乙"] } } }]);
        assert_eq!(versions(&later, "0.4.9", "0.4.10"), ["0.4.10"]);
        assert_eq!(versions(&later, "0.4.8", "0.4.10"), ["0.4.10", "0.4.9"]);
    }

    #[test]
    fn the_notes_follow_the_interface_language_and_fall_back_to_the_other_one() {
        for language in ["en", "fr", "ja", "es"] {
            assert_eq!(
                update_history(&history(), Some("0.4.6"), "0.4.7", language).unwrap().groups[0].notes[0].text,
                "Mail in the Trash can be put back."
            );
        }
        let chinese_only = json!([{ "version": "0.4.7", "notes": { "zh": { "fixed": ["只有中文。"] } } }]);
        assert_eq!(update_history(&chinese_only, Some("0.4.6"), "0.4.7", "en").unwrap().groups[0].notes[0].text, "只有中文。");
    }

    #[test]
    fn a_manifest_without_usable_history_falls_back_to_the_plain_notes() {
        assert_eq!(update_history(&Value::Null, Some("0.4.5"), "0.4.7", "zh-CN"), None);
        assert_eq!(update_history(&json!("- 一条"), Some("0.4.5"), "0.4.7", "zh-CN"), None);
        assert_eq!(update_history(&json!([]), Some("0.4.5"), "0.4.7", "zh-CN"), None);
        // The offered version itself is not described.
        let older = Value::Array(history().as_array().unwrap()[1..].to_vec());
        assert_eq!(update_history(&older, Some("0.4.5"), "0.4.7", "zh-CN"), None);
        // Entries that are not notes are skipped without failing the rest.
        let mixed = json!([null, 7, { "version": "x" }, { "version": "0.4.7", "notes": { "zh": { "new": ["", 3, "  有效  "], "other": ["忽略"] } } }]);
        assert_eq!(
            update_history(&mixed, Some("0.4.6"), "0.4.7", "zh-CN"),
            Some(History { versions: vec!["0.4.7".into()], groups: vec![Group { kind: NoteKind::New, notes: vec![note("有效", "0.4.7")] }] })
        );
        // An unknown installed version shows only the offered one.
        assert_eq!(update_history(&history(), None, "0.4.7", "zh-CN").unwrap().versions, ["0.4.7"]);
    }
}
