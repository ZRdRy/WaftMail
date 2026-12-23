//! Long-lived HTTP clients.
//!
//! A `reqwest::Client` owns a connection pool. Building one per call threw that pool away, so
//! every mailbox page, every queued action and every translation batch paid for a new TCP
//! and TLS handshake. The clients here live as long as the app and keep their connections.
//!
//! Each caller still sets its own time limit on the request, exactly as long as before.
//! Sending mail and refreshing sign-in tokens keep using a client of their own: a request
//! that fails on a connection the server had already closed must never look like a send or
//! a token exchange whose outcome is unknown.
//!
//! Each client asks `net_proxy` which proxy a new connection goes through, so a change in the
//! settings, or of the computer's proxy, needs no restart.

use crate::net_proxy::{self, Traffic, Via};
use reqwest::{redirect::Policy, Client, ClientBuilder};
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;

/// Servers close idle connections on their own schedule; let go of ours well before that.
const IDLE: Duration = Duration::from_secs(30);

fn pooled(traffic: Traffic) -> ClientBuilder {
    Client::builder().pool_idle_timeout(IDLE).proxy(net_proxy::of_client(traffic))
}

/// Gmail only compresses for clients whose User-Agent contains "gzip".
pub(crate) fn mail_api_builder(via: Via) -> ClientBuilder {
    pooled(Traffic::Mail(via)).user_agent("Waft (gzip)")
}

/// A client for one send or one sign-in: never a connection kept from before.
pub(crate) fn one_mail_request(via: Via, timeout: Option<Duration>) -> Result<Client, String> {
    let builder = Client::builder().proxy(net_proxy::of_client(Traffic::Mail(via)));
    match timeout {
        Some(limit) => builder.timeout(limit),
        None => builder,
    }
    .build()
    .map_err(|e| e.to_string())
}

fn shared(client: &'static LazyLock<Result<Client, String>>) -> Result<&'static Client, String> {
    client.as_ref().map_err(Clone::clone)
}

/// A client for each way a mailbox is reached. The connections one keeps were made that way, so
/// they are never lent to a mailbox that goes another.
type PerVia = [OnceLock<Result<Client, String>>; 3];

fn shared_by_way(
    clients: &'static PerVia,
    via: Via,
    builder: impl FnOnce(Via) -> ClientBuilder,
) -> Result<&'static Client, String> {
    clients[via as usize].get_or_init(|| builder(via).build().map_err(|e| e.to_string())).as_ref().map_err(Clone::clone)
}

/// Gmail and Outlook: reading the mailbox, applying actions, downloading attachments.
pub(crate) fn mail_api(via: Via) -> Result<&'static Client, String> {
    static CLIENTS: PerVia = [const { OnceLock::new() }; 3];
    shared_by_way(&CLIENTS, via, mail_api_builder)
}

/// Gmail's and Outlook's original of a letter, which must come from the address asked.
pub(crate) fn mail_original(via: Via) -> Result<&'static Client, String> {
    static CLIENTS: PerVia = [const { OnceLock::new() }; 3];
    shared_by_way(&CLIENTS, via, |via| pooled(Traffic::Mail(via)).redirect(Policy::none()))
}

/// Services that may redirect (translation).
pub(crate) fn following() -> Result<&'static Client, String> {
    static CLIENT: LazyLock<Result<Client, String>> =
        LazyLock::new(|| pooled(Traffic::Web).build().map_err(|e| e.to_string()));
    shared(&CLIENT)
}

/// `following` without any proxy, for a request that may go around the computer's when that
/// one can't be reached (`net_proxy::may_go_around`).
pub(crate) fn following_around_proxy() -> Result<Client, String> {
    Client::builder().no_proxy().build().map_err(|e| e.to_string())
}

/// Services whose answer must come from the address asked (AI endpoint, DNS over HTTPS).
pub(crate) fn direct() -> Result<&'static Client, String> {
    static CLIENT: LazyLock<Result<Client, String>> = LazyLock::new(|| {
        pooled(Traffic::Web)
            .redirect(Policy::none())
            .build()
            .map_err(|e| e.to_string())
    });
    shared(&CLIENT)
}

/// Loopback model traffic stays on this computer even when a system proxy is configured.
pub(crate) fn model(endpoint: &str) -> Result<&'static Client, String> {
    if !crate::credentials::local_ai(endpoint) {
        return direct();
    }
    static LOCAL: LazyLock<Result<Client, String>> = LazyLock::new(|| {
        Client::builder()
            .pool_idle_timeout(IDLE)
            .no_proxy()
            .redirect(Policy::none())
            .build()
            .map_err(|e| e.to_string())
    });
    shared(&LOCAL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Answers every request on a connection, keeping it open, and counts connections.
    async fn keep_alive_server(
        gzip: bool,
    ) -> (String, Arc<AtomicUsize>, Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let (count, seen) = (connections.clone(), requests.clone());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                let seen = seen.clone();
                tokio::spawn(async move {
                    let mut pending = Vec::new();
                    let mut buf = [0; 2048];
                    loop {
                        while !pending.windows(4).any(|w| w == b"\r\n\r\n") {
                            match socket.read(&mut buf).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => pending.extend_from_slice(&buf[..n]),
                            }
                        }
                        let end = pending.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                        let head = String::from_utf8_lossy(&pending[..end]).to_lowercase();
                        pending.drain(..end);
                        let accepts_gzip = head.contains("accept-encoding") && head.contains("gzip");
                        seen.lock().unwrap().push(head);
                        let json = br#"{"value":"synthetic body, synthetic body, synthetic body"}"#;
                        let (body, encoding) = if gzip && accepts_gzip {
                            let mut enc = flate2::write::GzEncoder::new(
                                Vec::new(),
                                flate2::Compression::default(),
                            );
                            enc.write_all(json).unwrap();
                            (enc.finish().unwrap(), "Content-Encoding: gzip\r\n")
                        } else {
                            (json.to_vec(), "")
                        };
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{encoding}Content-Length: {}\r\n\r\n",
                            body.len()
                        );
                        if socket.write_all(head.as_bytes()).await.is_err()
                            || socket.write_all(&body).await.is_err()
                        {
                            return;
                        }
                    }
                });
            }
        });
        (base, connections, requests)
    }

    #[tokio::test]
    async fn one_client_reuses_its_connection_where_a_client_per_call_reconnects() {
        let (base, connections, _) = keep_alive_server(false).await;
        let kept = mail_api_builder(Via::General).build().unwrap();
        for _ in 0..5 {
            let text = kept
                .get(format!("{base}/me/messages"))
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap();
            assert!(text.contains("synthetic body"));
        }
        assert_eq!(connections.load(Ordering::SeqCst), 1);

        // What every call site did before: a new client, hence a new connection, each time.
        for _ in 0..5 {
            Client::new()
                .get(format!("{base}/me/messages"))
                .timeout(Duration::from_secs(5))
                .send()
                .await
                .unwrap();
        }
        assert_eq!(connections.load(Ordering::SeqCst), 6);
    }

    #[tokio::test]
    async fn compressed_answers_arrive_as_the_same_json() {
        let (base, _, requests) = keep_alive_server(true).await;
        let client = mail_api_builder(Via::General).build().unwrap();
        let data: serde_json::Value = client
            .get(format!("{base}/me/messages"))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(data["value"], "synthetic body, synthetic body, synthetic body");
        let head = requests.lock().unwrap()[0].clone();
        assert!(head.contains("accept-encoding") && head.contains("gzip"));
        assert!(head.contains("user-agent: waft (gzip)"));
    }

    #[tokio::test]
    async fn the_direct_client_does_not_follow_a_redirect() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 2048];
                let _ = socket.read(&mut buf).await;
                let _ = socket
                    .write_all(b"HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
            }
        });
        let resp = direct()
            .unwrap()
            .get(format!("{base}/start"))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 302);
    }
}
