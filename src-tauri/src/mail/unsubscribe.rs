//! Leaving mailing lists: RFC 2369 `List-Unsubscribe` and RFC 8058 one-click unsubscribe.
//!
//! A one-click request is sent from this computer without showing the address to the user,
//! so it is reserved for ordinary mail and public HTTPS sites. Everything else opens the
//! page through the usual link checks, or prepares a message the user sends themselves.

use crate::models::MessageDetail;
use crate::security;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

const ONE_CLICK_BODY: &str = "List-Unsubscribe=One-Click";
const MAX_REDIRECTS: usize = 3;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; Waft one-click unsubscribe)";

#[derive(Debug, Default, PartialEq)]
pub struct ListUnsubscribe {
    pub https: Option<Url>,
    pub mailto: Option<Url>,
}

fn without_whitespace(value: &str) -> String {
    value.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The first HTTPS and mailto addresses of a `List-Unsubscribe` value. Each address sits in
/// angle brackets and may be folded across lines; a bare comma-separated list also works.
pub fn parse_list_unsubscribe(raw: &str) -> ListUnsubscribe {
    let candidates: Vec<String> = if raw.contains('<') {
        raw.split('<')
            .skip(1)
            .filter_map(|part| part.split_once('>').map(|(uri, _)| without_whitespace(uri)))
            .collect()
    } else {
        raw.split(',').map(without_whitespace).collect()
    };
    let mut found = ListUnsubscribe::default();
    for candidate in candidates {
        let Ok(url) = Url::parse(&candidate) else {
            continue;
        };
        match url.scheme() {
            "https" if found.https.is_none() && url.host_str().is_some() => found.https = Some(url),
            "mailto" if found.mailto.is_none() => found.mailto = Some(url),
            _ => {}
        }
    }
    found
}

/// `List-Unsubscribe-Post: List-Unsubscribe=One-Click` (RFC 8058).
pub fn one_click_requested(post: Option<&str>) -> bool {
    post.is_some_and(|value| without_whitespace(value).eq_ignore_ascii_case(ONE_CLICK_BODY))
}

/// A site that may receive an automatic request: HTTPS on the default port, named by a
/// registered public domain, not wrapping another address (Google or Outlook link
/// protection), and not one the link checks would question.
pub fn one_click_target(url: &Url) -> bool {
    let Some(url::Host::Domain(host)) = url.host() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && psl::domain(host.as_bytes()).is_some_and(|domain| domain.suffix().is_known())
        && security::link_preview(url).host.as_str() == url.host_str().unwrap_or_default()
        && security::link_open_warning(url, "").is_none()
}

/// The pieces of a `mailto:` unsubscribe address. Copy and blind-copy fields are ignored so
/// the message only goes to the list's own address.
#[derive(Debug, PartialEq)]
pub struct MailtoRequest {
    pub to: Vec<String>,
    pub subject: String,
    pub body: String,
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(value)) => {
                out.push(value);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn plain_text(value: &str, limit: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(limit)
        .collect::<String>()
        .trim()
        .to_string()
}

fn mail_address(value: &str) -> Option<String> {
    let value = value.trim();
    let (local, domain) = value.split_once('@')?;
    let valid = !local.is_empty()
        && domain.contains('.')
        && !domain.contains('@')
        && value.len() <= 254
        && !value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ',' | ';' | '"'));
    valid.then(|| value.to_string())
}

pub fn mailto_request(url: &Url) -> Option<MailtoRequest> {
    if url.scheme() != "mailto" {
        return None;
    }
    let to: Vec<String> = percent_decode(url.path())
        .split(',')
        .filter_map(mail_address)
        .collect();
    if to.is_empty() {
        return None;
    }
    let (mut subject, mut body) = (None, None);
    for pair in url.query().unwrap_or_default().split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key.to_ascii_lowercase().as_str() {
            "subject" if subject.is_none() => subject = Some(plain_text(&percent_decode(value), 200)),
            "body" if body.is_none() => body = Some(plain_text(&percent_decode(value), 2000)),
            _ => {}
        }
    }
    Some(MailtoRequest {
        to,
        subject: subject.filter(|s| !s.is_empty()).unwrap_or_else(|| "unsubscribe".into()),
        body: body.unwrap_or_default(),
    })
}

#[derive(Debug, PartialEq)]
pub enum Plan {
    /// Send the RFC 8058 request on the user's behalf.
    OneClick(Url),
    /// Open the sender's unsubscribe page through the usual link checks.
    Page(Url),
    /// Prepare a message to the list's unsubscribe address.
    Mail(MailtoRequest),
}

/// How to leave the list that sent `msg`. One-click is only used for ordinary mail: not spam
/// and not flagged by the risk checks.
pub fn plan(msg: &MessageDetail, risk_level: &str) -> Option<Plan> {
    if msg.is_draft {
        return None;
    }
    let found = parse_list_unsubscribe(msg.list_unsubscribe.as_deref()?);
    if let Some(url) = found.https {
        let ordinary = !msg.is_spam && risk_level == "safe";
        if ordinary
            && one_click_requested(msg.list_unsubscribe_post.as_deref())
            && one_click_target(&url)
        {
            return Some(Plan::OneClick(url));
        }
        return Some(Plan::Page(url));
    }
    found.mailto.as_ref().and_then(mailto_request).map(Plan::Mail)
}

/// Only addresses outside the local network are connected to, whatever the name resolves to.
struct PublicResolver;

pub fn public_addresses(found: impl IntoIterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    found
        .into_iter()
        .filter(|address| security::is_public_address(address.ip()))
        .collect()
}

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let public = public_addresses(tokio::net::lookup_host((host.as_str(), 0)).await?);
            if public.is_empty() {
                return Err("unsubscribe site has no public address".into());
            }
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// RFC 8058 forbids redirects. Some senders still move their endpoint; only redirects that
/// repeat the POST to another eligible site are followed.
pub fn follow_redirect(status: reqwest::StatusCode, target: &Url, previous: usize) -> bool {
    matches!(status.as_u16(), 307 | 308) && previous <= MAX_REDIRECTS && one_click_target(target)
}

/// No cookies, proxy, referrer or credentials; a short timeout.
pub fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .referer(false)
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .dns_resolver(Arc::new(PublicResolver))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if follow_redirect(attempt.status(), attempt.url(), attempt.previous().len()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| e.without_url().to_string())
}

pub fn one_click_request(client: &reqwest::Client, url: &Url) -> reqwest::RequestBuilder {
    client
        .post(url.clone())
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(ONE_CLICK_BODY)
}

/// Errors never carry the address, which can identify the subscriber.
pub async fn send_one_click(url: &Url) -> Result<(), String> {
    if !one_click_target(url) {
        return Err("unsubscribe address is not eligible for one-click".into());
    }
    let client = client()?;
    let response = one_click_request(&client, url)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let status = response.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(format!("unsubscribe site answered HTTP {}", status.as_u16()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Participant;

    fn url(value: &str) -> Url {
        Url::parse(value).unwrap()
    }

    fn newsletter(unsubscribe: Option<&str>, post: Option<&str>) -> MessageDetail {
        MessageDetail {
            id: "acc:list:1".into(),
            thread_id: "thread".into(),
            account_id: "acc".into(),
            remote_uid: None,
            rfc_message_id: "<weekly@lists.example.com>".into(),
            subject: "Weekly".into(),
            snippet: String::new(),
            from: Participant {
                name: "Weekly".into(),
                email: "news@lists.example.com".into(),
            },
            reply_to: None,
            security_analysis: None,
            to: vec![],
            cc: vec![],
            bcc: vec![],
            date: 0,
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_sent: false,
            is_draft: false,
            is_spam: false,
            body_version: None,
            html_body: String::new(),
            text_body: String::new(),
            tracker_count: 0,
            tracker_vendors: vec![],
            otp_code: None,
            list_unsubscribe: unsubscribe.map(Into::into),
            list_unsubscribe_post: post.map(Into::into),
            attachments: vec![],
            local_state: None,
        }
    }

    #[test]
    fn list_unsubscribe_values_are_read_like_mail_clients_do() {
        let folded = parse_list_unsubscribe(
            "<mailto:leave@lists.example.com?subject=unsubscribe>,\r\n <https://lists.example.com/u/\r\n abc?id=1>",
        );
        assert_eq!(folded.https, Some(url("https://lists.example.com/u/abc?id=1")));
        assert_eq!(
            folded.mailto,
            Some(url("mailto:leave@lists.example.com?subject=unsubscribe"))
        );
        // Plain HTTP and unknown schemes are not offered; the first HTTPS address wins.
        let mixed = parse_list_unsubscribe(
            "(Use this) <http://lists.example.com/u>, <ftp://x.example.com>, <https://a.example.com/1>, <https://b.example.com/2>",
        );
        assert_eq!(mixed.https, Some(url("https://a.example.com/1")));
        assert_eq!(mixed.mailto, None);
        let bare = parse_list_unsubscribe("https://lists.example.com/u, mailto:leave@example.com");
        assert_eq!(bare.https, Some(url("https://lists.example.com/u")));
        assert!(bare.mailto.is_some());
        assert_eq!(parse_list_unsubscribe(""), ListUnsubscribe::default());
        assert_eq!(parse_list_unsubscribe("<not a url>"), ListUnsubscribe::default());

        assert!(one_click_requested(Some("List-Unsubscribe=One-Click")));
        assert!(one_click_requested(Some(" list-unsubscribe = one-click ")));
        assert!(!one_click_requested(Some("List-Unsubscribe=One-Click-Later")));
        assert!(!one_click_requested(Some("")));
        assert!(!one_click_requested(None));
    }

    #[test]
    fn one_click_is_only_sent_to_public_https_sites() {
        assert!(one_click_target(&url("https://lists.example.com/unsubscribe?t=abc")));
        // Sending services answer one-click requests on their own domains.
        assert!(one_click_target(&url("https://list-manage.com/unsubscribe/post?u=1")));
        assert!(one_click_target(&url("https://mandrillapp.com/unsub?md_id=1")));
        for blocked in [
            "http://lists.example.com/u",
            "https://lists.example.com:8443/u",
            "https://user:secret@lists.example.com/u",
            "https://192.168.1.1/reboot",
            "https://8.8.8.8/u",
            "https://[::1]/u",
            "https://0x7f.1/u",
            "https://localhost/u",
            "https://router.local/u",
            "https://intranet/u",
            "https://co.uk/u",
            "https://аpple.com/u",
            "https://www.google.com/url?q=https://evil.example.com/",
            "https://nam02.safelinks.protection.outlook.com/?url=https%3A%2F%2Fevil.example.com%2F",
        ] {
            assert!(!one_click_target(&url(blocked)), "{blocked}");
        }
    }

    #[test]
    fn only_ordinary_mail_that_asks_for_one_click_gets_it() {
        let one_click = "List-Unsubscribe=One-Click";
        let header = "<mailto:leave@lists.example.com>, <https://lists.example.com/u?t=1>";
        let page = url("https://lists.example.com/u?t=1");
        let mail = newsletter(Some(header), Some(one_click));
        assert_eq!(plan(&mail, "safe"), Some(Plan::OneClick(page.clone())));
        // Flagged or spam mail, or a sender that did not ask for one-click, opens the page.
        assert_eq!(plan(&mail, "caution"), Some(Plan::Page(page.clone())));
        assert_eq!(plan(&mail, "danger"), Some(Plan::Page(page.clone())));
        let mut spam = newsletter(Some(header), Some(one_click));
        spam.is_spam = true;
        assert_eq!(plan(&spam, "safe"), Some(Plan::Page(page.clone())));
        assert_eq!(
            plan(&newsletter(Some(header), None), "safe"),
            Some(Plan::Page(page.clone()))
        );
        let private = newsletter(Some("<https://10.0.0.8/u>"), Some(one_click));
        assert_eq!(plan(&private, "safe"), Some(Plan::Page(url("https://10.0.0.8/u"))));
        // Mail-only lists prepare a message to the list address and nothing else.
        let mailto = newsletter(
            Some("<mailto:leave%2Bweekly@lists.example.com?subject=Unsubscribe%20me&cc=boss@example.com&body=remove+me>"),
            Some(one_click),
        );
        assert_eq!(
            plan(&mailto, "safe"),
            Some(Plan::Mail(MailtoRequest {
                to: vec!["leave+weekly@lists.example.com".into()],
                subject: "Unsubscribe me".into(),
                body: "remove+me".into(),
            }))
        );
        let bare = newsletter(Some("<mailto:leave@lists.example.com>"), None);
        assert_eq!(
            plan(&bare, "danger"),
            Some(Plan::Mail(MailtoRequest {
                to: vec!["leave@lists.example.com".into()],
                subject: "unsubscribe".into(),
                body: String::new(),
            }))
        );
        assert_eq!(plan(&newsletter(Some("<mailto:not-an-address>"), None), "safe"), None);
        assert_eq!(plan(&newsletter(Some("<http://lists.example.com/u>"), None), "safe"), None);
        assert_eq!(plan(&newsletter(None, Some(one_click)), "safe"), None);
        let mut draft = newsletter(Some(header), Some(one_click));
        draft.is_draft = true;
        assert_eq!(plan(&draft, "safe"), None);
    }

    #[test]
    fn one_click_request_carries_only_the_rfc_8058_form() {
        let client = client().unwrap();
        let target = url("https://lists.example.com/u?t=1");
        let request = one_click_request(&client, &target).build().unwrap();
        assert_eq!(request.method(), reqwest::Method::POST);
        assert_eq!(request.url(), &target);
        assert_eq!(
            request.headers().get(reqwest::header::CONTENT_TYPE).unwrap(),
            "application/x-www-form-urlencoded"
        );
        assert_eq!(
            request.body().and_then(|body| body.as_bytes()),
            Some(b"List-Unsubscribe=One-Click".as_slice())
        );
        for private in [
            reqwest::header::COOKIE,
            reqwest::header::AUTHORIZATION,
            reqwest::header::REFERER,
        ] {
            assert!(request.headers().get(private).is_none());
        }
    }

    #[test]
    fn redirects_and_resolved_addresses_stay_public_and_https() {
        let next = url("https://lists.example.com/confirm");
        let status = reqwest::StatusCode::from_u16;
        assert!(follow_redirect(status(307).unwrap(), &next, 1));
        assert!(follow_redirect(status(308).unwrap(), &next, 3));
        assert!(!follow_redirect(status(308).unwrap(), &next, 4));
        // 301-303 turn the POST into a GET of a page, which proves nothing.
        assert!(!follow_redirect(status(302).unwrap(), &next, 1));
        assert!(!follow_redirect(status(303).unwrap(), &next, 1));
        assert!(!follow_redirect(status(307).unwrap(), &url("http://lists.example.com/c"), 1));
        assert!(!follow_redirect(status(307).unwrap(), &url("https://127.0.0.1/c"), 1));

        let resolved: Vec<SocketAddr> = [
            "93.184.216.34:0",
            "127.0.0.1:0",
            "10.1.2.3:0",
            "169.254.169.254:0",
            "100.64.0.1:0",
            "0.0.0.0:0",
            "224.0.0.1:0",
            "198.18.0.1:0",
            "[::1]:0",
            "[::ffff:192.168.0.1]:0",
            "[fd00::1]:0",
            "[fe80::1]:0",
            "[2606:4700::1111]:0",
        ]
        .iter()
        .map(|a| a.parse().unwrap())
        .collect();
        assert_eq!(
            public_addresses(resolved),
            vec![
                "93.184.216.34:0".parse::<SocketAddr>().unwrap(),
                "[2606:4700::1111]:0".parse().unwrap(),
            ]
        );
    }
}
