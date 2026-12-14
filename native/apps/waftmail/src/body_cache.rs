//! The bodies read last (`src/lib/bodyCache.ts`, the module-level `cache` of messageBody.ts):
//! reopening a mail reads its body from here instead of the database.
//!
//! As there:
//! - keyed by message and body version (`JSON.stringify([id, version])`), so a new version of
//!   a body (a draft saved again, a body read back from the server) is read again;
//! - least recently used first out, while there are more than [`MAX_ENTRIES`] bodies or more
//!   than [`MAX_BYTES`] (`bodyByteSize`: two bytes per UTF-16 unit of the HTML, the text and
//!   the inline previews); a body larger than the whole budget isn't kept;
//! - [`BodyCache::trim`] keeps only the given messages' bodies (`trimMessageBodyCache`, called
//!   15 s after the window was hidden with the open conversation's messages).
//!
//! A body downloaded again from the server isn't put here when it arrives: the download stores
//! it in the database, where the next read finds it and puts it here.

use std::collections::{HashSet, VecDeque};

use waftmail_core::MessageBody;

/// `DEFAULT_BODY_CACHE_MAX_BYTES`.
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// `DEFAULT_BODY_CACHE_MAX_ENTRIES`.
pub const MAX_ENTRIES: usize = 64;

struct Entry {
    id: String,
    version: i64,
    body: MessageBody,
    bytes: usize,
}

/// `createMessageBodyCache`: the entries oldest first (a `Map`'s insertion order there).
pub struct BodyCache {
    max_bytes: usize,
    max_entries: usize,
    entries: VecDeque<Entry>,
    bytes: usize,
}

impl Default for BodyCache {
    fn default() -> Self {
        Self::new(MAX_BYTES, MAX_ENTRIES)
    }
}

/// `bodyByteSize`: JavaScript strings are UTF-16, two bytes a unit.
pub fn body_byte_size(body: &MessageBody) -> usize {
    let units = |s: &str| s.encode_utf16().count();
    let inline: usize = body.inline_previews.values().map(|v| units(v)).sum();
    2 * (units(&body.html_body) + units(&body.text_body) + inline)
}

impl BodyCache {
    pub fn new(max_bytes: usize, max_entries: usize) -> Self {
        BodyCache { max_bytes, max_entries, entries: VecDeque::new(), bytes: 0 }
    }

    fn position(&self, id: &str, version: i64) -> Option<usize> {
        self.entries.iter().position(|e| e.version == version && e.id == id)
    }

    /// The body kept for this version of the message, now the most recently used.
    pub fn get(&mut self, id: &str, version: i64) -> Option<&MessageBody> {
        let at = self.position(id, version)?;
        let entry = self.entries.remove(at)?;
        self.entries.push_back(entry);
        self.entries.back().map(|e| &e.body)
    }

    /// Keeps `body` as the most recently used, then lets the oldest go while over a limit.
    pub fn set(&mut self, id: &str, version: i64, body: MessageBody) {
        if let Some(at) = self.position(id, version) {
            if let Some(old) = self.entries.remove(at) {
                self.bytes -= old.bytes;
            }
        }
        let bytes = body_byte_size(&body);
        if bytes > self.max_bytes {
            return;
        }
        self.entries.push_back(Entry { id: id.to_owned(), version, body, bytes });
        self.bytes += bytes;
        self.evict_to(self.max_bytes, self.max_entries);
    }

    fn evict_to(&mut self, max_bytes: usize, max_entries: usize) {
        while self.bytes > max_bytes || self.entries.len() > max_entries {
            let Some(old) = self.entries.pop_front() else { break };
            self.bytes -= old.bytes;
        }
    }

    /// Once navigation pauses, shrink the reusable copies. The open reader owns
    /// its own bodies and the next read can grow the LRU back to its usual limits.
    pub fn trim_idle(&mut self) -> bool {
        let before = self.entries.len();
        self.evict_to(1024 * 1024, 8);
        before != self.entries.len()
    }

    /// Keeps at most `max_bytes` and `max_entries` from now on (the memory measurement compares
    /// without).
    pub fn set_limits(&mut self, max_bytes: usize, max_entries: usize) {
        (self.max_bytes, self.max_entries) = (max_bytes, max_entries);
        self.evict_to(max_bytes, max_entries);
    }

    /// Lets every body go but those of the messages in `keep`; returns how many went.
    pub fn trim(&mut self, keep: &HashSet<&str>) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| keep.contains(e.id.as_str()));
        self.bytes = self.entries.iter().map(|e| e.bytes).sum();
        before - self.entries.len()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(html: &str) -> MessageBody {
        MessageBody { html_body: html.to_owned(), text_body: String::new(), inline_previews: Default::default() }
    }

    #[test]
    fn sizes_count_utf16_units_twice() {
        let mut b = body("ab");
        b.text_body = "中".into();
        b.inline_previews.insert("cid".into(), "😀".into());
        // 2 + 1 + 2 units.
        assert_eq!(body_byte_size(&b), 10);
    }

    #[test]
    fn idle_trim_respects_recency_and_bytes_without_lowering_future_limits() {
        let mut cache = BodyCache::default();
        for version in 0..12 {
            cache.set("m", version, body("small"));
        }
        assert!(cache.get("m", 0).is_some());
        assert!(cache.trim_idle());
        assert_eq!(cache.len(), 8);
        assert_eq!(cache.bytes(), 80);
        assert!(cache.get("m", 0).is_some());
        assert!(cache.get("m", 4).is_none());
        assert!(!cache.trim_idle());
        cache.set("big", 0, body(&"a".repeat(600_000)));
        assert_eq!(cache.len(), 9);
        assert!(cache.trim_idle());
        assert_eq!((cache.len(), cache.bytes()), (0, 0));
    }

    #[test]
    fn versions_are_kept_apart() {
        let mut cache = BodyCache::default();
        cache.set("m", 1, body("one"));
        assert!(cache.get("m", 2).is_none());
        assert_eq!(cache.get("m", 1).map(|b| b.html_body.as_str()), Some("one"));
        cache.set("m", 2, body("two"));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn the_least_recently_used_go_first() {
        let mut cache = BodyCache::new(1_000, 2);
        cache.set("a", 1, body("a"));
        cache.set("b", 1, body("b"));
        // Reading `a` makes `b` the oldest.
        assert!(cache.get("a", 1).is_some());
        cache.set("c", 1, body("c"));
        assert!(cache.get("b", 1).is_none());
        assert!(cache.get("a", 1).is_some() && cache.get("c", 1).is_some());
    }

    #[test]
    fn the_byte_budget_holds_and_a_body_over_it_is_not_kept() {
        let mut cache = BodyCache::new(20, 64);
        cache.set("a", 1, body("aaaa")); // 8 bytes
        cache.set("b", 1, body("bbbb")); // 16
        cache.set("c", 1, body("cccc")); // 24 > 20: `a` goes
        assert_eq!((cache.len(), cache.bytes()), (2, 16));
        assert!(cache.get("a", 1).is_none());
        cache.set("d", 1, body("dddddddddddd")); // 24 bytes alone
        assert!(cache.get("d", 1).is_none());
        assert_eq!(cache.len(), 2);
        // Set again, an entry replaces itself.
        cache.set("b", 1, body("b"));
        assert_eq!((cache.len(), cache.bytes()), (2, 10));
    }

    #[test]
    fn trimming_keeps_only_the_named_messages() {
        let mut cache = BodyCache::default();
        for id in ["a", "b", "c"] {
            cache.set(id, 1, body(id));
        }
        cache.set("a", 2, body("a2"));
        let keep: HashSet<&str> = ["a"].into_iter().collect();
        assert_eq!(cache.trim(&keep), 2);
        assert_eq!((cache.len(), cache.bytes()), (2, 6));
    }
}
