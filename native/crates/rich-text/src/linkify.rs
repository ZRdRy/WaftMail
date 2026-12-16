//! URL and e-mail detection approximating linkifyjs 4.4 (which TipTap's Link extension uses
//! for autolinking and link-on-paste). Scheme URLs (`http`, `https`, `ftp`, `ftps`, `file`,
//! `mailto`, `tel`), e-mail addresses, and bare host names ending in a known top-level domain
//! (`example.com`, `www.example.com`, `localhost:3000`) are found; trailing punctuation and
//! unbalanced closing brackets are left out like linkify does. Offsets are UTF-8 byte offsets.

#[derive(Clone, Debug, PartialEq)]
pub struct LinkMatch {
    pub is_email: bool,
    pub value: String,
    pub href: String,
    pub start: usize,
    pub end: usize,
}

/// A linkify token of a single word: text or link.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub value: String,
    pub is_link: bool,
    pub href: Option<String>,
    pub start: usize,
    pub end: usize,
}

/// Generic and common top-level domains recognised besides every two-letter country code.
const TLDS: &[&str] = &[
    "com", "net", "org", "edu", "gov", "mil", "int", "info", "biz", "name", "pro", "aero", "coop", "museum", "mobi", "asia",
    "tel", "travel", "jobs", "cat", "app", "dev", "page", "xyz", "online", "site", "tech", "store", "blog", "cloud", "shop",
    "email", "news", "live", "art", "design", "top", "club", "vip", "fun", "link", "click", "space", "website", "one",
    "world", "today", "life", "photography", "photo", "photos", "zip", "mov", "wiki", "work", "works", "agency", "studio",
    "media", "digital", "network", "systems", "software", "solutions", "services", "company", "group", "team", "global",
    "help", "support", "codes", "host", "hosting", "domains", "email", "mail", "chat", "social", "video", "music", "game",
    "games", "play", "bot", "ai", "io", "co", "me", "tv", "cc", "ly", "gg", "fm", "is", "im", "to", "sh", "so", "academy",
    "school", "education", "university", "health", "care", "bank", "finance", "money", "capital", "fund", "law", "legal",
    "news", "press", "events", "family", "love", "plus", "run", "build", "systems", "technology", "engineering", "ltd",
    "llc", "inc", "gmbh", "berlin", "london", "nyc", "paris", "tokyo", "moe", "cn", "jp", "kr", "uk", "us", "de", "fr",
    "localhost", "local", "example", "test", "invalid", "onion", "arpa", "google", "apple", "microsoft", "amazon",
    "xn--fiqs8s", "xn--55qx5d", "公司", "网络", "中国", "中國", "在线", "网址", "测试", "例子",
];

fn is_tld(label: &str) -> bool {
    let lower = label.to_lowercase();
    if lower.chars().count() == 2 && lower.chars().all(|c| c.is_ascii_alphabetic()) {
        return true;
    }
    TLDS.contains(&lower.as_str())
}

fn is_label_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

fn is_ws(c: char) -> bool {
    crate::html::dom::is_js_space(c)
}

const SCHEMES: &[&str] = &["https://", "http://", "ftps://", "ftp://", "file://"];
const COLON_SCHEMES: &[&str] = &["mailto:", "tel:"];

fn is_local_char(c: char) -> bool {
    c.is_alphanumeric() || "!#$%&'*+/=?^_`{|}~.-".contains(c)
}

/// Parses a host (`label(.label)*` ending in a TLD) starting at `i`; returns its end.
fn parse_host(s: &str, i: usize, require_tld: bool) -> Option<usize> {
    let mut end = i;
    for (off, c) in s[i..].char_indices() {
        if is_label_char(c) || c == '.' {
            end = i + off + c.len_utf8();
        } else {
            break;
        }
    }
    let mut host = &s[i..end];
    while host.ends_with('.') || host.ends_with('-') {
        host = &host[..host.len() - 1];
    }
    if host.is_empty() {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.iter().any(|l| l.is_empty()) {
        return None;
    }
    let last = labels[labels.len() - 1];
    let ok = if labels.len() >= 2 {
        is_tld(last) && !last.chars().all(|c| c.is_ascii_digit())
    } else {
        !require_tld && last.eq_ignore_ascii_case("localhost")
    };
    if !ok {
        return None;
    }
    Some(i + host.len())
}

/// Extends a link over a port and path, then drops trailing punctuation and unbalanced
/// closing brackets.
fn extend_tail(s: &str, mut end: usize, allow_port: bool) -> usize {
    let bytes = s.as_bytes();
    if allow_port && end < s.len() && bytes[end] == b':' {
        let digits = s[end + 1..].bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits > 0 {
            end += 1 + digits;
        }
    }
    if end < s.len() && matches!(bytes[end], b'/' | b'?' | b'#') {
        let rest = &s[end..];
        let len = rest.char_indices().find(|(_, c)| is_ws(*c)).map(|(i, _)| i).unwrap_or(rest.len());
        end += len;
    }
    trim_trailing(s, end)
}

fn trim_trailing(s: &str, mut end: usize) -> usize {
    loop {
        let Some(c) = s[..end].chars().next_back() else { return end };
        let trim = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '“' | '”' | '‘' | '’' | '。' | '，' | '；' | '：' | '！' | '？' | '、' => true,
            ')' | ']' | '}' | '>' | '）' | '】' | '」' | '』' => {
                let open = match c {
                    ')' => '(',
                    ']' => '[',
                    '}' => '{',
                    '>' => '<',
                    '）' => '（',
                    '】' => '【',
                    '」' => '「',
                    _ => '『',
                };
                let opens = s[..end].chars().filter(|&x| x == open).count();
                let closes = s[..end].chars().filter(|&x| x == c).count();
                closes > opens
            }
            _ => false,
        };
        if !trim {
            return end;
        }
        end -= c.len_utf8();
    }
}

/// Finds links in a run of text without whitespace, starting at `seg_start` in `text`.
fn find_in_segment(text: &str, seg_start: usize, seg_end: usize, out: &mut Vec<LinkMatch>) {
    let seg = &text[seg_start..seg_end];
    let mut i = 0;
    while i < seg.len() {
        let c = seg[i..].chars().next().unwrap();
        let prev = seg[..i].chars().next_back();
        let at_boundary = prev.is_none_or(|p| !p.is_alphanumeric());
        // Scheme URLs.
        if at_boundary {
            let lower: String = seg[i..].chars().take(8).collect::<String>().to_lowercase();
            if let Some(scheme) = SCHEMES.iter().find(|s| lower.starts_with(**s)) {
                let rest_start = i + scheme.len();
                let len = seg[rest_start..].len();
                if len > 0 {
                    let end = trim_trailing(seg, seg.len());
                    if end > rest_start {
                        let value = &seg[i..end];
                        out.push(LinkMatch {
                            is_email: false,
                            value: value.to_string(),
                            href: value.to_string(),
                            start: seg_start + i,
                            end: seg_start + end,
                        });
                        i = end;
                        continue;
                    }
                }
            }
            if let Some(scheme) = COLON_SCHEMES.iter().find(|s| lower.starts_with(**s)) {
                let rest_start = i + scheme.len();
                let end = trim_trailing(seg, seg.len());
                if end > rest_start {
                    let value = &seg[i..end];
                    out.push(LinkMatch {
                        is_email: false,
                        value: value.to_string(),
                        href: value.to_string(),
                        start: seg_start + i,
                        end: seg_start + end,
                    });
                    i = end;
                    continue;
                }
            }
        }
        // E-mail addresses: the local part runs up to an '@'.
        if is_local_char(c) && prev.is_none_or(|p| !is_local_char(p)) {
            let local_len = seg[i..].char_indices().find(|(_, ch)| !is_local_char(*ch)).map(|(o, _)| o).unwrap_or(seg.len() - i);
            let at = i + local_len;
            if local_len > 0 && at < seg.len() && seg.as_bytes()[at] == b'@' && !seg[i..at].starts_with('.') && !seg[i..at].ends_with('.') {
                if let Some(host_end) = parse_host(seg, at + 1, true) {
                    let end = trim_trailing(seg, host_end);
                    let value = &seg[i..end];
                    out.push(LinkMatch {
                        is_email: true,
                        value: value.to_string(),
                        href: format!("mailto:{value}"),
                        start: seg_start + i,
                        end: seg_start + end,
                    });
                    i = end;
                    continue;
                }
            }
        }
        // Bare host names.
        if is_label_char(c) && prev.is_none_or(|p| !is_label_char(p) && p != '.' && p != '@') {
            if let Some(host_end) = parse_host(seg, i, false) {
                let end = extend_tail(seg, host_end, true);
                let is_localhost = seg[i..host_end].eq_ignore_ascii_case("localhost");
                if !is_localhost || end > host_end {
                    let value = &seg[i..end];
                    out.push(LinkMatch {
                        is_email: false,
                        value: value.to_string(),
                        href: format!("http://{value}"),
                        start: seg_start + i,
                        end: seg_start + end,
                    });
                    i = end;
                    continue;
                }
            }
        }
        i += c.len_utf8();
    }
}

/// `linkify.find(text)`.
pub fn find(text: &str) -> Vec<LinkMatch> {
    let mut out = Vec::new();
    let mut seg_start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if is_ws(c) {
            if let Some(s) = seg_start.take() {
                find_in_segment(text, s, i, &mut out);
            }
        } else if seg_start.is_none() {
            seg_start = Some(i);
        }
    }
    if let Some(s) = seg_start {
        find_in_segment(text, s, text.len(), &mut out);
    }
    out
}

/// `linkify.tokenize(word)`: alternating text and link tokens.
pub fn tokenize(word: &str) -> Vec<Token> {
    let links = find(word);
    let mut out = Vec::new();
    let mut pos = 0;
    for l in links {
        if l.start > pos {
            out.push(Token { value: word[pos..l.start].to_string(), is_link: false, href: None, start: pos, end: l.start });
        }
        out.push(Token { value: l.value.clone(), is_link: true, href: Some(l.href.clone()), start: l.start, end: l.end });
        pos = l.end;
    }
    if pos < word.len() {
        out.push(Token { value: word[pos..].to_string(), is_link: false, href: None, start: pos, end: word.len() });
    }
    out
}

/// TipTap Link's default `shouldAutoLink`.
pub fn should_auto_link(url: &str) -> bool {
    let has_protocol = {
        let mut chars = url.chars();
        let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
        let scheme_len = url.chars().take_while(|c| c.is_ascii_alphanumeric() || "+.-".contains(*c)).count();
        first_ok && url[scheme_len..].starts_with("://")
    };
    let has_maybe_protocol = {
        let first_ok = url.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        let scheme_len = url.chars().take_while(|c| c.is_ascii_alphanumeric() || "+.-".contains(*c)).count();
        first_ok && url[scheme_len..].starts_with(':')
    };
    if has_protocol || (has_maybe_protocol && !url.contains('@')) {
        return true;
    }
    let without_userinfo = if url.contains('@') { url.rsplit('@').next().unwrap() } else { url };
    let hostname = without_userinfo.split(['/', '?', '#', ':']).next().unwrap_or("");
    let parts: Vec<&str> = hostname.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| (1..=3).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit())) {
        return false;
    }
    hostname.contains('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(t: &str) -> Vec<(String, String)> {
        find(t).into_iter().map(|l| (l.value, l.href)).collect()
    }

    #[test]
    fn matches_linkify_samples() {
        assert_eq!(values("ttps://example.com/page"), vec![("example.com/page".into(), "http://example.com/page".into())]);
        assert_eq!(values("see https://example.com/page"), vec![("https://example.com/page".into(), "https://example.com/page".into())]);
        assert_eq!(values("example.com."), vec![("example.com".into(), "http://example.com".into())]);
        assert_eq!(values("(example.com)"), vec![("example.com".into(), "http://example.com".into())]);
        assert_eq!(values("www.example.com"), vec![("www.example.com".into(), "http://www.example.com".into())]);
        assert_eq!(values("foo@example.com"), vec![("foo@example.com".into(), "mailto:foo@example.com".into())]);
        assert_eq!(values("example.com/path)."), vec![("example.com/path".into(), "http://example.com/path".into())]);
        assert_eq!(values("localhost:3000"), vec![("localhost:3000".into(), "http://localhost:3000".into())]);
        assert!(values("user@mail").is_empty());
        assert!(values("192.168.1.1").is_empty());
        assert_eq!(tokenize("(example.com)").len(), 3);
        assert_eq!(tokenize("example.com.").len(), 2);
    }
}
