//! 网络代理 in Settings: what the computer is set to, reading what was typed, and trying a
//! choice before it is used. The connections themselves are `src-tauri/src/net_proxy.rs`.

use std::future::Future;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;

use crate::models::{Account, AuthMethod, NetworkProxy, Pop3Security, ProviderKind};
use crate::net_proxy::{self, SystemProxy};
use crate::{Core, Result};

/// How long one server may take to answer when a choice is tried.
const TRY: Duration = Duration::from_secs(15);
/// Servers asked at most.
const MOST: usize = 6;

/// Whether a mail server answered under the choice tried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyCheck {
    /// `imap.example.com`.
    pub host: String,
    /// How long it took to answer, or what went wrong.
    pub answered: std::result::Result<Duration, String>,
}

/// The computer's proxy, as mail connections would use it.
pub fn system_proxy() -> SystemProxy {
    net_proxy::system_proxy()
}

/// The proxy typed in the settings, cleaned up: an address pasted whole (`socks5://127.0.0.1:7890`,
/// `127.0.0.1:7890`) gives its kind and port too. `None` while it isn't an address and a port.
pub fn typed_proxy(kind: &str, host: &str, port: &str) -> Option<NetworkProxy> {
    let mut kind = if kind == "http" { "http" } else { "socks5" };
    let mut host = host.trim();
    if let Some((scheme, rest)) = host.split_once("://") {
        kind = match scheme.to_ascii_lowercase().as_str() {
            "socks" | "socks5" | "socks5h" => "socks5",
            "http" => "http",
            _ => return None,
        };
        host = rest;
    }
    let host = host.trim_end_matches('/');
    let mut port = port.trim();
    // `[::1]:7890`, `[::1]`, `127.0.0.1:7890`; `::1` is an address of its own.
    let host = if let Some((address, rest)) = host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        port = rest.strip_prefix(':').unwrap_or(port);
        address
    } else {
        match host.split_once(':') {
            Some((name, typed)) if !typed.contains(':') => {
                port = typed;
                name
            }
            _ => host,
        }
    };
    let written = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:%".contains(c));
    let port = port.parse::<u16>().ok().filter(|p| *p != 0)?;
    written.then(|| NetworkProxy { mode: "manual".into(), kind: kind.into(), host: host.to_owned(), port })
}

/// What a server says first once it is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum First {
    /// TLS starts at once.
    Tls,
    /// The server greets before TLS (STARTTLS).
    Greeting,
}

/// Where an account's mail comes from.
fn incoming(account: &Account) -> Option<(String, u16, First)> {
    let config = &account.server_config;
    let of = |tls: bool| if tls { First::Tls } else { First::Greeting };
    let (host, port, first) = match (&account.provider, &account.auth_method) {
        (ProviderKind::Demo, _) => return None,
        (ProviderKind::Gmail, AuthMethod::Oauth) => ("gmail.googleapis.com", 443, First::Tls),
        (ProviderKind::Outlook, AuthMethod::Oauth) => ("graph.microsoft.com", 443, First::Tls),
        _ => match &config.pop3 {
            Some(pop3) => (pop3.host.trim(), pop3.port, of(pop3.security == Pop3Security::Tls)),
            None => (config.imap_host.trim(), config.imap_port, of(config.imap_tls)),
        },
    };
    (!host.is_empty()).then(|| (host.to_owned(), port, first))
}

/// Reaches the server itself, not just the proxy: some proxies say yes before they have tried.
async fn reach(choice: &NetworkProxy, host: &str, port: u16, first: First) -> std::result::Result<(), String> {
    let mut tcp = net_proxy::connect_with(choice, host, port).await.map_err(|e| e.to_string())?;
    let silent = |_: std::io::Error| "服务器没有回应".to_string();
    match first {
        First::Greeting => tcp.read_u8().await.map(|_| ()).map_err(silent),
        First::Tls => {
            let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| "服务器地址无效".to_string())?;
            match crate::mail::tls::connector()?.connect(name, tcp).await {
                Ok(_) => Ok(()),
                // It answered; the mail code has another way to talk to such a server.
                Err(e) if crate::mail::tls::needs_platform_tls(&e) => Ok(()),
                Err(e) if e.get_ref().is_some_and(|e| e.is::<rustls::Error>()) => Err(format!("TLS 验证失败: {e}")),
                Err(e) => Err(silent(e)),
            }
        }
    }
}

impl Core {
    /// Asks every mailbox's incoming server (one each, six at most) for an answer under
    /// `choice`, without using it for anything else. A mailbox with a choice of its own is not
    /// asked: this one isn't about it. Empty without a mailbox to ask.
    pub fn try_proxy(&self, choice: NetworkProxy) -> impl Future<Output = Result<Vec<ProxyCheck>>> + Send + 'static {
        let mut servers: Vec<(String, u16, First)> = Vec::new();
        let own = self.settings().map(|s| s.account_network).unwrap_or_default();
        for server in self.list_accounts().unwrap_or_default().iter().filter(|a| !own.contains_key(&a.id)).filter_map(incoming) {
            if servers.len() < MOST && !servers.iter().any(|s| s.0.eq_ignore_ascii_case(&server.0)) {
                servers.push(server);
            }
        }
        let task = tauri::async_runtime::spawn(async move {
            let tries = servers.into_iter().map(|(host, port, first)| {
                let choice = choice.clone();
                async move {
                    let started = Instant::now();
                    let answered = match tokio::time::timeout(TRY, reach(&choice, &host, port, first)).await {
                        Ok(Ok(())) => Ok(started.elapsed()),
                        Ok(Err(e)) => Err(e),
                        Err(_) => Err("服务器没有回应".to_string()),
                    };
                    ProxyCheck { host, answered }
                }
            });
            futures::future::join_all(tries).await
        });
        async move { task.await.map_err(|e| crate::Error::from(e.to_string())) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_address_is_read_however_it_was_pasted() {
        let proxy = |kind: &str, host: &str, port: u16| {
            Some(NetworkProxy { mode: "manual".into(), kind: kind.into(), host: host.into(), port })
        };
        assert_eq!(typed_proxy("socks5", " 127.0.0.1 ", " 7891 "), proxy("socks5", "127.0.0.1", 7891));
        assert_eq!(typed_proxy("http", "proxy.example.test", "8080"), proxy("http", "proxy.example.test", 8080));
        assert_eq!(typed_proxy("http", "127.0.0.1:7890", ""), proxy("http", "127.0.0.1", 7890));
        assert_eq!(typed_proxy("http", "socks5://127.0.0.1:7891/", "1"), proxy("socks5", "127.0.0.1", 7891));
        assert_eq!(typed_proxy("socks5", "http://127.0.0.1", "7890"), proxy("http", "127.0.0.1", 7890));
        assert_eq!(typed_proxy("socks5", "::1", "7890"), proxy("socks5", "::1", 7890));
        assert_eq!(typed_proxy("socks5", "[::1]:7890", ""), proxy("socks5", "::1", 7890));
        for (host, port) in [("", "7890"), ("127.0.0.1", ""), ("127.0.0.1", "0"), ("127.0.0.1", "70000"), ("127.0.0.1", "80a"), ("my proxy", "1"), ("代理", "1"), ("https://p.test:1", ""), ("a@b", "1")] {
            assert_eq!(typed_proxy("socks5", host, port), None, "{host:?} {port:?}");
        }
    }
}
