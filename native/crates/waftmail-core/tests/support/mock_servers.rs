//! Loopback mail servers for the end-to-end test: IMAP (with IDLE, MOVE, APPEND and folder
//! changes), SMTP and POP3, all over TLS with a certificate made for the test, all keeping
//! what they were sent so the test can check it. They speak just enough of each protocol
//! for the desktop app's mail code, and listen on 127.0.0.1 only.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::rustls;
use tokio_rustls::TlsAcceptor;

/// A certificate authority made for one test run, and a server certificate for 127.0.0.1 and
/// the names a loopback proxy gives the servers (tests/network_proxy.rs).
pub struct TestTls {
    pub ca_pem: String,
    acceptor: TlsAcceptor,
    issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
}

impl TestTls {
    /// The run's authority, which the mail code trusts (`SSL_CERT_FILE`; on a hosted Windows
    /// runner, the machine's root store).
    pub fn new() -> Self {
        let tls = Self::untrusted();
        #[cfg(windows)]
        trust_on_a_hosted_windows_runner(&tls.ca_pem);
        tls
    }

    /// Another authority, which nothing trusts unless the test hands it over.
    pub fn untrusted() -> Self {
        use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
        let ca_key = KeyPair::generate().unwrap();
        let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.distinguished_name.push(DnType::CommonName, "Waft loopback test CA");
        ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
        let ca_cert = ca.self_signed(&ca_key).unwrap();
        let issuer = Issuer::new(ca, ca_key);
        let acceptor = acceptor_for(&issuer, &["127.0.0.1", "imap.mail.test", "pop.mail.test", "smtp.mail.test"]);
        Self { ca_pem: ca_cert.pem(), acceptor, issuer }
    }

    /// A TLS acceptor whose certificate, from this run's authority, names `names` (for a
    /// stand-in reached through a loopback proxy under a public name).
    pub fn acceptor_for(&self, names: &[&str]) -> TlsAcceptor {
        acceptor_for(&self.issuer, names)
    }
}

/// On Windows the mail code verifies certificates through Windows, as the desktop does
/// (`mail/tls.rs`, rustls-platform-verifier), which reads no `SSL_CERT_FILE`. On a GitHub-hosted
/// Windows runner, and only when the workflow asks for it (`WAFT_TRUST_TEST_CA=machine-root`,
/// .github/workflows/native.yml), this run's authority is added to the virtual machine's root
/// store, as the desktop's CI does for its own TLS test (.github/scripts/test-windows-mail-tls.ps1).
/// Nowhere else: a developer's computer is never changed.
#[cfg(windows)]
fn trust_on_a_hosted_windows_runner(ca_pem: &str) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("WAFT_TRUST_TEST_CA") != "machine-root" || var("GITHUB_ACTIONS") != "true" || var("RUNNER_ENVIRONMENT") != "github-hosted" {
        return;
    }
    static RUN: AtomicUsize = AtomicUsize::new(0);
    let file = std::env::temp_dir().join(format!("waft-test-ca-{}-{}.pem", std::process::id(), RUN.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&file, ca_pem).unwrap();
    // The machine's store: the current user's can ask for consent in a dialog.
    let status = std::process::Command::new("certutil")
        .args(["-addstore", "-f", "Root"])
        .arg(&file)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("certutil");
    let _ = std::fs::remove_file(&file);
    assert!(status.success(), "certutil -addstore Root failed: {status}");
}

fn acceptor_for(issuer: &rcgen::Issuer<'static, rcgen::KeyPair>, names: &[&str]) -> TlsAcceptor {
    use rcgen::{CertificateParams, DnType, ExtendedKeyUsagePurpose, KeyPair};
    let server_key = KeyPair::generate().unwrap();
    let mut server = CertificateParams::new(names.iter().map(|n| n.to_string()).collect::<Vec<_>>()).unwrap();
    server.distinguished_name.push(DnType::CommonName, names[0]);
    server.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let server_cert = server.signed_by(&server_key, issuer).unwrap();

    #[allow(deprecated)] // As in the desktop's mail/tls.rs.
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![server_cert.der().clone()],
            rustls::pki_types::PrivateKeyDer::Pkcs8(server_key.serialize_der().into()),
        )
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// Accepts TLS connections on 127.0.0.1 and hands each to `serve`.
async fn listen<F, Fut>(tls: &TestTls, serve: F) -> SocketAddr
where
    F: Fn(Box<dyn Stream>) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acceptor = tls.acceptor.clone();
    let serve = Arc::new(serve);
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let (acceptor, serve) = (acceptor.clone(), serve.clone());
            tokio::spawn(async move {
                if let Some(stream) = serve_one(acceptor, tcp).await {
                    serve(stream).await;
                }
            });
        }
    });
    addr
}

async fn serve_one(acceptor: TlsAcceptor, tcp: tokio::net::TcpStream) -> Option<Box<dyn Stream>> {
    let tls = tokio::time::timeout(std::time::Duration::from_secs(10), acceptor.accept(tcp)).await.ok()?.ok()?;
    Some(Box::new(tls))
}

// IMAP

#[derive(Clone, Debug)]
pub struct ImapMessage {
    pub uid: u32,
    pub flags: BTreeSet<String>,
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct ImapFolder {
    pub name: String,
    pub special_use: &'static str,
    pub uid_validity: u32,
    pub uid_next: u32,
    pub messages: Vec<ImapMessage>,
}

impl ImapFolder {
    pub fn new(name: &str, special_use: &'static str, uid_validity: u32) -> Self {
        Self { name: name.into(), special_use, uid_validity, uid_next: 1, messages: Vec::new() }
    }

    pub fn add(&mut self, raw: Vec<u8>, flags: &[&str]) -> u32 {
        let uid = self.uid_next;
        self.uid_next += 1;
        self.messages.push(ImapMessage { uid, flags: flags.iter().map(|f| f.to_string()).collect(), raw });
        uid
    }
}

#[derive(Default)]
pub struct ImapState {
    pub folders: Vec<ImapFolder>,
    /// Every command, without its tag, in the order received (passwords included: they are
    /// made up for the test).
    pub log: Vec<String>,
    /// Tagged UID FETCH replies fully flushed by the test server.
    pub fetch_replies: usize,
    /// The next APPEND is stored but the connection drops before its confirmation.
    pub lose_next_append_reply: bool,
    /// Hold the next draft acknowledgement while the editor saves a newer revision.
    pub hold_draft_reply: Option<tokio::sync::oneshot::Receiver<()>>,
    pub draft_appends: Vec<std::time::Instant>,
    /// Simulate providers that stamp delivery metadata on uploaded drafts.
    pub stamp_drafts: bool,
    /// The next UID MOVE is carried out but the connection drops before its confirmation.
    pub lose_next_move_reply: bool,
    /// Pause the first UID FETCH in Archive after a MOVE has populated it.
    pub archive_fetch: Option<(usize, std::sync::mpsc::Sender<()>, tokio::sync::oneshot::Receiver<()>)>,
    pub projects_fetch: Option<(usize, std::sync::mpsc::Sender<()>, tokio::sync::oneshot::Receiver<()>)>,
    /// UID STORE is refused (`NO`) while set, changing nothing.
    pub refuse_store: bool,
    /// The password LOGIN takes from now on, in place of the one the server started with (a
    /// password changed at the provider). Sessions already signed in stay so.
    pub password: Option<String>,
}

impl ImapState {
    pub fn folder(&self, name: &str) -> Option<&ImapFolder> {
        self.folders.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    pub fn folder_mut(&mut self, name: &str) -> Option<&mut ImapFolder> {
        self.folders.iter_mut().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    pub fn count(&self, prefix: &str) -> usize {
        self.log.iter().filter(|line| line.starts_with(prefix)).count()
    }
}

pub struct MockImap {
    pub addr: SocketAddr,
    pub state: Arc<Mutex<ImapState>>,
    inbox_changed: tokio::sync::watch::Sender<u64>,
    pub idling: Arc<std::sync::atomic::AtomicUsize>,
}

impl MockImap {
    pub async fn start(tls: &TestTls, user: &str, password: &str, folders: Vec<ImapFolder>) -> Self {
        let state = Arc::new(Mutex::new(ImapState { folders, ..Default::default() }));
        let (inbox_changed, _) = tokio::sync::watch::channel(0u64);
        let idling = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (user, password) = (user.to_owned(), password.to_owned());
        let shared = (state.clone(), inbox_changed.clone(), idling.clone());
        let addr = listen(tls, move |stream| {
            let (state, changed, idling) = (shared.0.clone(), shared.1.clone(), shared.2.clone());
            let (user, password) = (user.clone(), password.clone());
            async move {
                let _ = imap_session(stream, state, changed, idling, &user, &password).await;
            }
        })
        .await;
        Self { addr, state, inbox_changed, idling }
    }

    /// New mail arrives in the inbox; clients waiting in IDLE are told.
    pub fn deliver_to_inbox(&self, raw: Vec<u8>) -> u32 {
        let uid = self.state.lock().unwrap().folder_mut("INBOX").unwrap().add(raw, &[]);
        self.inbox_changed.send_modify(|n| *n += 1);
        uid
    }
}

/// The arguments of an IMAP command: atoms, quoted strings (unescaped) and parenthesized lists
/// (kept as written).
fn imap_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            ' ' => {
                chars.next();
            }
            '"' => {
                chars.next();
                let mut value = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => value.extend(chars.next()),
                        '"' => break,
                        c => value.push(c),
                    }
                }
                args.push(value);
            }
            '(' => {
                let mut depth = 0;
                let mut value = String::new();
                for c in chars.by_ref() {
                    value.push(c);
                    match c {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                args.push(value);
            }
            _ => {
                let mut value = String::new();
                while let Some(&c) = chars.peek() {
                    if c == ' ' {
                        break;
                    }
                    value.push(c);
                    chars.next();
                }
                args.push(value);
            }
        }
    }
    args
}

fn uid_matches(set: &str, uid: u32, max: u32) -> bool {
    set.split(',').any(|part| match part.split_once(':') {
        Some((from, to)) => {
            let bound = |v: &str| if v == "*" { max } else { v.parse().unwrap_or(0) };
            let (a, b) = (bound(from), bound(to));
            (a.min(b)..=a.max(b)).contains(&uid)
        }
        None => part.parse::<u32>().is_ok_and(|v| v == uid),
    })
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
}

fn header_value(raw: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim().to_owned())
    })
}

/// `UID SEARCH` criteria, all of which must hold: `ALL`, `HEADER <name> <value>`,
/// `UID <set>`, and `BEFORE <d-Mon-yyyy>` (by the message's Date header, as the storage cleanup
/// checks which old messages the server still has).
fn search_matches(args: &[String], message: &ImapMessage, max: u32) -> bool {
    let mut at = 0;
    while at < args.len() {
        let ok = match args[at].to_ascii_uppercase().as_str() {
            "ALL" => true,
            "HEADER" if at + 2 < args.len() => {
                at += 2;
                header_value(&message.raw, &args[at - 1]).is_some_and(|value| value == args[at])
            }
            "UID" if at + 1 < args.len() => {
                at += 1;
                uid_matches(&args[at], message.uid, max)
            }
            "BEFORE" if at + 1 < args.len() => {
                at += 1;
                let day = chrono::NaiveDate::parse_from_str(&args[at], "%d-%b-%Y").ok();
                let sent = header_value(&message.raw, "Date")
                    .and_then(|date| chrono::DateTime::parse_from_rfc2822(&date).ok())
                    .map(|date| date.date_naive());
                matches!((sent, day), (Some(sent), Some(day)) if sent < day)
            }
            _ => false,
        };
        if !ok {
            return false;
        }
        at += 1;
    }
    true
}

const INTERNAL_DATE_FORMAT: &str = "%d-%b-%Y %H:%M:%S +0000";

async fn imap_session(
    stream: Box<dyn Stream>,
    state: Arc<Mutex<ImapState>>,
    inbox_events: tokio::sync::watch::Sender<u64>,
    idling: Arc<std::sync::atomic::AtomicUsize>,
    user: &str,
    password: &str,
) -> std::io::Result<()> {
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    writer.write_all(b"* OK [CAPABILITY IMAP4rev1 IDLE MOVE UIDPLUS] mock IMAP ready\r\n").await?;
    writer.flush().await?;
    let mut inbox_changed = inbox_events.subscribe();
    let mut selected: Option<String> = None;
    let date = chrono::Utc::now().format(INTERNAL_DATE_FORMAT).to_string();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let line = line.trim_end_matches(['\r', '\n']).to_owned();
        let Some((tag, command)) = line.split_once(' ') else { continue };
        state.lock().unwrap().log.push(command.to_owned());
        let (verb, rest) = command.split_once(' ').unwrap_or((command, ""));
        let verb = verb.to_ascii_uppercase();
        let (verb, rest) = if verb == "UID" {
            let (sub, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            (format!("UID {}", sub.to_ascii_uppercase()), rest)
        } else {
            (verb, rest)
        };
        let args = imap_args(rest);
        let mut out: Vec<u8> = Vec::new();
        let mut done = format!("{tag} OK {verb} completed\r\n");
        match verb.as_str() {
            "CAPABILITY" => out.extend_from_slice(b"* CAPABILITY IMAP4rev1 IDLE MOVE UIDPLUS\r\n"),
            "LOGIN" => {
                let current = state.lock().unwrap().password.clone().unwrap_or_else(|| password.to_owned());
                if args.first().map(String::as_str) != Some(user) || args.get(1) != Some(&current) {
                    done = format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n");
                }
            }
            "ID" => out.extend_from_slice(b"* ID NIL\r\n"),
            "NOOP" | "CHECK" | "ENABLE" | "SUBSCRIBE" | "UNSUBSCRIBE" => {}
            "LOGOUT" => {
                writer.write_all(format!("* BYE logging out\r\n{done}").as_bytes()).await?;
                return writer.flush().await;
            }
            "LIST" => {
                for folder in &state.lock().unwrap().folders {
                    let attrs = if folder.special_use.is_empty() {
                        r"\HasNoChildren".to_owned()
                    } else {
                        format!(r"\HasNoChildren {}", folder.special_use)
                    };
                    out.extend(format!("* LIST ({attrs}) \"/\" {}\r\n", quoted(&folder.name)).bytes());
                }
            }
            "SELECT" | "EXAMINE" => {
                let st = state.lock().unwrap();
                match st.folder(&args[0]) {
                    Some(folder) => {
                        out.extend(
                            format!(
                                "* {} EXISTS\r\n* 0 RECENT\r\n* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)\r\n* OK [UIDVALIDITY {}] UIDs valid\r\n* OK [UIDNEXT {}] next\r\n",
                                folder.messages.len(),
                                folder.uid_validity,
                                folder.uid_next
                            )
                            .bytes(),
                        );
                        selected = Some(folder.name.clone());
                        let mode = if verb == "SELECT" { "READ-WRITE" } else { "READ-ONLY" };
                        done = format!("{tag} OK [{mode}] {verb} completed\r\n");
                    }
                    None => done = format!("{tag} NO [NONEXISTENT] no such mailbox\r\n"),
                }
            }
            "CLOSE" | "UNSELECT" => selected = None,
            "UID FETCH" => {
                if let Some(name @ ("Archive" | "Projects")) = selected.as_deref() {
                    let pause = {
                        let mut st = state.lock().unwrap();
                        let count = st.folder(name).unwrap().messages.len();
                        let gate = if name == "Archive" { &mut st.archive_fetch } else { &mut st.projects_fetch };
                        gate.take_if(|(min, _, _)| count >= *min)
                    };
                    if let Some((_, reached, resume)) = pause {
                        let _ = reached.send(());
                        let _ = resume.await;
                    }
                }
                let st = state.lock().unwrap();
                let folder = st.folder(selected.as_deref().unwrap_or_default()).unwrap();
                let max = folder.uid_next.saturating_sub(1);
                let items = rest.split_once(' ').map(|(_, items)| items.to_ascii_uppercase()).unwrap_or_default();
                for (index, message) in folder.messages.iter().enumerate() {
                    if !uid_matches(&args[0], message.uid, max) {
                        continue;
                    }
                    let flags = message.flags.iter().cloned().collect::<Vec<_>>().join(" ");
                    let mut row = format!("* {} FETCH (UID {} FLAGS ({flags})", index + 1, message.uid).into_bytes();
                    if items.contains("INTERNALDATE") {
                        row.extend(format!(" INTERNALDATE \"{date}\"").bytes());
                    }
                    if items.contains("BODY.PEEK[]") || items.contains("BODY[]") {
                        row.extend(format!(" BODY[] {{{}}}\r\n", message.raw.len()).bytes());
                        row.extend_from_slice(&message.raw);
                    }
                    if items.contains("BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)]") {
                        let id = header_value(&message.raw, "Message-ID").unwrap_or_default();
                        let headers = format!("Message-ID: {id}\r\n\r\n");
                        row.extend(format!(" BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{headers}", headers.len()).bytes());
                    }
                    row.extend_from_slice(b")\r\n");
                    out.extend(row);
                }
            }
            "UID SEARCH" => {
                let st = state.lock().unwrap();
                let folder = st.folder(selected.as_deref().unwrap_or_default()).unwrap();
                let max = folder.uid_next.saturating_sub(1);
                let found: Vec<String> = folder
                    .messages
                    .iter()
                    .filter(|message| search_matches(&args, message, max))
                    .map(|message| message.uid.to_string())
                    .collect();
                out.extend(format!("* SEARCH{}{}\r\n", if found.is_empty() { "" } else { " " }, found.join(" ")).bytes());
            }
            "UID STORE" if state.lock().unwrap().refuse_store => {
                done = format!("{tag} NO [CANNOT] flags cannot be changed now\r\n");
            }
            "UID STORE" => {
                let mut st = state.lock().unwrap();
                let folder = st.folder_mut(selected.as_deref().unwrap_or_default()).unwrap();
                let max = folder.uid_next.saturating_sub(1);
                let flags: Vec<String> =
                    args[2].trim_matches(['(', ')']).split_whitespace().map(str::to_owned).collect();
                for message in folder.messages.iter_mut().filter(|m| uid_matches(&args[0], m.uid, max)) {
                    for flag in &flags {
                        if args[1].starts_with('+') {
                            message.flags.insert(flag.clone());
                        } else {
                            message.flags.remove(flag);
                        }
                    }
                }
            }
            "UID MOVE" | "UID COPY" => {
                let mut st = state.lock().unwrap();
                let source = selected.clone().unwrap_or_default();
                let max = st.folder(&source).unwrap().uid_next.saturating_sub(1);
                let (moving, staying): (Vec<_>, Vec<_>) = st
                    .folder(&source)
                    .unwrap()
                    .messages
                    .iter()
                    .cloned()
                    .partition(|m| uid_matches(&args[0], m.uid, max));
                if st.folder(&args[1]).is_none() {
                    done = format!("{tag} NO [TRYCREATE] no such mailbox\r\n");
                } else {
                    let target = st.folder_mut(&args[1]).unwrap();
                    for message in &moving {
                        target.add(message.raw.clone(), &message.flags.iter().map(String::as_str).collect::<Vec<_>>());
                    }
                    if verb == "UID MOVE" {
                        st.folder_mut(&source).unwrap().messages = staying;
                        // IDLE must see the lower count before the next delivery, even when
                        // no folder edit is still syncing the inbox in the background.
                        if source.eq_ignore_ascii_case("INBOX") && !moving.is_empty() {
                            inbox_events.send_modify(|n| *n += 1);
                        }
                        if std::mem::take(&mut st.lose_next_move_reply) {
                            return Ok(());
                        }
                    }
                }
            }
            "UID EXPUNGE" => {
                let mut st = state.lock().unwrap();
                let folder = st.folder_mut(selected.as_deref().unwrap_or_default()).unwrap();
                let max = folder.uid_next.saturating_sub(1);
                folder.messages.retain(|m| !(uid_matches(&args[0], m.uid, max) && m.flags.contains(r"\Deleted")));
            }
            "APPEND" => {
                let literal: usize = args
                    .last()
                    .and_then(|a| a.strip_prefix('{'))
                    .and_then(|a| a.trim_end_matches('}').trim_end_matches('+').parse().ok())
                    .unwrap();
                writer.write_all(b"+ Ready for literal data\r\n").await?;
                writer.flush().await?;
                let mut raw = vec![0; literal];
                reader.read_exact(&mut raw).await?;
                let mut end = String::new();
                reader.read_line(&mut end).await?;
                let flags: Vec<String> = args
                    .iter()
                    .find(|a| a.starts_with('('))
                    .map(|a| a.trim_matches(['(', ')']).split_whitespace().map(str::to_owned).collect())
                    .unwrap_or_default();
                let (lose_reply, hold) = {
                    let mut st = state.lock().unwrap();
                    let hold = if args[0] == "Drafts" {
                        st.draft_appends.push(std::time::Instant::now());
                        if st.stamp_drafts {
                            raw.splice(..0, b"Received: by imap.example.test\r\nX-Provider-Id: local-id\r\n".iter().copied());
                        }
                        st.hold_draft_reply.take()
                    } else {
                        None
                    };
                    let folder = st.folder_mut(&args[0]).unwrap();
                    folder.add(raw, &flags.iter().map(String::as_str).collect::<Vec<_>>());
                    (std::mem::take(&mut st.lose_next_append_reply), hold)
                };
                if let Some(resume) = hold {
                    let _ = resume.await;
                }
                if lose_reply {
                    return Ok(());
                }
            }
            "CREATE" => {
                let mut st = state.lock().unwrap();
                if st.folder(&args[0]).is_some() {
                    done = format!("{tag} NO [ALREADYEXISTS] exists\r\n");
                } else {
                    let validity = 100 + st.folders.len() as u32;
                    st.folders.push(ImapFolder::new(&args[0], "", validity));
                }
            }
            "RENAME" => {
                let mut st = state.lock().unwrap();
                match st.folder_mut(&args[0]) {
                    Some(folder) => folder.name = args[1].clone(),
                    None => done = format!("{tag} NO [NONEXISTENT] no such mailbox\r\n"),
                }
            }
            "DELETE" => {
                let mut st = state.lock().unwrap();
                let before = st.folders.len();
                st.folders.retain(|f| !f.name.eq_ignore_ascii_case(&args[0]));
                if st.folders.len() == before {
                    done = format!("{tag} NO [NONEXISTENT] no such mailbox\r\n");
                }
            }
            "IDLE" => {
                writer.write_all(b"+ idling\r\n").await?;
                writer.flush().await?;
                idling.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                inbox_changed.borrow_and_update();
                let ended = loop {
                    let mut line = String::new();
                    tokio::select! {
                        read = reader.read_line(&mut line) => break read,
                        changed = inbox_changed.changed() => {
                            if changed.is_err() {
                                break Ok(0);
                            }
                            if selected.as_deref().is_some_and(|name| name.eq_ignore_ascii_case("INBOX")) {
                                let exists = state.lock().unwrap().folder("INBOX").unwrap().messages.len();
                                writer.write_all(format!("* {exists} EXISTS\r\n").as_bytes()).await?;
                                writer.flush().await?;
                            }
                        }
                    }
                };
                idling.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                if ended? == 0 {
                    return Ok(());
                }
                done = format!("{tag} OK IDLE terminated\r\n");
            }
            _ => done = format!("{tag} BAD unknown command\r\n"),
        }
        out.extend_from_slice(done.as_bytes());
        writer.write_all(&out).await?;
        // Under backpressure rustls can still hold the end of a large FETCH.
        // Flush the tagged reply before waiting for the client's next command.
        writer.flush().await?;
        if verb == "UID FETCH" {
            state.lock().unwrap().fetch_replies += 1;
        }
    }
}

// SMTP

#[derive(Clone, Debug)]
pub struct SmtpMessage {
    pub mail_from: String,
    pub rcpt_to: Vec<String>,
    pub data: Vec<u8>,
    /// Whether the server confirmed it (250 after the data).
    pub confirmed: bool,
}

#[derive(Default)]
pub struct SmtpState {
    pub messages: Vec<SmtpMessage>,
    /// Successful AUTH exchanges (connection checks included).
    pub logins: usize,
    /// The server takes the next message, then the connection drops before its reply: the
    /// client cannot know whether it was delivered.
    pub lose_next_reply: bool,
    /// The server refuses the next message at MAIL FROM (`550`): nothing is taken, and the
    /// client knows it was not delivered.
    pub reject_next_message: bool,
    /// The password AUTH takes from now on, in place of the one the server started with.
    pub password: Option<String>,
}

pub struct MockSmtp {
    pub addr: SocketAddr,
    pub state: Arc<Mutex<SmtpState>>,
}

impl MockSmtp {
    pub async fn start(tls: &TestTls, user: &str, password: &str) -> Self {
        let state = Arc::new(Mutex::new(SmtpState::default()));
        let shared = state.clone();
        let (user, password) = (user.to_owned(), password.to_owned());
        let addr = listen(tls, move |stream| {
            let (state, user, password) = (shared.clone(), user.clone(), password.clone());
            async move {
                let _ = smtp_session(stream, state, &user, &password).await;
            }
        })
        .await;
        Self { addr, state }
    }
}

async fn smtp_session(stream: Box<dyn Stream>, state: Arc<Mutex<SmtpState>>, user: &str, password: &str) -> std::io::Result<()> {
    use base64::Engine;
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    writer.write_all(b"220 mock.smtp.test ESMTP ready\r\n").await?;
    let mut envelope: Option<SmtpMessage> = None;
    let mut authenticated = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let line = line.trim_end_matches(['\r', '\n']).to_owned();
        let upper = line.to_ascii_uppercase();
        let reply: String = if upper.starts_with("EHLO") {
            "250-mock.smtp.test\r\n250-AUTH PLAIN LOGIN\r\n250-8BITMIME\r\n250 SMTPUTF8\r\n".into()
        } else if upper.starts_with("AUTH PLAIN ") {
            let decoded = base64::engine::general_purpose::STANDARD.decode(line[11..].trim()).unwrap_or_default();
            let current = state.lock().unwrap().password.clone().unwrap_or_else(|| password.to_owned());
            if decoded == format!("\0{user}\0{current}").as_bytes() {
                authenticated = true;
                state.lock().unwrap().logins += 1;
                "235 2.7.0 Authentication successful\r\n".into()
            } else {
                "535 5.7.8 Authentication credentials invalid\r\n".into()
            }
        } else if upper.starts_with("MAIL FROM:") {
            if !authenticated {
                "530 5.7.0 Authentication required\r\n".into()
            } else if std::mem::take(&mut state.lock().unwrap().reject_next_message) {
                envelope = None;
                "550 5.7.1 Message refused by the test server\r\n".into()
            } else {
                let from = line[10..].split_whitespace().next().unwrap_or("").trim_matches(['<', '>']).to_owned();
                envelope = Some(SmtpMessage { mail_from: from, rcpt_to: Vec::new(), data: Vec::new(), confirmed: false });
                "250 2.1.0 Ok\r\n".into()
            }
        } else if upper.starts_with("RCPT TO:") {
            let to = line[8..].split_whitespace().next().unwrap_or("").trim_matches(['<', '>']).to_owned();
            envelope.as_mut().unwrap().rcpt_to.push(to);
            "250 2.1.5 Ok\r\n".into()
        } else if upper == "DATA" {
            writer.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n").await?;
            let mut data = Vec::new();
            loop {
                let mut chunk = Vec::new();
                if reader.read_until(b'\n', &mut chunk).await? == 0 {
                    return Ok(());
                }
                if chunk == b".\r\n" {
                    break;
                }
                let chunk = if chunk.starts_with(b"..") { &chunk[1..] } else { &chunk[..] };
                data.extend_from_slice(chunk);
            }
            let mut message = envelope.take().unwrap();
            message.data = data;
            let lose_reply = {
                let mut st = state.lock().unwrap();
                let lose = std::mem::take(&mut st.lose_next_reply);
                message.confirmed = !lose;
                st.messages.push(message);
                lose
            };
            if lose_reply {
                // The message is taken, but the client never hears so.
                return Ok(());
            }
            "250 2.0.0 Ok: queued\r\n".into()
        } else if upper == "RSET" || upper == "NOOP" {
            "250 2.0.0 Ok\r\n".into()
        } else if upper == "QUIT" {
            writer.write_all(b"221 2.0.0 Bye\r\n").await?;
            return Ok(());
        } else {
            "502 5.5.2 Command not recognized\r\n".into()
        };
        writer.write_all(reply.as_bytes()).await?;
    }
}

// POP3

pub struct MockPop3 {
    pub addr: SocketAddr,
    /// (UIDL, message) of each message in the maildrop.
    pub messages: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    pub log: Arc<Mutex<Vec<String>>>,
}

impl MockPop3 {
    pub async fn start(tls: &TestTls, user: &str, password: &str, messages: Vec<(String, Vec<u8>)>) -> Self {
        let messages = Arc::new(Mutex::new(messages));
        let log = Arc::new(Mutex::new(Vec::new()));
        let shared = (messages.clone(), log.clone(), user.to_owned(), password.to_owned());
        let addr = listen(tls, move |stream| {
            let (messages, log, user, password) = shared.clone();
            async move {
                let _ = pop3_session(stream, messages, log, &user, &password).await;
            }
        })
        .await;
        Self { addr, messages, log }
    }
}

fn dot_stuffed(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in raw.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b".") {
            out.push(b'.');
        }
        out.extend_from_slice(line);
    }
    if !out.ends_with(b"\r\n") {
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

async fn pop3_session(
    stream: Box<dyn Stream>,
    messages: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    log: Arc<Mutex<Vec<String>>>,
    user: &str,
    password: &str,
) -> std::io::Result<()> {
    let (reader, mut writer) = tokio::io::split(stream);
    let mut reader = BufReader::new(reader);
    writer.write_all(b"+OK mock POP3 ready\r\n").await?;
    let mut given_user = String::new();
    let mut authenticated = false;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let line = line.trim_end_matches(['\r', '\n']).to_owned();
        log.lock().unwrap().push(line.clone());
        let (verb, arg) = line.split_once(' ').unwrap_or((&line, ""));
        let maildrop = messages.lock().unwrap().clone();
        let number = |arg: &str| arg.split_whitespace().next().and_then(|n| n.parse::<usize>().ok()).filter(|n| (1..=maildrop.len()).contains(n));
        let reply: Vec<u8> = match verb.to_ascii_uppercase().as_str() {
            "USER" => {
                given_user = arg.to_owned();
                b"+OK\r\n".to_vec()
            }
            "PASS" => {
                authenticated = given_user == user && arg == password;
                if authenticated { b"+OK logged in\r\n".to_vec() } else { b"-ERR [AUTH] authentication failed\r\n".to_vec() }
            }
            "QUIT" => {
                writer.write_all(b"+OK bye\r\n").await?;
                return Ok(());
            }
            _ if !authenticated => b"-ERR not logged in\r\n".to_vec(),
            "STAT" => format!("+OK {} {}\r\n", maildrop.len(), maildrop.iter().map(|(_, m)| m.len()).sum::<usize>()).into_bytes(),
            "UIDL" if !arg.is_empty() => match number(arg) {
                Some(n) => format!("+OK {n} {}\r\n", maildrop[n - 1].0).into_bytes(),
                None => b"-ERR no such message\r\n".to_vec(),
            },
            "UIDL" => {
                let mut out = b"+OK\r\n".to_vec();
                for (i, (uidl, _)) in maildrop.iter().enumerate() {
                    out.extend(format!("{} {uidl}\r\n", i + 1).bytes());
                }
                out.extend_from_slice(b".\r\n");
                out
            }
            "LIST" => {
                let mut out = b"+OK\r\n".to_vec();
                for (i, (_, raw)) in maildrop.iter().enumerate() {
                    out.extend(format!("{} {}\r\n", i + 1, raw.len()).bytes());
                }
                out.extend_from_slice(b".\r\n");
                out
            }
            "RETR" | "TOP" => match number(arg) {
                Some(n) => {
                    let raw = &maildrop[n - 1].1;
                    let part = if verb.eq_ignore_ascii_case("TOP") {
                        let text = String::from_utf8_lossy(raw);
                        let head = text.split("\r\n\r\n").next().unwrap_or("");
                        format!("{head}\r\n\r\n").into_bytes()
                    } else {
                        raw.clone()
                    };
                    let mut out = b"+OK\r\n".to_vec();
                    out.extend(dot_stuffed(&part));
                    out
                }
                None => b"-ERR no such message\r\n".to_vec(),
            },
            "NOOP" => b"+OK\r\n".to_vec(),
            _ => b"-ERR unknown command\r\n".to_vec(),
        };
        writer.write_all(&reply).await?;
    }
}
