//! The text under a search hit in the ⌘K palette (`SearchResultItem::highlighted_snippet`).
//!
//! The index keeps a body as its text followed by every run of Chinese characters again, as
//! overlapping pairs (`privacy::tokenize_for_fts`): that is what lets "包裹" find "您的包裹已发货".
//! FTS5's snippet() cut its window from that indexed text, so Chinese mail showed the pairs
//! ("您的 的包 包裹 裹已 已发 发货"). Here the window is cut from the text itself, the part
//! before the pairs, with each matched pair marked on the characters it came from. A body
//! without Chinese characters has no pairs, and keeps FTS5's snippet exactly as before.

use crate::privacy::{is_cjk, tokenize_for_fts};
use rusqlite::{Connection, OptionalExtension};
use std::collections::HashMap;

/// A body with a character `is_cjk` counts, as a GLOB.
const HAS_CJK: &str = "*[\u{3400}-\u{4DBF}\u{4E00}-\u{9FFF}\u{F900}-\u{FAFF}]*";
/// What the palettes look for around a match (`char(1)`, `char(2)`), and FTS5's ellipsis.
const OPEN: char = '\u{1}';
const CLOSE: char = '\u{2}';
const ELLIPSIS: &str = "…";
/// The 18 tokens FTS5's snippet() is asked for, in halves: a word counts two, a Chinese
/// character one, so a window of Chinese holds about as much text as a window of words.
const WINDOW: usize = 2 * 18;

/// The snippets of the hits `fts_query` found, in order. Each hit is its row in the index
/// and the message's own snippet, shown when the index has no body text for it.
pub(super) fn snippets(conn: &Connection, fts_query: &str, hits: Vec<(i64, String)>) -> Result<Vec<String>, String> {
    if hits.is_empty() {
        return Ok(Vec::new());
    }
    let rows = serde_json::to_string(&hits.iter().map(|(row, _)| *row).collect::<Vec<_>>()).map_err(|e| e.to_string())?;
    // Only the hits' rows, not every match: `+rowid` keeps the list out of FTS5's own lookup.
    // A body with Chinese (and no stray marker characters) comes back marked whole, any
    // other with FTS5's snippet as before.
    let mut stmt = conn
        .prepare(
            "SELECT rowid, body GLOB ?3 AND instr(body, char(1)) = 0 AND instr(body, char(2)) = 0,
                    CASE WHEN body GLOB ?3 AND instr(body, char(1)) = 0 AND instr(body, char(2)) = 0
                         THEN highlight(message_search, 7, char(1), char(2))
                         ELSE snippet(message_search, 7, char(1), char(2), '…', 18) END
             FROM message_search
             WHERE message_search MATCH ?1 AND +rowid IN (SELECT value FROM json_each(?2))",
        )
        .map_err(|e| e.to_string())?;
    let mut found: HashMap<i64, (bool, Option<String>)> = stmt
        .query_map(rusqlite::params![fts_query, rows, HAS_CJK], |r| {
            Ok((r.get(0)?, (r.get::<_, Option<bool>>(1)?.unwrap_or(false), r.get(2)?)))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<_>>()
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(hits.len());
    for (row, own) in hits {
        let text = match found.remove(&row) {
            Some((true, Some(marked))) => match from_marked(&marked) {
                Some(text) => Some(text),
                // Not the text and its pairs: FTS5's snippet, as before.
                None => conn
                    .query_row(
                        "SELECT snippet(message_search, 7, char(1), char(2), '…', 18)
                         FROM message_search WHERE message_search MATCH ?1 AND rowid = ?2",
                        rusqlite::params![fts_query, row],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(|e| e.to_string())?
                    .flatten(),
            },
            Some((_, text)) => text,
            None => None,
        };
        out.push(text.filter(|t| !t.is_empty()).unwrap_or(own));
    }
    Ok(out)
}

/// The snippet of a body from FTS5's highlight() of its indexed text. `None` when that text
/// is not a body followed by its pairs.
fn from_marked(marked: &str) -> Option<String> {
    let (indexed, marks) = unmark(marked)?;
    let (text, pairs) = split_indexed(&indexed)?;
    let mut ranges = Vec::with_capacity(marks.len());
    for (start, end) in marks {
        if end <= text.len() {
            ranges.push((start, end));
            continue;
        }
        // A matched pair: the two characters it was made from.
        let first = pairs.partition_point(|p| p.at + p.len <= start);
        ranges.extend(pairs[first..].iter().take_while(|p| p.at < end).map(|p| (p.from, p.to)));
    }
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            // Overlapping pairs (包裹 and 裹已) and touching ones read as one match.
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    Some(window(text, &merged))
}

/// The text without the markers, and the byte ranges they enclosed.
fn unmark(marked: &str) -> Option<(String, Vec<(usize, usize)>)> {
    let mut text = String::with_capacity(marked.len());
    let mut marks = Vec::new();
    let mut open = None;
    for c in marked.chars() {
        match c {
            OPEN if open.is_none() => open = Some(text.len()),
            CLOSE => marks.push((open.take()?, text.len())),
            OPEN => return None,
            c => text.push(c),
        }
    }
    open.is_none().then_some((text, marks))
}

/// A pair (or a lone character) in the indexed text, at `at..at + len`, made from
/// `from..to` of the body.
struct Pair {
    at: usize,
    len: usize,
    from: usize,
    to: usize,
}

/// The body at the start of an indexed text, and the pairs after it. Checked: the body's
/// own pairs must give the indexed text back exactly.
fn split_indexed(indexed: &str) -> Option<(&str, Vec<Pair>)> {
    // The runs of Chinese characters, as (start, end, characters): the body's own runs, then
    // one run for each pair and each lone character made from them.
    let mut runs: Vec<(usize, usize, usize)> = Vec::new();
    let mut in_run = false;
    for (at, c) in indexed.char_indices() {
        if is_cjk(c) {
            match runs.last_mut() {
                Some(run) if in_run => {
                    run.1 = at + c.len_utf8();
                    run.2 += 1;
                }
                _ => runs.push((at, at + c.len_utf8(), 1)),
            }
        }
        in_run = is_cjk(c);
    }
    let made = |chars: usize| if chars == 1 { 1 } else { chars - 1 };
    let (mut own, mut pairs) = (0, 0);
    while own + pairs < runs.len() {
        pairs += made(runs[own].2);
        own += 1;
    }
    if own == runs.len() || own + pairs != runs.len() {
        return None;
    }
    // A space comes before the pairs of each run.
    let split = runs[own].0.checked_sub(1)?;
    let text = indexed.get(..split)?;
    if tokenize_for_fts(text) != indexed {
        return None;
    }
    let mut out = Vec::with_capacity(pairs);
    let mut at = split;
    for &(start, end, chars) in &runs[..own] {
        at += 1;
        if chars == 1 {
            out.push(Pair { at, len: end - start, from: start, to: end });
            at += end - start;
            continue;
        }
        let bounds: Vec<usize> = text[start..end].char_indices().map(|(i, _)| start + i).chain([end]).collect();
        for w in bounds.windows(3) {
            out.push(Pair { at, len: w[2] - w[0], from: w[0], to: w[2] });
            at += w[2] - w[0] + 1;
        }
    }
    Some((text, out))
}

/// A word, or one Chinese character, of the body: what the window counts.
struct Unit {
    start: usize,
    end: usize,
    weight: usize,
}

/// Accents, variation selectors and the keycap mark stay with the character before them.
fn joins(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF
        | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0xE0100..=0xE01EF)
}

fn units(text: &str) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let mut in_word = false;
    for (at, c) in text.char_indices() {
        let end = at + c.len_utf8();
        let touching = out.last().is_some_and(|u| u.end == at);
        if is_cjk(c) {
            out.push(Unit { start: at, end, weight: 1 });
            in_word = false;
        } else if c.is_alphanumeric() {
            match out.last_mut() {
                Some(word) if in_word && touching => word.end = end,
                _ => out.push(Unit { start: at, end, weight: 2 }),
            }
            in_word = true;
        } else if touching && joins(c) {
            if let Some(unit) = out.last_mut() {
                unit.end = end;
            }
        } else {
            in_word = false;
        }
    }
    out
}

/// The part of `text` FTS5's snippet() would pick, counted as above: the window with the
/// most different matches (then the most matches), centred on them, or starting at the
/// sentence they are in when that shows the same matches; "…" where text is left out.
/// Unlike FTS5's tokens, a Chinese match is several units, so the edges skip any it would cut.
fn window(text: &str, marks: &[(usize, usize)]) -> String {
    let units = units(text);
    let n = units.len();
    if n == 0 {
        return text.to_owned();
    }
    let mut pos = Vec::with_capacity(n + 1);
    pos.push(0);
    for u in &units {
        pos.push(pos[pos.len() - 1] + u.weight);
    }
    let total = pos[n];
    // Each match: its first unit, the unit after it, and its text for telling matches apart.
    let hits: Vec<(usize, usize, String)> = marks
        .iter()
        .filter_map(|&(start, end)| {
            let first = units.partition_point(|u| u.end <= start);
            let after = units.partition_point(|u| u.start < end);
            (first < after).then(|| (first, after, text[start..end].to_lowercase()))
        })
        .collect();
    // fts5SnippetScore: 1000 for each different match starting in the window, 1 for a repeat,
    // with where the first starts and the last ends.
    let score = |start: usize| {
        let (low, high) = (pos[start], pos[start] + WINDOW);
        let mut seen: Vec<&str> = Vec::new();
        let (mut score, mut first, mut last) = (0, low, low);
        for (a, b, key) in &hits[hits.partition_point(|h| pos[h.0] < low)..] {
            if pos[*a] >= high {
                break;
            }
            if seen.is_empty() {
                first = pos[*a];
            }
            if seen.contains(&key.as_str()) {
                score += 1;
            } else {
                seen.push(key);
                score += 1000;
            }
            last = pos[*b];
        }
        (score, first, last)
    };
    // Where sentences start: after ". " or ": " as FTS5 has it, or after Chinese punctuation.
    let mut sentences = vec![0];
    for k in 1..n {
        let gap = &text[units[k - 1].end..units[k].start];
        let before = gap.trim_end_matches([' ', '\t', '\n', '\r']);
        if (before.len() < gap.len() && before.ends_with(['.', ':'])) || before.ends_with(['。', '！', '？', '；', '：']) {
            sentences.push(k);
        }
    }
    let (mut best, mut start) = (0, 0);
    for &(at, _, _) in &hits {
        let (s, first, last) = score(at);
        if s > best {
            best = s;
            let centred = first as isize - (WINDOW as isize - (last as isize - first as isize)) / 2;
            let centred = centred.min(total as isize - WINDOW as isize).max(0) as usize;
            start = pos.partition_point(|&p| p < centred).min(n - 1);
        }
        if total > WINDOW {
            let sentence = sentences[sentences.partition_point(|&k| k <= at) - 1];
            if sentence < at {
                let s = score(sentence).0 + if sentence == 0 { 120 } else { 100 };
                if s > best {
                    best = s;
                    start = sentence;
                }
            }
        }
    }
    // A match is shown whole or not at all: one cut by the start is left out, and so is one
    // the end would cut, unless the window starts with it.
    if let Some(h) = hits.iter().find(|h| h.0 < start && start < h.1) {
        start = h.1.min(n - 1);
    }
    let mut end = pos.partition_point(|&p| p <= pos[start] + WINDOW) - 1;
    if let Some(h) = hits.iter().find(|h| start < h.0 && h.0 < end && end < h.1) {
        end = h.0;
    }
    let from = if start == 0 { 0 } else { units[start].start };
    let to = if end == n { text.len() } else { units[end - 1].end };
    let mut out = String::with_capacity(to - from + 16);
    if start > 0 {
        out.push_str(ELLIPSIS);
    }
    let mut at = from;
    for &(a, b) in marks {
        let (a, b) = (a.max(at), b.min(to));
        if a < b {
            out.push_str(&text[at..a]);
            out.push(OPEN);
            out.push_str(&text[a..b]);
            out.push(CLOSE);
            at = b;
        }
    }
    out.push_str(&text[at..to]);
    if end < n {
        out.push_str(ELLIPSIS);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{from_marked, HAS_CJK};
    use crate::db::{Database, UpsertMessageInput};
    use crate::models::{AttachmentInfo, SearchRequest, SearchResultItem};
    use crate::privacy::{build_fts_query, is_cjk, tokenize_for_fts};

    /// `search_messages` as it was before snippets were cut from the original text: the same
    /// query, with FTS5's own snippet of the indexed body. The reference for hits and order.
    fn search_before_fix(db: &Database, req: &SearchRequest) -> Vec<SearchResultItem> {
        let conn = db.read.lock().unwrap();
        let fts_query = build_fts_query(&req.query);
        let limit = req.limit.unwrap_or(40);
        if fts_query.is_empty() {
            return Vec::new();
        }
        let mut filters = vec!["message_search MATCH ?".to_string(), super::super::DISPLAY_GMAIL_COPY.to_owned()];
        let mut binds: Vec<rusqlite::types::Value> = vec![fts_query.into()];
        if let Some(ref acc) = req.account_id {
            filters.push("m.account_id = ?".to_string());
            binds.push(acc.clone().into());
        }
        if req.only_unread {
            filters.push("m.is_unread = 1".to_string());
        }
        if req.has_attachment {
            filters.push("t.has_attachments = 1".to_string());
        }
        binds.push(limit.into());
        let sql = format!(
            r#"
            SELECT m.thread_id, m.id, m.account_id, a.color, m.subject,
                   m.from_name, m.from_email,
                   COALESCE(NULLIF(snippet(message_search, 7, char(1), char(2), '…', 18), ''), m.snippet),
                   m.date, m.is_unread, t.has_attachments, m.is_spam
            FROM message_search
            JOIN messages m ON m.id = message_search.message_id
            JOIN threads t ON t.id = m.thread_id
            JOIN accounts a ON a.id = m.account_id
            WHERE {}
            ORDER BY bm25(message_search, 0.0, 0.0, 0.0, 6.0, 4.0, 2.0, 2.0, 1.0), m.date DESC
            LIMIT ?
            "#,
            filters.join(" AND ")
        );
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt
            .query_map(rusqlite::params_from_iter(binds.iter()), |r| {
                Ok(SearchResultItem {
                    thread_id: r.get(0)?,
                    message_id: r.get(1)?,
                    account_id: r.get(2)?,
                    account_color: r.get(3)?,
                    subject: r.get(4)?,
                    from_name: r.get(5)?,
                    from_email: r.get(6)?,
                    highlighted_snippet: r.get(7)?,
                    is_spam: r.get(11)?,
                    date: r.get(8)?,
                    is_unread: r.get::<_, i64>(9)? != 0,
                    has_attachments: r.get::<_, i64>(10)? != 0,
                })
            })
            .unwrap();
        rows.collect::<rusqlite::Result<_>>().unwrap()
    }

    const CHINESE: [&str; 8] = [
        "尊敬的客户，您好！您的包裹已发货，快递单号为 SF1234567890，预计三天内送达。",
        "如有疑问，请联系在线客服或拨打客服热线，我们将竭诚为您服务。",
        "本周项目进度更新：设计评审已经完成，开发进入联调阶段，下周开始测试。",
        "会议纪要：讨论了第四季度的财务预算，市场部需要在周五之前提交方案。",
        "出差报销单已提交，请尽快在系统中审批，发票原件请寄到财务部。",
        "您的订单已确认，我们会尽快为您安排发货，订单号：20261214-8848。",
        "数据迁移计划将在本周末执行，届时系统会暂停服务两个小时。",
        "感谢您的耐心等待，祝您生活愉快！",
    ];
    const ENGLISH: [&str; 7] = [
        "Thank you for being a Lumen customer. Your invoice for November is ready to download.",
        "The design review is scheduled for Thursday: please bring your notes and the latest mockups.",
        "Your order has shipped and should arrive within three business days.",
        "We met at the café by the old façade; the naïve résumé plan is on hold.",
        "Reply to billing@lumen-cloud.example if anything on this statement looks wrong.",
        "Quarterly figures for the region are ready. Read the full story on our site.",
        "Weekly sync notes are attached, along with the action items from Monday.",
    ];
    const OTHER: [&str; 4] = [
        "🎉 恭喜！您的包裹📦正在派送中🚚，请保持电话畅通☎️。",
        "Party time 🎉🥳 — the order 📦 shipped! 👩‍💻 Team 1️⃣ says thanks.",
        "お荷物を発送しました。到着まで少々お待ちください。",
        "주문하신 상품이 발송되었습니다. 감사합니다.",
    ];
    const SUBJECTS: [&str; 8] = [
        "您的包裹已发货",
        "Invoice for November",
        "项目进度更新",
        "Design review feedback",
        "会议纪要",
        "Weekly sync notes",
        "出差报销单",
        "订单确认 Order confirmed",
    ];
    const SENDERS: [(&str, &str); 5] = [
        ("顺丰速运", "notice@sf.example"),
        ("Lumen Cloud", "billing@lumen-cloud.example"),
        ("陈思远", "siyuan.chen@example.test"),
        ("Mira Okafor", "mira@northwind.example"),
        ("Sofia Marín", "sofia@ventana.example"),
    ];

    /// SplitMix64: the same mailbox on every run.
    fn mix(mut z: u64) -> u64 {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn sentences(pool: &[&str], seed: u64, count: usize) -> String {
        (0..count).map(|i| pool[(mix(seed + i as u64) % pool.len() as u64) as usize]).collect::<Vec<_>>().join(" ")
    }

    /// A body for message `k`: Chinese, English, both, emoji, Japanese and Korean, short and
    /// long (some past the 20,000 characters the index keeps), plain text or HTML only, and
    /// runs of identical messages with identical dates so that ranking ties are exercised.
    fn body(k: u64) -> (String, bool) {
        let r = mix(k);
        let n = 1 + (r >> 8) as usize % 6;
        match r % 40 {
            0..=11 => (sentences(&CHINESE, r, n), false),
            12..=23 => (sentences(&ENGLISH, r, n), false),
            24..=29 => {
                let mut parts = Vec::new();
                for i in 0..n + 1 {
                    parts.push(if i % 2 == 0 { sentences(&CHINESE, r + i as u64, 1) } else { sentences(&ENGLISH, r + i as u64, 1) });
                }
                (parts.join(" "), false)
            }
            30..=31 => (sentences(&CHINESE, r, 40 + (r >> 16) as usize % (if r % 7 == 0 { 700 } else { 260 })), false),
            32..=33 => (sentences(&ENGLISH, r, 30 + (r >> 16) as usize % (if r % 7 == 0 { 300 } else { 160 })), false),
            34..=36 => (format!("{} {}", OTHER[(r >> 20) as usize % OTHER.len()], sentences(&CHINESE, r, 1)), false),
            37 => (format!("<div><p>{}</p><p>{}</p></div>", sentences(&CHINESE, r, n), sentences(&ENGLISH, r, 1)), true),
            _ => (format!("{} {}", CHINESE[0], ENGLISH[2]), false),
        }
    }

    /// `conversations` synthetic messages over three accounts, written through the app's own
    /// sync write.
    fn fill_search_mailbox(db: &Database, conversations: u64) {
        let accounts: Vec<String> =
            ["cn", "en", "mix"].iter().map(|id| crate::perf_tests::add_account(db, id)).collect();
        let mut batch = Vec::new();
        for k in 0..conversations {
            let r = mix(k ^ 0x5EED);
            let account = &accounts[(r % 3) as usize];
            let spam = r % 17 == 0;
            let folder = format!("{account}:{}", if spam { "spam" } else { "inbox" });
            let mut input: UpsertMessageInput = crate::perf_tests::mail(account, &folder, k as i64 + 1, String::new());
            let (text, html) = body(k);
            let (name, email) = SENDERS[(r >> 8) as usize % SENDERS.len()];
            input.from.name = name.into();
            input.from.email = email.into();
            input.subject = format!("{} #{}", SUBJECTS[(r >> 12) as usize % SUBJECTS.len()], k % 50);
            input.snippet = text.chars().take(120).collect();
            if html {
                input.html_body = text;
            } else {
                input.html_body = String::new();
                input.text_body = text;
            }
            // Four messages share each date: ties after the ranking.
            input.date = 1_700_000_000_000 + (k as i64 / 4) * 60_000;
            input.is_unread = r % 3 == 0;
            input.is_spam = spam;
            input.in_inbox = !spam;
            input.list_unsubscribe = None;
            if r % 5 == 0 {
                input.attachments = vec![AttachmentInfo {
                    id: format!("{}:att:0", input.id),
                    message_id: input.id.clone(),
                    filename: "报价单.pdf".into(),
                    mime_type: "application/pdf".into(),
                    size: 1024,
                    is_inline: false,
                    content_id: None,
                    local_path: None,
                    preview_data_url: None,
                }];
            }
            batch.push((input, None));
            if batch.len() >= 500 {
                db.upsert_received_messages_batch(std::mem::take(&mut batch)).unwrap();
            }
        }
        db.upsert_received_messages_batch(batch).unwrap();
    }

    /// The fixed queries: Chinese words and phrases, single characters, English prefixes,
    /// diacritics, an address, emoji, mixed, and queries that find nothing.
    const QUERIES: [&str; 26] = [
        "包裹", "发货", "包裹已发货", "您的包裹", "项目 进度", "财务", "订单号", "的", "您", "審",
        "invoice", "Invoice November", "notes", "café", "cafe", "naive", "the", "lumen",
        "billing@lumen-cloud.example", "20261214-8848", "发票 invoice", "🎉", "荷物", "주문하신",
        "zzqqxxnotthere", "   ",
    ];

    fn requests(accounts: &[&str]) -> Vec<SearchRequest> {
        let mut out = Vec::new();
        for query in QUERIES {
            for (account, only_unread, has_attachment, limit) in [
                (None, false, false, None),
                (None, false, false, Some(20)),
                (None, true, false, Some(40)),
                (None, false, true, Some(40)),
                (Some(accounts[0]), false, false, Some(200)),
                (Some(accounts[1]), true, true, Some(5)),
            ] {
                out.push(SearchRequest {
                    query: query.into(),
                    account_id: account.map(Into::into),
                    only_unread,
                    has_attachment,
                    limit,
                });
            }
        }
        out
    }

    /// Everything a hit shows besides its snippet, in order.
    fn hit_keys(hits: &[SearchResultItem]) -> Vec<String> {
        hits.iter()
            .map(|h| {
                format!(
                    "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                    h.message_id, h.thread_id, h.account_id, h.account_color, h.subject, h.from_name,
                    h.from_email, h.date, h.is_unread, h.has_attachments, h.is_spam
                )
            })
            .collect()
    }

    /// Cutting snippets from the original text changes nothing else: the same hits, in the
    /// same order, for every query of a fixed set over a synthetic mailbox.
    #[test]
    fn search_hits_and_their_order_are_unchanged() {
        let db = Database::open_in_memory().unwrap();
        fill_search_mailbox(&db, 1_200);
        let mut compared = 0;
        let mut hits = 0;
        for req in requests(&["cn", "en"]) {
            let before = search_before_fix(&db, &req);
            let after = db.search_messages(&req).unwrap();
            assert_eq!(hit_keys(&before), hit_keys(&after), "{req:?}");
            compared += 1;
            hits += after.len();
        }
        assert_eq!(compared, QUERIES.len() * 6);
        assert!(hits > 2_000, "the query set should find plenty: {hits}");
    }

    /// The original text of a hit, as the index was given it, and the indexed text.
    fn texts(db: &Database, message_id: &str) -> (String, String) {
        let conn = db.read.lock().unwrap();
        conn.query_row(
            "SELECT b.search_text, s.body FROM message_bodies b
             JOIN search_keys k ON k.message_id = b.message_id
             JOIN message_search s ON s.rowid = k.id WHERE b.message_id = ?1",
            [message_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    /// The marked parts of a snippet, and the snippet without its markers.
    fn marked_parts(snippet: &str) -> (Vec<String>, String) {
        let (mut parts, mut plain, mut open) = (Vec::new(), String::new(), None);
        for c in snippet.chars() {
            match c {
                '\u{1}' => {
                    assert!(open.is_none(), "nested marker: {snippet:?}");
                    open = Some(String::new());
                }
                '\u{2}' => parts.push(open.take().unwrap_or_else(|| panic!("stray marker: {snippet:?}"))),
                c => {
                    plain.push(c);
                    if let Some(part) = open.as_mut() {
                        part.push(c);
                    }
                }
            }
        }
        assert!(open.is_none(), "unclosed marker: {snippet:?}");
        (parts, plain)
    }

    /// Every snippet over the synthetic mailbox: mail without Chinese characters keeps FTS5's
    /// snippet byte for byte; mail with them shows a piece of its own text, never the pairs
    /// the index adds, with every marked Chinese character part of what was searched for.
    #[test]
    fn every_snippet_is_cut_from_the_original_text() {
        let db = Database::open_in_memory().unwrap();
        fill_search_mailbox(&db, 1_200);
        let (mut unchanged, mut cut) = (0, 0);
        for req in requests(&["cn", "en"]) {
            let before = search_before_fix(&db, &req);
            let after = db.search_messages(&req).unwrap();
            let clauses: Vec<String> = build_fts_query(&req.query)
                .split(' ')
                .filter(|c| c.chars().any(is_cjk))
                .map(Into::into)
                .collect();
            for (old, new) in before.iter().zip(&after) {
                let (text, indexed) = texts(&db, &new.message_id);
                let (parts, plain) = marked_parts(&new.highlighted_snippet);
                if !indexed.chars().any(is_cjk) {
                    assert_eq!(old.highlighted_snippet, new.highlighted_snippet, "{req:?}");
                    unchanged += 1;
                    continue;
                }
                assert_eq!(tokenize_for_fts(&text), indexed);
                let inner = plain.strip_prefix('…').unwrap_or(&plain);
                let inner = inner.strip_suffix('…').unwrap_or(inner);
                assert!(text.contains(inner), "{req:?}\n{:?}\nis not part of\n{text:?}", new.highlighted_snippet);
                assert!(plain.chars().count() <= 200, "{:?}", new.highlighted_snippet);
                for part in &parts {
                    assert!(!part.is_empty());
                    if part.chars().any(is_cjk) {
                        assert!(clauses.iter().any(|c| part.contains(c.as_str())), "{req:?}: {part:?} in {:?}", new.highlighted_snippet);
                    }
                }
                // A pair shown is a pair marked (a lone character matches only on its own).
                if clauses.first().is_some_and(|c| c.chars().count() == 2 && inner.contains(c.as_str())) {
                    assert!(!parts.is_empty(), "{req:?}: nothing marked in {:?}", new.highlighted_snippet);
                }
                cut += 1;
            }
        }
        assert!(unchanged > 500 && cut > 500, "{unchanged} unchanged, {cut} cut from the text");
    }

    /// A mailbox of the given (subject, plain text body) letters.
    fn letters(letters: &[(&str, &str)]) -> Database {
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "t");
        let folder = format!("{account}:inbox");
        for (n, (subject, text)) in letters.iter().enumerate() {
            let mut input = crate::perf_tests::mail(&account, &folder, n as i64 + 1, String::new());
            input.subject = (*subject).into();
            input.snippet = text.chars().take(100).collect();
            input.text_body = (*text).into();
            db.upsert_message(input).unwrap();
        }
        db
    }

    fn request(query: &str) -> SearchRequest {
        SearchRequest { query: query.into(), account_id: None, only_unread: false, has_attachment: false, limit: Some(40) }
    }

    /// The snippet of the one letter `query` finds, and the snippet before the fix.
    fn snippet(db: &Database, query: &str) -> (String, String) {
        let after = db.search_messages(&request(query)).unwrap();
        let before = search_before_fix(db, &request(query));
        assert_eq!(after.len(), 1, "{query}");
        (after[0].highlighted_snippet.clone(), before[0].highlighted_snippet.clone())
    }

    #[test]
    fn chinese_mail_shows_its_own_words_with_the_match_marked() {
        let db = letters(&[("快递通知", CHINESE[0])]);
        let (now, before) = snippet(&db, "包裹");
        assert_eq!(now, "尊敬的客户，您好！您的\u{1}包裹\u{2}已发货，快递单号为 SF1234567890，预计三天内送达。");
        // What the index holds after the text came out before: its pairs.
        assert!(before.contains("的包 \u{1}包裹\u{2} 裹已 已发"), "{before:?}");
        assert_eq!(
            snippet(&db, "包裹已发货").0,
            "尊敬的客户，您好！您的\u{1}包裹已发货\u{2}，快递单号为 SF1234567890，预计三天内送达。"
        );
        assert_eq!(
            snippet(&db, "您的包裹").0,
            "尊敬的客户，您好！\u{1}您的包裹\u{2}已发货，快递单号为 SF1234567890，预计三天内送达。"
        );
        // Two words, and a word with the number: each marked where it is.
        assert_eq!(
            snippet(&db, "包裹 送达").0,
            "尊敬的客户，您好！您的\u{1}包裹\u{2}已发货，快递单号为 SF1234567890，预计三天内\u{1}送达\u{2}。"
        );
        assert_eq!(
            snippet(&db, "SF1234567890 快递").0,
            "尊敬的客户，您好！您的包裹已发货，\u{1}快递\u{2}单号为 \u{1}SF1234567890\u{2}，预计三天内送达。"
        );
    }

    #[test]
    fn long_chinese_mail_shows_the_sentence_with_the_match() {
        let text = [CHINESE[1], CHINESE[2], CHINESE[3], CHINESE[4], CHINESE[0], CHINESE[1], CHINESE[2]].join(" ");
        let db = letters(&[("快递通知", &text)]);
        let (now, before) = snippet(&db, "包裹");
        assert_eq!(now, "…您的\u{1}包裹\u{2}已发货，快递单号为 SF1234567890，预计三天内送达。 如有疑问，请联系在线客服或拨打客…");
        assert!(before.contains(" 裹已 "), "{before:?}");

        // No sentence to start from: the window is centred on the match.
        let filler: Vec<char> = "天地玄黄宇宙洪荒日月盈昃辰宿列张寒来暑往秋收冬藏".chars().cycle().take(120).collect();
        let text: String = filler[..60].iter().chain(['包', '裹'].iter()).chain(&filler[60..]).collect();
        let db = letters(&[("快递通知", &text)]);
        let (now, _) = snippet(&db, "包裹");
        let piece = |range: std::ops::Range<usize>| filler[range].iter().collect::<String>();
        assert_eq!(now, format!("…{}\u{1}包裹\u{2}{}…", piece(43..60), piece(60..77)));

        // Found by the subject only: the start of the letter.
        let text = [CHINESE[1], CHINESE[2], CHINESE[3]].join(" ");
        let db = letters(&[("包裹通知", &text)]);
        assert_eq!(snippet(&db, "包裹通知").0, "如有疑问，请联系在线客服或拨打客服热线，我们将竭诚为您服务。 本周项目进度更新：设…");
    }

    #[test]
    fn words_and_mixed_mail_keep_fts5s_window() {
        // No Chinese characters: FTS5's snippet as before, byte for byte.
        let english = [ENGLISH[0], ENGLISH[1], ENGLISH[3], ENGLISH[4], ENGLISH[5], ENGLISH[6], ENGLISH[0]].join(" ");
        let db = letters(&[("Invoice", &english)]);
        for query in ["invoice", "café", "naive", "billing@lumen-cloud.example", "notes", "Thank"] {
            let (now, before) = snippet(&db, query);
            assert_eq!(now, before, "{query}");
            assert!(now.contains('\u{1}'), "{query}: {now:?}");
        }

        // Chinese and English: both marked, in the letter's own words.
        let mixed = "Hi 陈思远, the invoice 发票 for 项目进度 is attached. 请查收 and reply by Friday.";
        let db = letters(&[("Invoice 发票", mixed)]);
        assert_eq!(snippet(&db, "invoice").0, "Hi 陈思远, the \u{1}invoice\u{2} 发票 for 项目进度 is attached. 请查收 and reply by Friday.");
        assert_eq!(snippet(&db, "发票 invoice").0, "Hi 陈思远, the \u{1}invoice\u{2} \u{1}发票\u{2} for 项目进度 is attached. 请查收 and reply by Friday.");
        assert_eq!(snippet(&db, "项目进度").0, "Hi 陈思远, the invoice 发票 for \u{1}项目进度\u{2} is attached. 请查收 and reply by Friday.");

        // A long mixed letter: 18 words around an English match, as FTS5 counts them.
        let long = [ENGLISH[1], CHINESE[1], ENGLISH[5], CHINESE[3], ENGLISH[2], ENGLISH[6]].join(" ");
        let db = letters(&[("Mixed", &long)]);
        let (now, _) = snippet(&db, "shipped");
        assert_eq!(now, "…Your order has \u{1}shipped\u{2} and should arrive within three business days. Weekly sync notes are attached, along with…");
    }

    #[test]
    fn emoji_japanese_and_stray_markers() {
        let db = letters(&[("派送", OTHER[0])]);
        assert_eq!(snippet(&db, "包裹").0, OTHER[0].replacen("包裹", "\u{1}包裹\u{2}", 1));

        // The window ends after a keycap, never inside it.
        let keycaps = format!("包裹 {}", "1\u{fe0f}\u{20e3} ".repeat(40));
        let db = letters(&[("派送", &keycaps)]);
        assert_eq!(snippet(&db, "包裹").0, format!("\u{1}包裹\u{2} {}1\u{fe0f}\u{20e3}…", "1\u{fe0f}\u{20e3} ".repeat(16)));

        let db = letters(&[("お知らせ", OTHER[2])]);
        assert_eq!(snippet(&db, "荷物").0, OTHER[2].replacen("荷物", "\u{1}荷物\u{2}", 1));

        // Text that holds the marker characters itself keeps FTS5's snippet.
        let db = letters(&[("快递", "您的包裹\u{1}已发货")]);
        let (now, before) = snippet(&db, "包裹");
        assert_eq!(now, before);
    }

    /// The window's end would fall between 发 and 货: the second match is left out, not
    /// shown as a marked 发.
    #[test]
    fn a_match_is_never_cut_in_half() {
        let text = format!("{} {}", CHINESE[0], CHINESE[5]);
        let db = letters(&[("快递", &text)]);
        assert_eq!(
            snippet(&db, "包裹已发货").0,
            "…\u{1}包裹已发货\u{2}，快递单号为 SF1234567890，预计三天内送达。 您的订单已确认，我们会尽快为您安排…"
        );
    }

    #[test]
    fn only_a_text_followed_by_its_own_pairs_is_cut() {
        assert_eq!(from_marked(&tokenize_for_fts("ab 包裹已发货。c")).as_deref(), Some("ab 包裹已发货。c"));
        assert_eq!(from_marked("ab 包裹"), None);
        assert_eq!(from_marked("您的包裹 您的 的包 包裹 ").as_deref(), Some("您的包裹"));
        assert_eq!(from_marked("您的包裹 您的 包裹 的包 "), None);
        assert_eq!(from_marked("\u{1}包裹 包裹"), None);
        assert_eq!(from_marked("包裹\u{2} 包裹 "), None);
        // The one-character run: a lone character after the text.
        assert_eq!(from_marked("a 包 b \u{1}包\u{2}").as_deref(), Some("a \u{1}包\u{2} b"));
    }

    /// The GLOB that sends a body down this path counts the characters the index pairs.
    #[test]
    fn the_glob_finds_exactly_the_characters_the_index_pairs() {
        let db = Database::open_in_memory().unwrap();
        let conn = db.read.lock().unwrap();
        for code in [
            0x33FF, 0x3400, 0x4DBF, 0x4DC0, 0x4DFF, 0x4E00, 0x5305, 0x9FFF, 0xA000, 0xF8FF, 0xF900, 0xFAFF, 0xFB00,
            0x3042, 0xD55C, 0x1F389, 0x20000, 0x61,
        ] {
            let c = char::from_u32(code).unwrap();
            let glob: bool = conn.query_row("SELECT ?1 GLOB ?2", rusqlite::params![format!("a{c}b"), HAS_CJK], |r| r.get(0)).unwrap();
            assert_eq!(glob, is_cjk(c), "U+{code:04X}");
        }
    }

    fn best_ms(mut run: impl FnMut()) -> f64 {
        (0..5)
            .map(|_| {
                let started = std::time::Instant::now();
                run();
                started.elapsed().as_secs_f64() * 1000.0
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Not a pass/fail test: how long search takes on a large synthetic mailbox, before the
    /// fix (FTS5's snippet of the indexed text) and now. Run with
    /// `cargo test --release search_snippet::tests::bench -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn bench_search_snippets() {
        let dir = crate::perf_tests::scratch();
        let path = dir.join("search.sqlite");
        let db = Database::open(&path).unwrap();
        let conversations = std::env::var("WAFT_SEARCH_BENCH_MESSAGES").ok().and_then(|n| n.parse().ok()).unwrap_or(30_000);
        let started = std::time::Instant::now();
        fill_search_mailbox(&db, conversations);
        println!(
            "{conversations} messages, {:.0} MB, built in {:.1}s",
            std::fs::metadata(&path).unwrap().len() as f64 / 1_048_576.0,
            started.elapsed().as_secs_f64()
        );
        let (mut before_total, mut after_total) = (0.0, 0.0);
        for query in QUERIES {
            for limit in [20, 40] {
                let req = SearchRequest {
                    query: query.into(),
                    account_id: None,
                    only_unread: false,
                    has_attachment: false,
                    limit: Some(limit),
                };
                let matched: i64 = {
                    let fts = build_fts_query(query);
                    let conn = db.read.lock().unwrap();
                    if fts.is_empty() { 0 } else {
                        conn.query_row("SELECT count(*) FROM message_search WHERE message_search MATCH ?1", [fts], |r| r.get(0)).unwrap()
                    }
                };
                let before = best_ms(|| { search_before_fix(&db, &req); });
                let after = best_ms(|| { db.search_messages(&req).unwrap(); });
                assert_eq!(hit_keys(&search_before_fix(&db, &req)), hit_keys(&db.search_messages(&req).unwrap()));
                before_total += before;
                after_total += after;
                println!("{query:>28} limit {limit:2}  {matched:6} matches  before {before:8.2} ms  now {after:8.2} ms");
            }
        }
        println!("total  before {before_total:.1} ms  now {after_total:.1} ms");
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
