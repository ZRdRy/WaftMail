//! The reader's 更多 menu export actions and attachments in the native window end to end
//! (`--demo reader-export-e2e`, src/app/reader/export_demo.rs): a conversation of two on a
//! loopback IMAP server, whose newest message has a picture, a program and a PDF attached, a
//! `cid:` picture, a remote picture from a loopback HTTPS server and a List-Unsubscribe header.
//! The window goes through 下载邮件正文 (.eml), 查看导出正文, 导出为 PDF / 打印, the image preview,
//! the risk question, 全部保存 and 在访达中显示, 打开退订页面 and 退订; this test then checks
//! the files it left in its own Downloads stand-in, the PDF (pages, text, pictures), what the
//! picture server was asked, and what would have been opened. Then 退订 of two more
//! newsletters: one with one-click (RFC 8058), whose POST this test's loopback site for the
//! list receives and checks (the window sends it there through WAFT_TEST_ONE_CLICK_ADDR, a
//! test-build-only hook of waftmail-core's `test-support`), and one left by mail, whose message
//! the window checks and discards (nothing is sent).
//!
//! Nothing leaves the machine or opens: every server listens on 127.0.0.1 with a certificate
//! authority made for this run, links and files are recorded instead of opened, saved files go
//! under the run's data directory (never ~/Downloads), and the PDF is written to a file instead
//! of the print panel. The window opens on the screen for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;
#[path = "../../../crates/remote-images/tests/support/server.rs"]
#[allow(dead_code)]
mod server;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};
use server::{png, ImageServer};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";
const SUBJECT: &str = "Quarterly export check";
const UNSUBSCRIBE: &str = "https://lumen-news.example/unsubscribe?u=42";
/// The newsletter with one-click: a registered public name (one-click is only sent to one),
/// which this test's site answers on 127.0.0.1.
const ONE_CLICK_SUBJECT: &str = "Lumen weekly digest";
const DIGEST_ID: &str = "digest-7@lists.example.com";
const ONE_CLICK_HOST: &str = "lists.example.com";
const ONE_CLICK: &str = "https://lists.example.com/unsubscribe/one-click?u=7";
/// The newsletter left by mail (`mailto:` only).
const MAILTO_SUBJECT: &str = "Lumen product notes";
const MAILTO: &str = "mailto:leave-notes@lumen-news.example?subject=Unsubscribe%20notes&body=Please%20remove%20reader%40example.test%0Afrom%20the%20notes%20list.";
/// A Windows program's first bytes (and the content check's `MZ`).
const PROGRAM: &[u8] = b"MZ\x90\x00\x03\x00\x00\x00synthetic test program, not runnable";
const STATEMENT: &[u8] = b"%PDF-1.4\n% synthetic statement for the reader export test\n%%EOF\n";

fn b64(bytes: &[u8]) -> String {
    let text = base64::engine::general_purpose::STANDARD.encode(bytes);
    text.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("\r\n")
}

fn part(headers: &str, bytes: &[u8]) -> String {
    format!("{headers}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", b64(bytes))
}

/// The earlier message: plain HTML.
fn earlier(date: &str) -> Vec<u8> {
    format!(
        "From: Lumen News <news@lumen-news.example>\r\nTo: Reader <{USER}>\r\nSubject: {SUBJECT}\r\nDate: {date}\r\n\
Message-ID: <export-1@lumen-news.example>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<p>EARLIER-MESSAGE-MARKER: the first note of the quarter.</p>\r\n"
    )
    .into_bytes()
}

/// The newest message: text and HTML with a `cid:` picture and a remote one, then a picture, a
/// program and a PDF attached, and a List-Unsubscribe header without one-click.
fn newest(date: &str, remote: &str, logo: &[u8], photo: &[u8]) -> Vec<u8> {
    let html = format!(
        r#"<div style="font-family:-apple-system,sans-serif"><p>LAST-MESSAGE-MARKER: your quarterly export is ready.</p>
<p><img src="cid:logo@lumen-news.example" width="64" height="64" alt="logo"></p>
<p><img src="{remote}" width="50" height="50" alt="remote"></p>
<p><a href="https://lumen-news.example/account">Your account</a></p></div>"#
    );
    let text = "LAST-MESSAGE-MARKER: your quarterly export is ready.";
    format!(
        "From: Lumen News <news@lumen-news.example>\r\nTo: Reader <{USER}>\r\nSubject: {SUBJECT}\r\nDate: {date}\r\n\
Message-ID: <export-2@lumen-news.example>\r\nIn-Reply-To: <export-1@lumen-news.example>\r\nReferences: <export-1@lumen-news.example>\r\n\
List-Unsubscribe: <{UNSUBSCRIBE}>, <mailto:unsubscribe@lumen-news.example>\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"mixed\"\r\n\r\n\
--mixed\r\nContent-Type: multipart/related; boundary=\"related\"\r\n\r\n\
--related\r\nContent-Type: multipart/alternative; boundary=\"alt\"\r\n\r\n\
--alt\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n\
--alt\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n\
--alt--\r\n\
--related\r\n{logo}\
--related--\r\n\
--mixed\r\n{photo}\
--mixed\r\n{program}\
--mixed\r\n{statement}\
--mixed--\r\n",
        logo = part("Content-Type: image/png\r\nContent-ID: <logo@lumen-news.example>\r\nContent-Disposition: inline; filename=\"logo.png\"", logo),
        photo = part("Content-Type: image/png; name=\"coast-photo.png\"\r\nContent-Disposition: attachment; filename=\"coast-photo.png\"", photo),
        program = part(
            "Content-Type: application/x-msdownload; name=\"LumenSetup.exe\"\r\nContent-Disposition: attachment; filename=\"LumenSetup.exe\"",
            PROGRAM
        ),
        statement = part("Content-Type: application/pdf; name=\"statement.pdf\"\r\nContent-Disposition: attachment; filename=\"statement.pdf\"", STATEMENT),
    )
    .into_bytes()
}

/// A newsletter on its own: plain HTML, with `List-Unsubscribe` (and one-click's
/// `List-Unsubscribe-Post` when asked).
fn newsletter(id: &str, from: &str, subject: &str, date: &str, unsubscribe: &str, one_click: bool) -> Vec<u8> {
    let post = if one_click { "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n" } else { "" };
    format!(
        "From: {from}\r\nTo: Reader <{USER}>\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\n\
List-Unsubscribe: <{unsubscribe}>\r\n{post}MIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<p>{subject}: this week's notes from the team.</p>\r\n"
    )
    .into_bytes()
}

/// A request the list's site received: its first line, its headers (names in lower case) and
/// its body.
#[derive(Debug, Clone)]
struct Received {
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Received {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// The list's site for one-click, as `ONE_CLICK_HOST` with a certificate from this run's
/// authority: records each request and answers 200.
async fn one_click_site(tls: &TestTls, seen: Arc<Mutex<Vec<Received>>>) -> std::net::SocketAddr {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acceptor = tls.acceptor_for(&[ONE_CLICK_HOST]);
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let (acceptor, seen) = (acceptor.clone(), seen.clone());
            tokio::spawn(async move {
                let Ok(stream) = acceptor.accept(tcp).await else { return };
                let mut stream = tokio::io::BufReader::new(stream);
                let mut line = String::new();
                if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                    return;
                }
                let mut headers = Vec::new();
                loop {
                    let mut header = String::new();
                    if stream.read_line(&mut header).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let Some((name, value)) = header.trim_end().split_once(':') else { break };
                    headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
                }
                let length = headers.iter().find(|(n, _)| n == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                let _ = stream.read_exact(&mut body).await;
                let body = String::from_utf8_lossy(&body).into_owned();
                seen.lock().unwrap().push(Received { line: line.trim_end().to_owned(), headers, body });
                let _ = stream.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                let _ = stream.get_mut().shutdown().await;
            });
        }
    });
    addr
}

/// The number of pictures embedded in a PDF (`/Subtype /Image` objects).
fn image_objects(path: &Path) -> usize {
    let bytes = std::fs::read(path).unwrap();
    let needle = b"/Subtype /Image";
    bytes.windows(needle.len()).filter(|w| w == needle).count()
}

/// What PDFKit reads from the PDF (crates/mail-print/tests/pdf_text.swift): title, pages and
/// each page's text. `None` without /usr/bin/swift.
fn pdfkit(path: &Path) -> Option<(String, usize, String)> {
    let swift = Path::new("/usr/bin/swift");
    if !swift.exists() {
        eprintln!("skipping the PDFKit read: /usr/bin/swift is missing");
        return None;
    }
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/mail-print/tests/pdf_text.swift");
    let output = Command::new(swift).arg(&script).arg(path).output().expect("swift runs");
    assert!(output.status.success(), "swift: {}", String::from_utf8_lossy(&output.stderr));
    let out = String::from_utf8_lossy(&output.stdout).into_owned();
    let title = out.lines().find_map(|l| l.strip_prefix("title: ")).unwrap_or_default().to_owned();
    let pages = out.lines().find_map(|l| l.strip_prefix("pages: ")).and_then(|p| p.trim().parse().ok()).unwrap_or(0);
    Some((title, pages, out))
}

fn line_after<'a>(lines: &'a [String], prefix: &str) -> Option<&'a str> {
    lines.iter().find_map(|l| l.strip_prefix(prefix))
}

#[test]
fn the_reader_exports_prints_and_opens_files_as_the_app_does() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("reader-export-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let pictures = servers.block_on(ImageServer::start());
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, format!("{}\n{}", tls.ca_pem, pictures.ca_pem)).unwrap();

    let (logo, photo) = (png(64, 64), png(120, 80));
    let remote = pictures.url("/png/50x50/print-remote").to_string();
    let now = chrono::Utc::now();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 41),
        ImapFolder::new("Sent", r"\Sent", 42),
        ImapFolder::new("Drafts", r"\Drafts", 43),
        ImapFolder::new("Trash", r"\Trash", 44),
        ImapFolder::new("Junk", r"\Junk", 45),
    ];
    folders[0].add(earlier(&(now - chrono::Duration::hours(2)).to_rfc2822()), &[]);
    folders[0].add(newest(&now.to_rfc2822(), &remote, &logo, &photo), &[]);
    let earlier_by = |hours: i64| (now - chrono::Duration::hours(hours)).to_rfc2822();
    let digest_from = "Lumen Digest <digest@lists.example.com>";
    folders[0].add(newsletter(DIGEST_ID, digest_from, ONE_CLICK_SUBJECT, &earlier_by(3), ONE_CLICK, true), &[]);
    let notes_from = "Lumen News <news@lumen-news.example>";
    folders[0].add(newsletter("notes-3@lumen-news.example", notes_from, MAILTO_SUBJECT, &earlier_by(4), MAILTO, false), &[]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let one_click_seen = Arc::new(Mutex::new(Vec::<Received>::new()));
    let one_click_addr = servers.block_on(one_click_site(&tls, one_click_seen.clone()));

    // The real Downloads folder must be left alone: what was there before is noted.
    let real_eml = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Downloads").join(format!("{SUBJECT}.eml")));
    let real_eml_before = real_eml.as_ref().is_some_and(|p| p.exists());

    let data = root.join("data");
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(&data)
        .args(["--lang", "zh-CN", "--demo", &format!("reader-export-e2e:{}:{}", imap.addr.port(), smtp.addr.port())])
        .env("SSL_CERT_FILE", &ca)
        .env("WAFT_TEST_ONE_CLICK_ADDR", one_click_addr.to_string())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines) = (child.stdout.take().unwrap(), lines.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                lines.lock().unwrap().push(line);
            }
        })
    };
    let started = Instant::now();
    // The window waits for these before it presses 撤销 and before it goes on: the digest moved to
    // the archive by the server, and moved back.
    let digest_in = |folder: &str| {
        let state = imap.state.lock().unwrap();
        state.folder(folder).is_some_and(|f| f.messages.iter().any(|m| String::from_utf8_lossy(&m.raw).contains(DIGEST_ID)))
    };
    let note = |name: &str| std::fs::write(data.join("reader-export-e2e").join(name), b"").unwrap();
    let (mut archived, mut back) = (false, false);
    let status = loop {
        if !archived && digest_in("Archive") {
            archived = true;
            note("archived-on-server");
        } else if archived && !back && digest_in("INBOX") && !digest_in("Archive") {
            back = true;
            note("back-on-server");
        }
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(240) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[reader-export-e2e] PASS"), "{status}: {lines:#?}");

    // Downloads: the stand-in under the data directory, never the real one.
    let downloads = data.join("reader-export-e2e").join("downloads");
    // On Windows the app names its data directory by the canonical (\\?\D:\…) path, as
    // std::fs::canonicalize gives it (CI run 49219641218).
    #[cfg(windows)]
    let downloads = std::fs::canonicalize(&downloads).unwrap();
    assert_eq!(line_after(&lines, "[reader-export-e2e] downloads: "), Some(downloads.to_str().unwrap()));
    if let Some(real) = &real_eml {
        assert_eq!(real.exists(), real_eml_before, "{} was written", real.display());
    }

    // The .eml: the stored message's export (compared byte for byte in the window), checked
    // here as a mail: its headers, the newest message's text only, no attachments.
    let eml_path = PathBuf::from(line_after(&lines, "[reader-export-e2e] eml: ").expect("the .eml's path"));
    assert_eq!(eml_path, downloads.join(format!("{SUBJECT}.eml")));
    let eml = std::fs::read(&eml_path).unwrap();
    let parsed = mail_parser::MessageParser::default().parse(&eml).expect("the .eml parses");
    assert_eq!(parsed.subject(), Some(SUBJECT));
    assert_eq!(parsed.message_id(), Some("export-2@lumen-news.example"));
    let text = String::from_utf8_lossy(&eml);
    assert!(text.contains(&format!("List-Unsubscribe: <{UNSUBSCRIBE}>, <mailto:unsubscribe@lumen-news.example>")), "{text}");
    assert!(text.contains("LAST-MESSAGE-MARKER") && !text.contains("EARLIER-MESSAGE-MARKER"), "{text}");
    assert_eq!(parsed.attachment_count(), 0, "the export leaves the attachments out");
    assert!(lines.iter().any(|l| l.starts_with("[reader-export-e2e] source: ") && l.ends_with("bytes, copied")), "{lines:#?}");
    // A selection copied with ⌘C is the text as shown, without the zero-width spaces that break
    // its lines (checked against the export inside the run).
    assert!(lines.iter().any(|l| l.starts_with("[reader-export-e2e] ⌘C on the selection: ") && l.ends_with("no zero-width spaces")), "{lines:#?}");

    // Saved files: the picture twice (保存至下载 in the preview, then 全部保存, under a free
    // name), the program and the PDF once, each as it was sent.
    let mut saved: Vec<(String, Vec<u8>)> = std::fs::read_dir(&downloads)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p != &eml_path)
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap()))
        .collect();
    saved.sort();
    let names: Vec<&str> = saved.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(saved.len(), 4, "{names:?}");
    assert_eq!(saved.iter().filter(|(_, b)| b == &photo).count(), 2, "{names:?}");
    assert!(saved.iter().any(|(n, b)| n == "coast-photo.png" && b == &photo), "{names:?}");
    assert!(saved.iter().any(|(n, b)| n == "LumenSetup.exe" && b == PROGRAM), "{names:?}");
    assert!(saved.iter().any(|(n, b)| n == "statement.pdf" && b == STATEMENT), "{names:?}");

    // What would have been opened: the program once, after the question; the PDF once; the
    // picture never (it was previewed). 在访达中显示 the picture, then the three saved by 全部保存.
    // The unsubscribe page twice (its own entry, then 退订 answered with it), and nothing else.
    let would: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix("[reader-files] would ")).collect();
    let files: Vec<&str> = would.iter().filter_map(|w| w.strip_prefix("open-file: ")).collect();
    assert_eq!(files.len(), 2, "{would:?}");
    assert!(files[0].ends_with("LumenSetup.exe") && files[1].ends_with("statement.pdf"), "{would:?}");
    assert!(files.iter().all(|f| !f.starts_with(downloads.to_str().unwrap())), "opened from the attachment store: {files:?}");
    let asked = lines.iter().position(|l| l.starts_with("[reader-export-e2e] risk asked: 用系统应用打开附件？")).expect("the risk question");
    let opened = lines.iter().position(|l| l.starts_with("[reader-files] would open-file: ")).unwrap();
    assert!(asked < opened, "the program was opened before the question");
    let reveals: Vec<&str> = would.iter().filter_map(|w| w.strip_prefix("reveal: ")).collect();
    assert_eq!(reveals.len(), 2, "{would:?}");
    assert_eq!(reveals[0], downloads.join("coast-photo.png").to_str().unwrap());
    assert_eq!(reveals[1].split(" | ").count(), 3, "{reveals:?}");
    assert!(reveals[1].split(" | ").all(|p| Path::new(p).parent() == Some(downloads.as_path())), "{reveals:?}");
    let pages_opened: Vec<&str> = would.iter().filter_map(|w| w.strip_prefix("open: ")).collect();
    assert_eq!(pages_opened, [UNSUBSCRIBE, UNSUBSCRIBE], "{would:?}");
    assert_eq!(would.len(), 6, "{would:?}");

    // 退订 with one-click, asked twice and answered once: exactly one RFC 8058 request to the list's address (a POST
    // of `List-Unsubscribe=One-Click`, form-encoded, without cookies, Referer or credentials),
    // then archived with 撤销; and 退订 of the list left by mail: the message prepared from
    // the receiving account to the list's address, discarded, nothing sent.
    let requests = one_click_seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "{requests:#?}");
    let request = &requests[0];
    assert_eq!(request.line, "POST /unsubscribe/one-click?u=7 HTTP/1.1", "{request:#?}");
    assert_eq!(request.header("host"), Some(ONE_CLICK_HOST), "{request:#?}");
    assert_eq!(request.header("content-type"), Some("application/x-www-form-urlencoded"), "{request:#?}");
    assert_eq!(request.body, "List-Unsubscribe=One-Click", "{request:#?}");
    for private in ["cookie", "referer", "authorization", "proxy-authorization"] {
        assert_eq!(request.header(private), None, "{private}: {request:#?}");
    }
    assert!(lines.iter().any(|l| l.starts_with(&format!("[reader-export-e2e] {ONE_CLICK_SUBJECT} (safe): one-click "))), "{lines:#?}");
    assert!(
        lines.iter().any(|l| l.starts_with("[reader-export-e2e] unsubscribe asked: 退订这个发件人的邮件？ [(\"发件人\", \"Lumen Digest <digest@lists.example.com>\")]")),
        "{lines:#?}"
    );
    // 撤销 was pressed after the server had archived the message, and brought it back there too.
    assert!(archived && back, "archived on the server: {archived}, back: {back}");
    assert!(lines.iter().any(|l| l == "[reader-export-e2e] one-click: 已退订，邮件已归档, pressed Some(\"撤销\"), back in the inbox"), "{lines:#?}");
    let mailto = line_after(&lines, "[reader-export-e2e] mailto: ").expect("the message to the list");
    assert!(mailto.starts_with("to [\"leave-notes@lumen-news.example\"] subject \"Unsubscribe notes\" "), "{mailto}");
    assert!(mailto.contains("Please remove reader@example.test") && mailto.ends_with("from the receiving account: true"), "{mailto}");
    assert!(smtp.state.lock().unwrap().messages.is_empty(), "something was sent");

    // The remote picture: asked for only by the reader (once, unless the mail was checked as
    // dangerous and its pictures blocked); the print asked for nothing.
    let reader_asks: usize = line_after(&lines, "[reader-export-e2e] the reader asked for ")
        .and_then(|l| l.strip_suffix(" remote picture(s)"))
        .and_then(|n| n.parse().ok())
        .expect("what the reader asked for");
    let seen = pictures.seen();
    let remote_asks = seen.iter().filter(|s| s.path.starts_with("/png/50x50/print-remote")).count();
    assert_eq!(remote_asks, reader_asks, "{:?}", seen.iter().map(|s| &s.path).collect::<Vec<_>>());
    assert!(reader_asks <= 1, "the reader asked {reader_asks} times");

    // AVIF previews decode in a child process: the picture comes back, and the damaged file the
    // decoder aborts on ends only the child (this run went on to the end).
    assert!(
        lines.iter().any(|l| l == "[reader-export-e2e] avif in a child: 96x64, damaged one refused: true"),
        "{}",
        lines.iter().filter(|l| l.contains("avif")).cloned().collect::<Vec<_>>().join("\n")
    );

    // The PDF: one page. Elsewhere than macOS its page is one picture (crates/mail-print's
    // raster pages), whose text can't be read back.
    let pdf = data.join("reader-export-e2e/print.pdf");
    let pages: usize = line_after(&lines, "[reader-export-e2e] print: ")
        .and_then(|l| l.strip_suffix(" page(s)"))
        .and_then(|n| n.parse().ok())
        .expect("the print's page count");
    let bytes = std::fs::read(&pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-"), "{}", pdf.display());
    assert_eq!(pages, 1, "a short mail prints on one page");
    let page_objects = bytes.windows(b"/Type /Page ".len()).filter(|w| w == b"/Type /Page ").count();
    if !cfg!(target_os = "macos") {
        assert_eq!(page_objects, pages, "{}", pdf.display());
        assert_eq!(image_objects(&pdf), pages, "one picture a page");
    }
    // macOS: the newest message only, with its cid: picture and without the remote one.
    if cfg!(target_os = "macos") {
        assert_eq!(image_objects(&pdf), 1, "only the cid: picture is drawn");
        if let Some((title, read_pages, out)) = pdfkit(&pdf) {
            println!("{out}");
            assert_eq!(title, SUBJECT);
            assert_eq!(read_pages, pages);
            assert_eq!(pages, 1, "a short mail prints on one page");
            for wanted in [SUBJECT, "发件人：", "收件人：", "时间：", "LAST-MESSAGE-MARKER", "Your account"] {
                assert!(out.contains(wanted), "{wanted} is missing: {out}");
            }
            assert!(!out.contains("EARLIER-MESSAGE-MARKER"), "the earlier message was printed: {out}");
        }
    }
}
