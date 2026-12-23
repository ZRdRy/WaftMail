//! Hears about new mail the moment it arrives.
//!
//! Background sync looks at each mailbox once a minute, so a new message used to wait up to
//! a minute before it showed. IMAP servers can instead tell a waiting client that the inbox
//! grew (IDLE, RFC 2177). A watcher keeps one extra connection per account open for that and
//! does nothing with the mailbox itself: when the inbox grows it asks for the ordinary sync
//! to run now instead of at the next minute. What gets stored, and how, is unchanged; a
//! server without IDLE, or a watcher that cannot connect, leaves the account on the
//! one-minute schedule exactly as before.

use super::imap::{self, ImapSession};
use crate::credentials::load_secret;
use crate::db::Database;
use crate::models::{AuthMethod, ProviderKind};
use async_imap::extensions::idle::IdleResponse;
use async_imap::types::Capability;
use imap_proto::{MailboxDatum, Response};
use std::time::{Duration, Instant};

/// Servers may drop a connection that idles too long, and routers forget quiet connections
/// sooner than that. Ending the wait and starting it again every few minutes keeps both
/// awake and shows promptly when the connection has died.
const RENEW: Duration = Duration::from_secs(4 * 60);
const STEP: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WatchEnd {
    /// The server does not offer IDLE; the account stays on the one-minute schedule.
    Unsupported,
    /// The connection ended or stopped answering. The caller may connect again later.
    Lost(String),
}

/// Waits on `session` for the inbox to grow and calls `new_mail` each time it does, until
/// the connection is lost. Read flags, deletions and anything else the server reports are
/// left to the regular sync.
pub(crate) async fn watch_inbox(
    mut session: ImapSession,
    renew: Duration,
    mut new_mail: impl FnMut(),
) -> WatchEnd {
    let lost = |step: &str, detail: String| WatchEnd::Lost(format!("{step}: {detail}"));
    let idle_offered = match tokio::time::timeout(STEP, session.capabilities()).await {
        Ok(Ok(capabilities)) => capabilities
            .iter()
            .any(|c| matches!(c, Capability::Atom(name) if name.eq_ignore_ascii_case("IDLE"))),
        Ok(Err(e)) => return lost("capabilities", e.to_string()),
        Err(_) => return lost("capabilities", "timed out".into()),
    };
    if !idle_offered {
        imap::close(Some(session)).await;
        return WatchEnd::Unsupported;
    }

    // Read-only: watching must not clear the server's "recent" marks or change anything.
    let mut count = match tokio::time::timeout(STEP, session.examine("INBOX")).await {
        Ok(Ok(mailbox)) => mailbox.exists,
        Ok(Err(e)) => return lost("open inbox", e.to_string()),
        Err(_) => return lost("open inbox", "timed out".into()),
    };

    let mut waited_before = false;
    loop {
        let mut idle = session.idle();
        match tokio::time::timeout(STEP, idle.init()).await {
            Ok(Ok(())) => {}
            // A server that lists IDLE but turns the very first one down will turn down the
            // next one too. Stop here instead of logging in again and again to ask.
            Ok(Err(_)) if !waited_before => return WatchEnd::Unsupported,
            Ok(Err(e)) => return lost("start waiting", e.to_string()),
            Err(_) => return lost("start waiting", "timed out".into()),
        }
        waited_before = true;
        let started = Instant::now();
        while let Some(remaining) = renew.checked_sub(started.elapsed()).filter(|d| !d.is_zero()) {
            let heard = {
                // The interrupt handle has to stay alive for as long as the wait runs.
                let (wait, _interrupt) = idle.wait_with_timeout(remaining);
                wait.await
            };
            match heard {
                Ok(IdleResponse::NewData(data)) => match data.parsed() {
                    Response::MailboxData(MailboxDatum::Exists(now)) => {
                        if *now > count {
                            new_mail();
                        }
                        count = *now;
                    }
                    Response::Expunge(_) => count = count.saturating_sub(1),
                    _ => {}
                },
                // Time to renew, or the connection ended; ending the wait tells which.
                Ok(IdleResponse::Timeout) | Ok(IdleResponse::ManualInterrupt) => break,
                Err(e) => return lost("waiting", e.to_string()),
            }
        }
        session = match tokio::time::timeout(STEP, idle.done()).await {
            Ok(Ok(session)) => session,
            Ok(Err(e)) => return lost("end waiting", e.to_string()),
            Err(_) => return lost("end waiting", "timed out".into()),
        };
        // Mail that arrived between two waits is not announced; the fresh count shows it.
        match tokio::time::timeout(STEP, session.examine("INBOX")).await {
            Ok(Ok(mailbox)) => {
                if mailbox.exists > count {
                    new_mail();
                }
                count = mailbox.exists;
            }
            Ok(Err(e)) => return lost("reopen inbox", e.to_string()),
            Err(_) => return lost("reopen inbox", "timed out".into()),
        }
    }
}

/// How long to wait before connecting again after a watch that lasted `lived`, given how
/// many short-lived watches came before it. A connection that held for a while was healthy,
/// so the next attempt comes soon; one that keeps dropping is retried ever more slowly, so
/// an unreliable server never sees more logins than the one-minute sync already makes.
pub(crate) fn reconnect_delay(lived: Duration, short_lived_before: u32) -> (Duration, u32) {
    if lived >= Duration::from_secs(600) {
        return (Duration::from_secs(5), 0);
    }
    let attempt = short_lived_before.saturating_add(1);
    let delay = Duration::from_secs(60) * (1 << attempt.min(3).saturating_sub(1));
    (delay.min(Duration::from_secs(300)), attempt)
}

/// Keeps a watcher running for one account for as long as its sync worker lives. Returns
/// only when watching cannot work for this account (no IDLE, not a password IMAP account,
/// or the server refused the saved password; the sync notices that itself and asks for a
/// new one, so the watcher never tries a refused password again).
pub(crate) async fn watch_account(db: &Database, account_id: &str, wake: &tokio::sync::Notify) {
    let mut short_lived = 0;
    loop {
        let Ok(Some(account)) = db.get_account(account_id) else { return };
        let api_account = matches!(
            (&account.provider, &account.auth_method),
            (ProviderKind::Gmail, AuthMethod::Oauth) | (ProviderKind::Outlook, AuthMethod::Oauth)
        );
        if account.provider == ProviderKind::Demo
            || api_account
            || account.server_config.pop3.is_some()
            || account.auth_method != AuthMethod::Password
            || account.needs_reauth
        {
            return;
        }
        let Some(password) = load_secret(account_id).ok().and_then(|secret| secret.password) else {
            return;
        };
        let started = Instant::now();
        let mut proxy_changes = crate::net_proxy::changes();
        let via = crate::net_proxy::via(account_id);
        let connection = async {
            let end = match imap::connect_imap(via, &account.server_config, &account.email, &password, false).await {
                Ok(session) => watch_inbox(session, RENEW, || wake.notify_one()).await,
                Err(e) if imap::login_rejected(&e) => return false,
                Err(e) => WatchEnd::Lost(e),
            };
            match end {
                WatchEnd::Unsupported => false,
                WatchEnd::Lost(reason) => {
                    tracing::debug!("new-mail watcher for {account_id} stopped: {reason}");
                    let (delay, count) = reconnect_delay(started.elapsed(), short_lived);
                    short_lived = count;
                    tokio::time::sleep(delay).await;
                    true
                }
            }
        };
        let again = tokio::select! {
            again = connection => again,
            // Another proxy, or none: connect again that way now, and look at the mailbox too.
            _ = proxy_changes.changed() => {
                wake.notify_one();
                true
            }
        };
        if !again {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// What the scripted server does once the client is waiting.
    #[derive(Clone, Copy)]
    enum During {
        /// Send these lines, a moment apart, then hang up.
        Announce(&'static [&'static str]),
        /// Say nothing; the client has to renew on its own.
        Silence,
        /// Refuse to wait at all, although IDLE was listed.
        Refuse,
    }

    /// A scripted IMAP server on an in-memory connection. `inbox` gives the message count
    /// reported each time the inbox is opened. Returns the client side and, once the
    /// connection ends, the commands the server received.
    fn server(
        idle: bool,
        inbox: &'static [u32],
        during: During,
    ) -> (imap::BoxedStream, tokio::task::JoinHandle<Vec<String>>) {
        let (client, wire) = tokio::io::duplex(64 * 1024);
        let task = tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(wire);
            let mut lines = BufReader::new(read).lines();
            let mut commands = Vec::new();
            let mut opened = 0;
            let mut waiting_tag = None;
            while let Ok(Some(line)) = lines.next_line().await {
                if line == "DONE" {
                    commands.push(line);
                    let tag: String = waiting_tag.take().expect("DONE without IDLE");
                    write.write_all(format!("{tag} OK IDLE terminated\r\n").as_bytes()).await.unwrap();
                    continue;
                }
                let (tag, cmd) = line.split_once(' ').unwrap();
                commands.push(cmd.to_owned());
                let mut reply = String::new();
                if cmd == "CAPABILITY" {
                    reply.push_str(if idle {
                        "* CAPABILITY IMAP4rev1 IDLE UIDPLUS\r\n"
                    } else {
                        "* CAPABILITY IMAP4rev1 UIDPLUS\r\n"
                    });
                } else if cmd.starts_with("EXAMINE ") {
                    let count = inbox[opened.min(inbox.len() - 1)];
                    opened += 1;
                    reply.push_str(&format!("* {count} EXISTS\r\n* OK [UIDVALIDITY 10] epoch\r\n* OK [UIDNEXT 99] next\r\n"));
                } else if cmd == "IDLE" && matches!(during, During::Refuse) {
                    write.write_all(format!("{tag} BAD IDLE is not available\r\n").as_bytes()).await.unwrap();
                    continue;
                } else if cmd == "IDLE" {
                    waiting_tag = Some(tag.to_owned());
                    write.write_all(b"+ idling\r\n").await.unwrap();
                    if let During::Announce(lines) = during {
                        for line in lines {
                            tokio::time::sleep(Duration::from_millis(15)).await;
                            write.write_all(format!("{line}\r\n").as_bytes()).await.unwrap();
                        }
                        tokio::time::sleep(Duration::from_millis(15)).await;
                        break;
                    }
                    continue;
                } else if cmd == "LOGOUT" {
                    reply.push_str("* BYE bye\r\n");
                }
                reply += &format!("{tag} OK done\r\n");
                write.write_all(reply.as_bytes()).await.unwrap();
                if cmd == "LOGOUT" {
                    break;
                }
            }
            commands
        });
        (Box::new(client), task)
    }

    async fn login(stream: imap::BoxedStream) -> ImapSession {
        async_imap::Client::new(stream)
            .login("reader", "fixture")
            .await
            .map_err(|(err, _)| err)
            .unwrap()
    }

    #[tokio::test]
    async fn only_a_growing_inbox_asks_for_a_sync() {
        // Three messages to begin with. A fourth arrives; a flag changes; one is deleted and
        // the server restates the count; another arrives; the server repeats itself.
        let (stream, served) = server(
            true,
            &[3],
            During::Announce(&[
                "* 4 EXISTS",
                "* 1 RECENT",
                "* 4 FETCH (FLAGS (\\Seen))",
                "* 2 EXPUNGE",
                "* 3 EXISTS",
                "* OK Still here",
                "* 4 EXISTS",
                "* 4 EXISTS",
            ]),
        );
        let woken = AtomicUsize::new(0);
        let end = watch_inbox(login(stream).await, Duration::from_secs(30), || {
            woken.fetch_add(1, Ordering::SeqCst);
        })
        .await;
        assert_eq!(woken.load(Ordering::SeqCst), 2);
        assert!(matches!(end, WatchEnd::Lost(_)), "{end:?}");
        let commands = served.await.unwrap();
        // The watcher opens the inbox read-only and changes nothing on the server.
        assert_eq!(commands[..4], ["LOGIN \"reader\" \"fixture\"", "CAPABILITY", "EXAMINE \"INBOX\"", "IDLE"]);
        assert!(!commands.iter().any(|c| c.starts_with("SELECT") || c.contains("STORE") || c.contains("FETCH")));
    }

    #[tokio::test]
    async fn a_server_without_idle_is_left_to_the_minute_schedule() {
        let (stream, served) = server(false, &[3], During::Silence);
        let woken = AtomicUsize::new(0);
        let end = watch_inbox(login(stream).await, Duration::from_secs(30), || {
            woken.fetch_add(1, Ordering::SeqCst);
        })
        .await;
        assert_eq!(end, WatchEnd::Unsupported);
        assert_eq!(woken.load(Ordering::SeqCst), 0);
        let commands = served.await.unwrap();
        assert_eq!(commands[1..], ["CAPABILITY", "LOGOUT"]);
    }

    #[tokio::test]
    async fn a_server_that_lists_idle_but_refuses_it_is_not_asked_again() {
        let (stream, served) = server(true, &[3], During::Refuse);
        let woken = AtomicUsize::new(0);
        let end = watch_inbox(login(stream).await, Duration::from_secs(30), || {
            woken.fetch_add(1, Ordering::SeqCst);
        })
        .await;
        assert_eq!(end, WatchEnd::Unsupported);
        assert_eq!(woken.load(Ordering::SeqCst), 0);
        let commands = served.await.unwrap();
        assert_eq!(commands.iter().filter(|c| *c == "IDLE").count(), 1);
    }

    #[tokio::test]
    async fn a_quiet_wait_is_renewed_and_mail_that_arrived_in_between_is_noticed() {
        // The inbox holds 3 messages, still 3 at the first renewal, then 5 at the second.
        let (stream, served) = server(true, &[3, 3, 5, 5], During::Silence);
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = woken.clone();
        let watching = tokio::spawn(async move {
            watch_inbox(login(stream).await, Duration::from_millis(60), move || {
                counter.fetch_add(1, Ordering::SeqCst);
            })
            .await
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while woken.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("mail that arrived between two waits went unnoticed");
        tokio::time::sleep(Duration::from_millis(200)).await;
        // Dropping the watcher closes its connection, which is how a removed account stops it.
        watching.abort();
        let commands = served.await.unwrap();
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        let cycle = ["IDLE", "DONE", "EXAMINE \"INBOX\""];
        assert_eq!(commands[3..6], cycle);
        assert_eq!(commands[6..9], cycle);
        assert!(commands.iter().filter(|c| *c == "IDLE").count() >= 3);
    }

    #[test]
    fn an_unreliable_connection_is_retried_no_more_often_than_the_minute_sync() {
        let short = Duration::from_secs(20);
        let (first, n) = reconnect_delay(short, 0);
        let (second, n) = reconnect_delay(short, n);
        let (third, n) = reconnect_delay(short, n);
        let (fourth, n) = reconnect_delay(short, n);
        assert_eq!(
            [first, second, third, fourth].map(|d| d.as_secs()),
            [60, 120, 240, 240]
        );
        assert!(n >= 4);
        // A connection that held for ten minutes was healthy: reconnect soon, start over.
        assert_eq!(reconnect_delay(Duration::from_secs(601), n), (Duration::from_secs(5), 0));
    }
}
