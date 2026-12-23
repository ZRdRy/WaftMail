//! Which connections go through a proxy, and the connection through one.
//!
//! The reader's choice (`AppSettings::network_proxy`) is about mail: IMAP, POP3 and SMTP, and
//! Gmail's and Outlook's own services.
//! - `direct` (the default) connects to the mail servers without a proxy;
//! - `system` uses the proxy the computer is set to;
//! - `manual` uses the SOCKS5 or HTTP proxy given.
//!
//! A mailbox can have its own instead (`AppSettings::account_network`): a company's reached
//! directly, over its VPN, beside a Gmail one that goes through the computer's proxy. Whatever
//! connects for a mailbox says which (`Via`).
//!
//! Everything else on the web (updates, translation, AI, looking up a domain's servers) follows
//! the computer's proxy whatever the choice, as the desktop app did, and the manual one once
//! there is one.
//!
//! A mail connection that should go through a proxy never quietly goes without it: a proxy that
//! is not running is an error that names it. Addresses on this computer and the local network
//! never go through one.
//!
//! The computer's proxy is read here, not by reqwest: reqwest's own reader would send every
//! client in the app through it (a NAS on the home network included), and on macOS it knows
//! neither the SOCKS proxy nor the list of exceptions.

use crate::models::{AppSettings, NetworkProxy};
use base64::Engine as _;
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use url::Url;

/// A proxy usually runs on this computer or beside it: it answers at once or not at all.
const DIAL: Duration = Duration::from_secs(4);
/// The proxy's own way to the mail server. Less than the callers' 15 seconds, so what the
/// reader sees names the proxy.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long what the computer's settings said is used before they are read again.
const SYSTEM_KEPT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Socks5,
    Http,
    /// An HTTP proxy spoken to over TLS (`HTTPS_PROXY=https://…`): web requests only.
    HttpOverTls,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    /// Name and password, from an address in the environment only.
    auth: Option<(String, String)>,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} {}", self.kind, self.address())
    }
}

impl Endpoint {
    /// The proxy typed in the settings.
    fn manual(settings: &NetworkProxy) -> Result<Self, String> {
        let host = settings.host.trim().trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() || settings.port == 0 {
            return Err("还没有填写代理地址和端口".into());
        }
        let kind = if settings.kind == "http" { Kind::Http } else { Kind::Socks5 };
        Ok(Self { kind, host: host.to_owned(), port: settings.port, auth: None })
    }

    /// `host:port`, or an address with its scheme. `None` for what isn't one, and for kinds of
    /// proxy not spoken here (SOCKS4).
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let url = if text.contains("://") { Url::parse(text) } else { Url::parse(&format!("http://{text}")) }.ok()?;
        let (kind, default_port) = match url.scheme() {
            "http" => (Kind::Http, 80),
            "https" => (Kind::HttpOverTls, 443),
            "socks5" | "socks5h" | "socks" => (Kind::Socks5, 1080),
            _ => return None,
        };
        let host = url.host_str().filter(|h| !h.is_empty())?.trim_start_matches('[').trim_end_matches(']').to_owned();
        let auth = (!url.username().is_empty()).then(|| (percent_decoded(url.username()), percent_decoded(url.password().unwrap_or_default())));
        Some(Self { kind, host, port: url.port().unwrap_or(default_port), auth })
    }

    /// `127.0.0.1:7890`, as messages name it.
    pub(crate) fn address(&self) -> String {
        authority(&self.host, self.port)
    }

    /// As reqwest takes it. `socks5h`: the proxy looks the name up, as it does for mail.
    fn url(&self) -> Option<Url> {
        let scheme = match self.kind {
            Kind::Socks5 => "socks5h",
            Kind::Http => "http",
            Kind::HttpOverTls => "https",
        };
        let mut url = Url::parse(&format!("{scheme}://{}", self.address())).ok()?;
        if let Some((name, password)) = &self.auth {
            url.set_username(name).ok()?;
            url.set_password(Some(password)).ok()?;
        }
        Some(url)
    }

    /// A connection to `host:port` through this proxy, the name looked up by the proxy.
    pub(crate) async fn connect(&self, host: &str, port: u16) -> Result<TcpStream, String> {
        let address = self.address();
        if self.kind == Kind::HttpOverTls {
            return Err(format!("收发邮件不支持 https:// 方式的代理 {address}，请改用 HTTP 或 SOCKS5 代理"));
        }
        let mut tcp = tokio::time::timeout(DIAL, TcpStream::connect((self.host.as_str(), self.port)))
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or_else(|| format!("无法连接代理 {address}，请确认代理软件正在运行，地址和端口正确"))?;
        let _ = tcp.set_nodelay(true);
        let step = async {
            match self.kind {
                Kind::Socks5 => self.socks5(&mut tcp, host, port).await,
                _ => self.http_connect(&mut tcp, host, port).await,
            }
        };
        match tokio::time::timeout(HANDSHAKE, step).await {
            Ok(Ok(())) => Ok(tcp),
            Ok(Err(Refused::Said(message))) => Err(message),
            Ok(Err(Refused::Io)) => Err(format!("代理 {address} 断开了连接，请检查代理类型是否选对")),
            Err(_) => Err(format!("代理 {address} 没有及时连上 {}", authority(host, port))),
        }
    }

    /// `CONNECT host:port` (RFC 9110). The answer is read a byte at a time: what follows it is
    /// already the mail server's.
    async fn http_connect(&self, tcp: &mut TcpStream, host: &str, port: u16) -> Result<(), Refused> {
        let target = authority(host, port);
        let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
        if let Some((name, password)) = &self.auth {
            let token = base64::engine::general_purpose::STANDARD.encode(format!("{name}:{password}"));
            request.push_str(&format!("Proxy-Authorization: Basic {token}\r\n"));
        }
        request.push_str("\r\n");
        tcp.write_all(request.as_bytes()).await?;
        let mut head = Vec::with_capacity(256);
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() >= 8 * 1024 {
                return Err(self.not_this_kind("HTTP"));
            }
            head.push(tcp.read_u8().await?);
            if head.len() == 5 && head != b"HTTP/" {
                return Err(self.not_this_kind("HTTP"));
            }
        }
        let status = std::str::from_utf8(&head).ok().and_then(|h| h.split_ascii_whitespace().nth(1)).unwrap_or_default();
        match status {
            s if s.len() == 3 && s.starts_with('2') => Ok(()),
            "407" => Err(self.wants_password()),
            code => Err(Refused::Said(format!("代理 {} 没有连上 {target}（{code}）", self.address()))),
        }
    }

    /// SOCKS5 (RFC 1928), with a name and password (RFC 1929) when there is one.
    async fn socks5(&self, tcp: &mut TcpStream, host: &str, port: u16) -> Result<(), Refused> {
        tcp.write_all(if self.auth.is_some() { &[5, 2, 0, 2] } else { &[5, 1, 0] }).await?;
        if tcp.read_u8().await? != 5 {
            return Err(self.not_this_kind("SOCKS5"));
        }
        match (tcp.read_u8().await?, &self.auth) {
            (0, _) => {}
            (2, Some((name, password))) if name.len() <= 255 && password.len() <= 255 => {
                let mut login = vec![1, name.len() as u8];
                login.extend_from_slice(name.as_bytes());
                login.push(password.len() as u8);
                login.extend_from_slice(password.as_bytes());
                tcp.write_all(&login).await?;
                let mut answer = [0; 2];
                tcp.read_exact(&mut answer).await?;
                if answer[1] != 0 {
                    return Err(self.wants_password());
                }
            }
            _ => return Err(self.wants_password()),
        }
        let mut request = vec![5, 1, 0];
        match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            Ok(IpAddr::V6(ip)) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            Err(_) if host.len() <= 255 => {
                request.extend_from_slice(&[3, host.len() as u8]);
                request.extend_from_slice(host.as_bytes());
            }
            Err(_) => return Err(Refused::Said("邮件服务器地址太长".into())),
        }
        request.extend_from_slice(&port.to_be_bytes());
        tcp.write_all(&request).await?;
        let mut answer = [0; 4];
        tcp.read_exact(&mut answer).await?;
        if answer[1] != 0 {
            let target = authority(host, port);
            return Err(Refused::Said(format!("代理 {} 没有连上 {target}（SOCKS {}）", self.address(), answer[1])));
        }
        // The address it connected from, which says nothing here.
        let rest = match answer[3] {
            1 => 4,
            4 => 16,
            3 => tcp.read_u8().await? as usize,
            _ => return Err(self.not_this_kind("SOCKS5")),
        };
        let mut skipped = [0; 257];
        tcp.read_exact(&mut skipped[..rest + 2]).await?;
        Ok(())
    }

    fn not_this_kind(&self, kind: &str) -> Refused {
        Refused::Said(format!("代理 {} 不是 {kind} 代理，请检查代理类型和端口", self.address()))
    }

    fn wants_password(&self) -> Refused {
        Refused::Said(format!("代理 {} 要求用户名和密码，或者拒绝了它们", self.address()))
    }
}

/// Why a proxy didn't put a connection through: in its words, or the line just ended.
enum Refused {
    Said(String),
    Io,
}

impl From<std::io::Error> for Refused {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| bytes.get(at + 1..at + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// This computer and the local network: never through a proxy. A name without a dot is one the
/// local network gives out.
fn stays_local(host: &str) -> bool {
    let host = bare(host);
    match host.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
        Ok(IpAddr::V6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback() || ip.is_unspecified() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
        Err(_) => !host.contains('.') || host.ends_with(".local") || host.ends_with(".localhost"),
    }
}

/// A host as it is compared: lower case, without the brackets of an IPv6 address or a final dot.
fn bare(host: &str) -> String {
    host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase()
}

/// A host the computer's settings, or `NO_PROXY`, keep off the proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Except {
    /// `10.0.0.0/8`, `169.254/16`.
    Net(IpAddr, u8),
    /// `*.example.com`, `192.168.*`, `example.com`: the whole name, `*` for any part of it.
    Name(String),
    /// `NO_PROXY`'s `example.com` and `.example.com`: the domain and what is under it.
    Domain(String),
}

impl Except {
    /// An entry of the system's list of exceptions.
    fn of_system(entry: &str) -> Option<Self> {
        let entry = entry.trim();
        let entry = entry.split_once("://").map_or(entry, |(_, host)| host);
        // `<local>` (Windows) means names without a dot, which never go through a proxy anyway.
        if entry.is_empty() || entry.starts_with('<') {
            return None;
        }
        Some(Self::net(entry).unwrap_or_else(|| Self::Name(bare(entry))))
    }

    /// An entry of `NO_PROXY`.
    fn of_environment(entry: &str) -> Option<Self> {
        let entry = entry.trim();
        match entry {
            "" => None,
            "*" => Some(Self::Name("*".into())),
            _ => Some(Self::net(entry).unwrap_or_else(|| Self::Domain(bare(entry.trim_start_matches("*.").trim_start_matches('.'))))),
        }
    }

    fn net(entry: &str) -> Option<Self> {
        let (address, bits) = match entry.split_once('/') {
            Some((address, bits)) => (address, Some(bits.parse::<u8>().ok()?)),
            None => (entry, None),
        };
        let ip = match address.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
            Ok(ip) => ip,
            // macOS shortens a network to the parts that count (`169.254/16`).
            Err(_) if bits.is_some() && address.split('.').count() < 4 => {
                let missing = 4 - address.split('.').count();
                format!("{address}{}", ".0".repeat(missing)).parse().ok()?
            }
            Err(_) => return None,
        };
        let most = if ip.is_ipv4() { 32 } else { 128 };
        let bits = bits.unwrap_or(most);
        (bits <= most).then_some(Self::Net(ip, bits))
    }

    fn covers(&self, host: &str) -> bool {
        match self {
            Self::Net(net, bits) => match (net, host.parse::<IpAddr>().map(|ip| ip.to_canonical())) {
                (IpAddr::V4(net), Ok(IpAddr::V4(ip))) => {
                    u32::from(*net).checked_shr(32 - u32::from(*bits)) == u32::from(ip).checked_shr(32 - u32::from(*bits))
                }
                (IpAddr::V6(net), Ok(IpAddr::V6(ip))) => {
                    u128::from(*net).checked_shr(128 - u32::from(*bits)) == u128::from(ip).checked_shr(128 - u32::from(*bits))
                }
                _ => false,
            },
            Self::Name(pattern) => wildcard(pattern, host),
            Self::Domain(domain) => host == domain || host.strip_suffix(domain.as_str()).is_some_and(|h| h.ends_with('.')),
        }
    }
}

/// Whether `text` is `pattern`, whose `*` stand for anything.
fn wildcard(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    true
}

/// The proxies the environment or the computer's settings name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    https: Option<Endpoint>,
    http: Option<Endpoint>,
    /// For anything: the system's SOCKS proxy, `ALL_PROXY`.
    all: Option<Endpoint>,
    except: Vec<Except>,
    /// The computer picks its proxy with a script (PAC), which is not run here.
    script: bool,
}

impl Found {
    /// `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY`, as reqwest reads them.
    fn in_environment(var: impl Fn(&str) -> Option<String>) -> Self {
        let first = |name: &str| var(name).or_else(|| var(&name.to_ascii_lowercase())).filter(|v| !v.trim().is_empty());
        let proxy = |name: &str| first(name).and_then(|v| Endpoint::parse(&v));
        Self {
            https: proxy("HTTPS_PROXY"),
            http: proxy("HTTP_PROXY"),
            all: proxy("ALL_PROXY"),
            except: first("NO_PROXY").iter().flat_map(|v| v.split(',')).filter_map(Except::of_environment).collect(),
            script: false,
        }
    }

    fn any(&self) -> bool {
        self.https.is_some() || self.http.is_some() || self.all.is_some()
    }

    /// The environment's proxies if it names one, else the computer's.
    fn over(self, system: impl FnOnce() -> Self) -> Self {
        if self.any() {
            return self;
        }
        let mut system = system();
        system.except.extend(self.except);
        system
    }

    fn keeps_off(&self, host: &str) -> bool {
        let host = bare(host);
        self.except.iter().any(|e| e.covers(&host))
    }

    fn for_web(&self, url: &Url) -> Option<Endpoint> {
        let host = url.host_str()?;
        if stays_local(host) || self.keeps_off(host) {
            return None;
        }
        let own = if url.scheme() == "https" { &self.https } else { &self.http };
        own.clone().or_else(|| self.all.clone())
    }

    /// For a mail server: a SOCKS proxy carries any connection, where some HTTP ones only take
    /// the web's ports.
    fn for_mail(&self) -> Option<&Endpoint> {
        let socks = self.all.as_ref().filter(|e| e.kind == Kind::Socks5);
        socks.or(self.https.as_ref()).or(self.all.as_ref()).or(self.http.as_ref())
    }
}

fn environment() -> Found {
    Found::in_environment(|name| std::env::var(name).ok())
}

/// What the computer is set to (with the environment first), read again every few seconds.
fn found() -> Found {
    static KEPT: Mutex<Option<(Instant, Found)>> = Mutex::new(None);
    environment().over(|| {
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, found)) = kept.as_ref() {
            if at.elapsed() < SYSTEM_KEPT {
                return found.clone();
            }
        }
        let found = system::read();
        *kept = Some((Instant::now(), found.clone()));
        found
    })
}

/// The computer's proxy, for the settings page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemProxy {
    None,
    /// Its address, `127.0.0.1:7890`.
    Address(String),
    /// Picked by a script (PAC), which Waft doesn't run.
    Script,
}

pub(crate) fn system_proxy() -> SystemProxy {
    let found = found();
    match found.for_mail() {
        Some(proxy) => SystemProxy::Address(proxy.address()),
        None if found.script => SystemProxy::Script,
        None => SystemProxy::None,
    }
}

/// Which way a mailbox's connections go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Via {
    /// As the choice for all mail says.
    #[default]
    General,
    /// Without a proxy, whatever that choice.
    Direct,
    /// Through the computer's proxy, whatever that choice.
    System,
}

impl Via {
    /// As `AppSettings::account_network` names it. An unknown name, or none, is no choice of
    /// its own.
    pub(crate) fn named(name: &str) -> Self {
        match name {
            "direct" => Self::Direct,
            "system" => Self::System,
            _ => Self::General,
        }
    }
}

/// The choices in use: for all mail, and the mailboxes' own by their id.
#[derive(Default, PartialEq)]
struct Chosen {
    general: NetworkProxy,
    accounts: BTreeMap<String, String>,
}

static CHOSEN: LazyLock<RwLock<Chosen>> = LazyLock::new(Default::default);
static CHANGES: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::Sender::new(0));

/// Uses the choices in `settings` for every connection from now on. Those waiting for new mail
/// are made again (`changes`).
pub(crate) fn apply(settings: &AppSettings) {
    let next = Chosen { general: settings.network_proxy.clone(), accounts: settings.account_network.clone() };
    {
        let mut current = CHOSEN.write().unwrap_or_else(|e| e.into_inner());
        if *current == next {
            return;
        }
        *current = next;
    }
    CHANGES.send_modify(|n| *n += 1);
}

fn choice() -> NetworkProxy {
    CHOSEN.read().unwrap_or_else(|e| e.into_inner()).general.clone()
}

/// The way the mailbox `account_id` is reached now.
pub(crate) fn via(account_id: &str) -> Via {
    let chosen = CHOSEN.read().unwrap_or_else(|e| e.into_inner());
    chosen.accounts.get(account_id).map_or(Via::General, |name| Via::named(name))
}

/// Told each time a choice changes.
pub(crate) fn changes() -> watch::Receiver<u64> {
    CHANGES.subscribe()
}

/// The proxy for a connection to a mail server under `choice`; `None` connects directly.
fn mail_route(choice: &NetworkProxy, via: Via, host: &str, found: impl FnOnce() -> Found) -> Result<Option<Endpoint>, String> {
    if stays_local(host) {
        return Ok(None);
    }
    let mode = match via {
        Via::General => choice.mode.as_str(),
        Via::Direct => "direct",
        Via::System => "system",
    };
    match mode {
        "manual" => Endpoint::manual(choice).map(Some),
        "system" => {
            let found = found();
            Ok(found.for_mail().filter(|_| !found.keeps_off(host)).cloned())
        }
        _ => Ok(None),
    }
}

/// The proxy for the mail server `host`, if a mailbox's connections go through one now.
pub(crate) fn for_mail(via: Via, host: &str) -> Result<Option<Endpoint>, String> {
    mail_route(&choice(), via, host, found)
}

/// A connection to a mailbox's server, through the proxy if there is one for it.
pub(crate) async fn connect(via: Via, host: &str, port: u16) -> std::io::Result<TcpStream> {
    open(&choice(), via, host, port).await
}

/// [`connect`] under another choice for all mail than the one in use, to try it.
pub(crate) async fn connect_with(choice: &NetworkProxy, host: &str, port: u16) -> std::io::Result<TcpStream> {
    open(choice, Via::General, host, port).await
}

async fn open(choice: &NetworkProxy, via: Via, host: &str, port: u16) -> std::io::Result<TcpStream> {
    match mail_route(choice, via, host, found).map_err(std::io::Error::other)? {
        None => TcpStream::connect((host, port)).await,
        Some(proxy) => proxy.connect(host, port).await.map_err(std::io::Error::other),
    }
}

/// What an HTTP client is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Traffic {
    /// Gmail, Microsoft Graph and signing in to them, for one mailbox.
    Mail(Via),
    /// Updates, translation, AI, looking up servers and icons.
    Web,
}

fn http_route(
    choice: &NetworkProxy,
    traffic: Traffic,
    url: &Url,
    environment: impl FnOnce() -> Found,
    found: impl FnOnce() -> Found,
) -> Option<Endpoint> {
    match traffic {
        Traffic::Mail(Via::Direct) => return None,
        Traffic::Mail(Via::System) => return found().for_web(url),
        Traffic::Mail(Via::General) | Traffic::Web => {}
    }
    if choice.mode == "manual" {
        let host = url.host_str()?;
        return Endpoint::manual(choice).ok().filter(|_| !stays_local(host));
    }
    if traffic != Traffic::Web && choice.mode != "system" {
        return environment().for_web(url);
    }
    found().for_web(url)
}

/// The proxy of an HTTP client, asked for each new connection.
pub(crate) fn of_client(traffic: Traffic) -> reqwest::Proxy {
    reqwest::Proxy::custom(move |url| http_route(&choice(), traffic, url, environment, found).and_then(|proxy| proxy.url()))
}

/// Whether a web request to `url` goes through the computer's proxy, not one typed in the
/// settings: a request that must not depend on it (an update, checked by its signature) may try
/// again without when it can't be reached.
pub(crate) fn may_go_around(url: &Url) -> bool {
    let choice = choice();
    choice.mode != "manual" && http_route(&choice, Traffic::Web, url, environment, found).is_some()
}

#[cfg(target_os = "macos")]
mod system {
    use super::{Endpoint, Except, Found, Kind};
    use system_configuration::core_foundation::array::CFArray;
    use system_configuration::core_foundation::base::{CFType, TCFType};
    use system_configuration::core_foundation::dictionary::CFDictionary;
    use system_configuration::core_foundation::number::CFNumber;
    use system_configuration::core_foundation::string::CFString;
    use system_configuration::dynamic_store::SCDynamicStoreBuilder;

    /// 系统设置 › 网络 › 代理, of the network in use.
    pub(super) fn read() -> Found {
        let Some(settings) = SCDynamicStoreBuilder::new("Waft").build().and_then(|store| store.get_proxies()) else {
            return Found::default();
        };
        Found {
            https: proxy(&settings, "HTTPS", Kind::Http),
            http: proxy(&settings, "HTTP", Kind::Http),
            all: proxy(&settings, "SOCKS", Kind::Socks5),
            except: exceptions(&settings),
            script: number(&settings, "ProxyAutoConfigEnable") == Some(1),
        }
    }

    type Settings = CFDictionary<CFString, CFType>;

    fn number(settings: &Settings, key: &str) -> Option<i32> {
        settings.find(CFString::new(key)).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i32())
    }

    fn proxy(settings: &Settings, name: &str, kind: Kind) -> Option<Endpoint> {
        if number(settings, &format!("{name}Enable")) != Some(1) {
            return None;
        }
        let host = settings.find(CFString::new(&format!("{name}Proxy")))?.downcast::<CFString>()?.to_string();
        let port = number(settings, &format!("{name}Port")).and_then(|p| u16::try_from(p).ok()).filter(|p| *p != 0);
        let port = port.unwrap_or(if kind == Kind::Socks5 { 1080 } else { 80 });
        let host = host.trim().to_owned();
        (!host.is_empty()).then_some(Endpoint { kind, host, port, auth: None })
    }

    fn exceptions(settings: &Settings) -> Vec<Except> {
        let Some(list) = settings.find(CFString::new("ExceptionsList")).and_then(|v| v.downcast::<CFArray>()) else {
            return Vec::new();
        };
        list.iter()
            // SAFETY: the items of the array are CF objects it keeps alive while it is read.
            .filter_map(|item| unsafe { CFType::wrap_under_get_rule((*item).cast()) }.downcast::<CFString>())
            .filter_map(|entry| Except::of_system(&entry.to_string()))
            .collect()
    }
}

#[cfg(windows)]
mod system {
    use super::Found;

    /// 设置 › 网络和 Internet › 代理.
    pub(super) fn read() -> Found {
        let path = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
        let Ok(settings) = windows_registry::CURRENT_USER.open(path) else { return Found::default() };
        let text = |name: &str| settings.get_string(name).unwrap_or_default();
        super::from_windows(
            settings.get_u32("ProxyEnable").unwrap_or(0) != 0,
            &text("ProxyServer"),
            &text("ProxyOverride"),
            &text("AutoConfigURL"),
        )
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    /// Linux desktops each keep their own; the environment's is the one there is everywhere.
    pub(super) fn read() -> super::Found {
        super::Found::default()
    }
}

/// Windows' proxy settings: one address for everything, or `http=…;https=…;socks=…`.
#[cfg(any(windows, test))]
fn from_windows(enabled: bool, server: &str, exceptions: &str, script: &str) -> Found {
    let mut found = Found { script: !script.trim().is_empty(), ..Found::default() };
    if !enabled {
        return found;
    }
    for entry in server.split(';').map(str::trim).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            None => found.all = Endpoint::parse(entry),
            Some((name, address)) => {
                // `https=` names the requests, not how the proxy is spoken to.
                let address = address.split_once("://").map_or(address, |(_, rest)| rest);
                match name.trim().to_ascii_lowercase().as_str() {
                    "http" => found.http = Endpoint::parse(address),
                    "https" => found.https = Endpoint::parse(address),
                    "socks" => found.all = Endpoint::parse(&format!("socks5://{address}")),
                    _ => {}
                }
            }
        }
    }
    found.except = exceptions.split(';').filter_map(Except::of_system).collect();
    found
}

#[cfg(test)]
mod tests;
