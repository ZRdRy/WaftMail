//! The memory cache of remote pictures, shared by every mail.
//!
//! In the shipping app every mail's frame lives in the same web process, whose memory cache
//! WebKit shares between documents: a picture one mail loaded is shown by the next mail that
//! uses the same address without a request while its response is fresh, and asked for again
//! with `If-None-Match`/`If-Modified-Since` once it is stale (`CachedResourceLoader::
//! determineRevalidationPolicy`, `CacheValidation.cpp`). This cache does the same, with these
//! differences:
//!
//! - It keeps the bytes as they came (encoded), never decoded pixels: a body decodes its
//!   pictures, and a picture shown by several bodies at once is decoded once
//!   (`shared_decodes` in vendor/blitz-dom/src/net.rs). Decoded pixels go with the last body
//!   showing them, as WebKit drops a dead resource's decoded data.
//! - It holds at most [`Limits::cache_bytes`](crate::Limits) (32 MiB), least recently used
//!   first out, and no picture over an eighth of that. Nothing is written to disk (WebKit also
//!   keeps a disk cache).
//! - A response with `Cache-Control: no-store` is not kept at all (WebKit keeps it in memory
//!   but never reuses it in another document), nor is one that can never be reused without a
//!   full request: no freshness and no validator.
//! - A picture reached through a redirect is not kept (WebKit keeps a `301` and redirects with
//!   their own freshness): it is asked for again, redirect included, as WebKit asks again for
//!   most `302`s.
//! - Only `200` responses are kept.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, AGE, CACHE_CONTROL, DATE, ETAG, EXPIRES, IF_MODIFIED_SINCE, IF_NONE_MATCH,
    LAST_MODIFIED, PRAGMA,
};

/// The response headers freshness and revalidation read; a `304` updates them.
const KEPT_HEADERS: [HeaderName; 7] = [CACHE_CONTROL, PRAGMA, EXPIRES, DATE, AGE, LAST_MODIFIED, ETAG];

/// Bytes counted for an entry beyond its picture: its address and headers, roughly.
const ENTRY_OVERHEAD: usize = 256;

/// The cache key: the address without its fragment, which is never sent.
pub(crate) fn key(url: &url::Url) -> String {
    let mut url = url.clone();
    url.set_fragment(None);
    url.into()
}

/// What the cache has for an address.
pub(crate) enum Lookup {
    /// A fresh picture: shown without a request.
    Fresh(Bytes),
    /// A stale one the server can confirm: ask with these headers, and on `304 Not Modified`
    /// show `body`.
    Stale { body: Bytes, conditional: HeaderMap },
    Miss,
}

/// How a response may be reused (RFC 9111 §4.2, as WebKit's `computeFreshnessLifetimeForHTTPFamily`
/// and `computeCurrentAge` read it).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Freshness {
    pub no_store: bool,
    /// How long the response is fresh, counted from its creation at the server.
    pub lifetime: Duration,
    /// Its age when it arrived.
    pub initial_age: Duration,
    pub validators: bool,
}

impl Freshness {
    pub(crate) fn of(headers: &HeaderMap, received: SystemTime) -> Freshness {
        let mut no_store = false;
        let mut no_cache = false;
        let mut max_age = None;
        for value in headers.get_all(CACHE_CONTROL) {
            for directive in value.to_str().unwrap_or("").split(',') {
                let (name, arg) = directive.split_once('=').unwrap_or((directive, ""));
                match name.trim().to_ascii_lowercase().as_str() {
                    "no-store" => no_store = true,
                    "no-cache" => no_cache = true,
                    // An unreadable max-age makes the response stale (RFC 9111 §1.2.2).
                    "max-age" if max_age.is_none() => {
                        max_age = Some(arg.trim().trim_matches('"').parse::<u64>().unwrap_or(0))
                    }
                    _ => {}
                }
            }
        }
        // HTTP/1.0's `Pragma: no-cache`, read only without `Cache-Control`, as WebKit does.
        if !headers.contains_key(CACHE_CONTROL)
            && headers
                .get_all(PRAGMA)
                .iter()
                .any(|v| v.to_str().is_ok_and(|v| v.to_ascii_lowercase().contains("no-cache")))
        {
            no_cache = true;
        }
        let date = |name| headers.get(name).and_then(|v: &HeaderValue| httpdate::parse_http_date(v.to_str().ok()?).ok());
        let created = date(DATE).unwrap_or(received);
        let lifetime = if no_cache {
            Duration::ZERO
        } else if let Some(seconds) = max_age {
            Duration::from_secs(seconds)
        } else if let Some(expires) = headers.get(EXPIRES) {
            // An unreadable date (often "0" or "-1") means already expired.
            expires
                .to_str()
                .ok()
                .and_then(|v| httpdate::parse_http_date(v).ok())
                .and_then(|expires| expires.duration_since(created).ok())
                .unwrap_or(Duration::ZERO)
        } else if let Some(modified) = date(LAST_MODIFIED) {
            // The heuristic: a tenth of the time since it last changed.
            created.duration_since(modified).unwrap_or(Duration::ZERO) / 10
        } else {
            Duration::ZERO
        };
        let apparent = received.duration_since(created).unwrap_or(Duration::ZERO);
        let stated = headers
            .get(AGE)
            .and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok())
            .map_or(Duration::ZERO, Duration::from_secs);
        Freshness {
            no_store,
            lifetime,
            initial_age: apparent.max(stated),
            validators: headers.contains_key(ETAG) || headers.contains_key(LAST_MODIFIED),
        }
    }

    /// Whether, kept since `stored`, it is still fresh at `now`.
    fn fresh(&self, stored: Instant, now: Instant) -> bool {
        self.initial_age + now.saturating_duration_since(stored) < self.lifetime
    }

    /// Whether keeping it can save a request or a download.
    fn worth_keeping(&self) -> bool {
        !self.no_store && (self.lifetime > self.initial_age || self.validators)
    }
}

struct Entry {
    body: Bytes,
    headers: HeaderMap,
    freshness: Freshness,
    stored: Instant,
    /// Its place in the use order.
    used: u64,
    size: usize,
}

#[derive(Default)]
struct Inner {
    entries: HashMap<String, Entry>,
    /// Use order: the oldest first.
    order: BTreeMap<u64, String>,
    clock: u64,
    bytes: usize,
}

impl Inner {
    fn touch(&mut self, key: &str) {
        self.clock += 1;
        let clock = self.clock;
        if let Some(entry) = self.entries.get_mut(key) {
            self.order.remove(&entry.used);
            entry.used = clock;
            self.order.insert(clock, key.to_owned());
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some(entry) = self.entries.remove(key) {
            self.order.remove(&entry.used);
            self.bytes -= entry.size;
        }
    }
}

/// Remote pictures' responses, by address, up to a number of bytes.
pub struct PictureCache {
    capacity: usize,
    inner: Mutex<Inner>,
}

impl PictureCache {
    pub fn new(capacity: usize) -> Self {
        PictureCache { capacity, inner: Mutex::new(Inner::default()) }
    }

    /// The bytes held now (pictures plus a fixed allowance per entry).
    pub fn bytes(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.bytes)
    }

    /// How many pictures are held.
    pub fn len(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.entries.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn lookup(&self, key: &str) -> Lookup {
        let Ok(mut inner) = self.inner.lock() else { return Lookup::Miss };
        let Some(entry) = inner.entries.get(key) else { return Lookup::Miss };
        let lookup = if entry.freshness.fresh(entry.stored, Instant::now()) {
            Lookup::Fresh(entry.body.clone())
        } else {
            let mut conditional = HeaderMap::new();
            if let Some(etag) = entry.headers.get(ETAG) {
                conditional.insert(IF_NONE_MATCH, etag.clone());
            }
            if let Some(modified) = entry.headers.get(LAST_MODIFIED) {
                conditional.insert(IF_MODIFIED_SINCE, modified.clone());
            }
            if conditional.is_empty() {
                return Lookup::Miss;
            }
            Lookup::Stale { body: entry.body.clone(), conditional }
        };
        inner.touch(key);
        lookup
    }

    /// Keeps a `200` response if it can be reused, and forgets any older one for the address.
    pub(crate) fn store(&self, key: &str, body: Bytes, headers: &HeaderMap, received: (SystemTime, Instant)) {
        let mut kept = HeaderMap::new();
        for name in KEPT_HEADERS {
            for value in headers.get_all(&name) {
                kept.append(name.clone(), value.clone());
            }
        }
        self.put(key, body, kept, received);
    }

    /// The server confirmed a stale picture (`304 Not Modified`): its new headers replace the
    /// kept ones (RFC 9111 §4.3.4) and it is fresh again for as long as they say.
    pub(crate) fn revalidated(&self, key: &str, body: Bytes, headers: &HeaderMap, received: (SystemTime, Instant)) {
        let Ok(inner) = self.inner.lock() else { return };
        let mut kept = inner.entries.get(key).map(|e| e.headers.clone()).unwrap_or_default();
        drop(inner);
        for name in KEPT_HEADERS {
            if headers.contains_key(&name) {
                kept.remove(&name);
                for value in headers.get_all(&name) {
                    kept.append(name.clone(), value.clone());
                }
            }
        }
        self.put(key, body, kept, received);
    }

    /// Forgets a picture whose server no longer gives it.
    pub(crate) fn forget(&self, key: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.remove(key);
        }
    }

    fn put(&self, key: &str, body: Bytes, headers: HeaderMap, (wall, instant): (SystemTime, Instant)) {
        let Ok(mut inner) = self.inner.lock() else { return };
        inner.remove(key);
        let freshness = Freshness::of(&headers, wall);
        let size = body.len() + key.len() + ENTRY_OVERHEAD;
        if !freshness.worth_keeping() || size > self.capacity / 8 {
            return;
        }
        while inner.bytes + size > self.capacity {
            let Some((_, oldest)) = inner.order.pop_first() else { break };
            if let Some(entry) = inner.entries.remove(&oldest) {
                inner.bytes -= entry.size;
            }
        }
        inner.clock += 1;
        let used = inner.clock;
        inner.order.insert(used, key.to_owned());
        inner.bytes += size;
        inner.entries.insert(key.to_owned(), Entry { body, headers, freshness, stored: instant, used, size });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(HeaderName::from_bytes(name.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
        }
        map
    }

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds)
    }

    fn date(seconds: u64) -> String {
        httpdate::fmt_http_date(at(seconds))
    }

    #[test]
    fn freshness_is_read_as_webkit_reads_it() {
        let f = |pairs: &[(&str, &str)]| Freshness::of(&headers(pairs), at(0));
        assert_eq!(f(&[("cache-control", "public, max-age=600")]).lifetime, Duration::from_secs(600));
        // max-age wins over Expires; no-cache over both.
        assert_eq!(f(&[("cache-control", "max-age=5"), ("expires", &date(900))]).lifetime, Duration::from_secs(5));
        assert_eq!(f(&[("cache-control", "max-age=600, no-cache")]).lifetime, Duration::ZERO);
        assert_eq!(f(&[("cache-control", "max-age=oops")]).lifetime, Duration::ZERO);
        assert_eq!(f(&[("date", &date(0)), ("expires", &date(300))]).lifetime, Duration::from_secs(300));
        assert_eq!(f(&[("expires", "0")]).lifetime, Duration::ZERO);
        // A tenth of the time since it changed.
        assert_eq!(f(&[("date", &date(1000)), ("last-modified", &date(0))]).lifetime, Duration::from_secs(100));
        assert_eq!(f(&[("pragma", "no-cache"), ("expires", &date(300))]).lifetime, Duration::ZERO);
        assert_eq!(f(&[("pragma", "no-cache"), ("cache-control", "max-age=60")]).lifetime, Duration::from_secs(60));
        assert!(f(&[("cache-control", "no-store, max-age=60")]).no_store);
        // Its age: the larger of Age and how old Date says it is.
        assert_eq!(f(&[("age", "30"), ("cache-control", "max-age=60")]).initial_age, Duration::from_secs(30));
        let old = Freshness::of(&headers(&[("date", &date(0)), ("age", "3")]), at(10));
        assert_eq!(old.initial_age, Duration::from_secs(10));
        assert!(f(&[("etag", "\"a\"")]).validators);
        assert!(!f(&[]).worth_keeping(), "no freshness and no validator: a full request every time");
        assert!(f(&[("etag", "\"a\"")]).worth_keeping());
        assert!(!f(&[("etag", "\"a\""), ("cache-control", "no-store")]).worth_keeping());
    }

    #[test]
    fn fresh_pictures_are_reused_and_stale_ones_confirmed() {
        let cache = PictureCache::new(1 << 20);
        let now = (SystemTime::now(), Instant::now());
        let picture = Bytes::from_static(b"picture");
        cache.store("https://a.test/fresh", picture.clone(), &headers(&[("cache-control", "max-age=60")]), now);
        assert!(matches!(cache.lookup("https://a.test/fresh"), Lookup::Fresh(b) if b == picture));
        cache.store("https://a.test/etag", picture.clone(), &headers(&[("etag", "\"v1\""), ("cache-control", "no-cache")]), now);
        let Lookup::Stale { conditional, .. } = cache.lookup("https://a.test/etag") else { panic!("stale") };
        assert_eq!(conditional.get(IF_NONE_MATCH).unwrap(), "\"v1\"");
        // The 304's headers make it fresh.
        cache.revalidated("https://a.test/etag", picture.clone(), &headers(&[("cache-control", "max-age=60")]), now);
        assert!(matches!(cache.lookup("https://a.test/etag"), Lookup::Fresh(_)));
        cache.store("https://a.test/none", picture.clone(), &headers(&[]), now);
        cache.store("https://a.test/no-store", picture.clone(), &headers(&[("cache-control", "no-store, max-age=60")]), now);
        assert!(matches!(cache.lookup("https://a.test/none"), Lookup::Miss));
        assert!(matches!(cache.lookup("https://a.test/no-store"), Lookup::Miss));
        // A no-store answer replaces a kept one.
        cache.store("https://a.test/fresh", picture, &headers(&[("cache-control", "no-store")]), now);
        assert!(matches!(cache.lookup("https://a.test/fresh"), Lookup::Miss));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn the_least_recently_used_go_first_and_the_bytes_stay_under_the_limit() {
        let capacity = 8 * (1000 + ENTRY_OVERHEAD + 20);
        let cache = PictureCache::new(capacity);
        let now = (SystemTime::now(), Instant::now());
        let fresh = headers(&[("cache-control", "max-age=60")]);
        let url = |i: usize| format!("https://a.test/{i:04}");
        for i in 0..6 {
            cache.store(&url(i), Bytes::from(vec![0u8; 1000]), &fresh, now);
        }
        // 0 used again, so 1 is now the oldest.
        assert!(matches!(cache.lookup(&url(0)), Lookup::Fresh(_)));
        for i in 6..12 {
            cache.store(&url(i), Bytes::from(vec![0u8; 1000]), &fresh, now);
            assert!(cache.bytes() <= capacity);
        }
        assert!(matches!(cache.lookup(&url(0)), Lookup::Fresh(_)), "kept: used recently");
        assert!(matches!(cache.lookup(&url(1)), Lookup::Miss), "dropped: the oldest");
        assert!(matches!(cache.lookup(&url(11)), Lookup::Fresh(_)));
        // Over an eighth of the capacity: not kept.
        cache.store("https://a.test/big", Bytes::from(vec![0u8; capacity / 8]), &fresh, now);
        assert!(matches!(cache.lookup("https://a.test/big"), Lookup::Miss));
        assert_eq!(key(&url::Url::parse("https://a.test/p.png#x").unwrap()), "https://a.test/p.png");
    }
}
