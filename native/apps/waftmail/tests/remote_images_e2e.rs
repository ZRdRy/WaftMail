//! Remote pictures in the native window end to end (`--demo images-e2e`, src/app/images_e2e.rs):
//! three mails on a loopback IMAP server show pictures from a loopback HTTPS picture server; the
//! window checks which load by default, 阻止远程图片 switched while a mail is open, and
//! 显示这封邮件的图片, and that a fourth mail shows the pictures it carries itself. This test then checks on the picture server what was asked for, and how:
//! https, and http only for a picture whose address is http (never a redirect from https down
//! to it), no cookies, no Referer, nothing for a blocked mail, never a tracker pixel.
//!
//! Nothing leaves the machine: every server listens on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts (`SSL_CERT_FILE`, the `test-tls-roots`
//! and `test-roots` features). The window opens on the screen for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;
#[path = "../../../crates/remote-images/tests/support/server.rs"]
#[allow(dead_code)]
mod server;

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};
use server::{encode, ImageServer};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";

fn html_mail(id: &str, from: &str, subject: &str, date: &str, html: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n"
    )
    .into_bytes()
}

/// A mail with two pictures of its own, as a mail client sends pasted ones: one with
/// `Content-Disposition: inline`, one (a signature's logo) with only a Content-ID.
fn mail_with_its_own_pictures(id: &str, date: &str) -> Vec<u8> {
    let part = |cid: &str, name: &str, disposition: &str, (w, h): (u32, u32)| {
        let data = base64::engine::general_purpose::STANDARD.encode(server::png(w, h));
        let data: Vec<&str> = data.as_bytes().chunks(76).map(|line| std::str::from_utf8(line).unwrap()).collect();
        format!(
            "--related\r\nContent-Type: image/png; name=\"{name}\"\r\nContent-ID: <{cid}>\r\n{disposition}Content-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            data.join("\r\n")
        )
    };
    let html = r#"<p>The screenshot you asked for.</p><p><img src="cid:shot@example.test" alt="shot"></p><p>Dee</p><p><img src="cid:logo@example.test" alt="logo"></p>"#;
    format!(
        "From: Dee <dee@example.test>\r\nTo: {USER}\r\nSubject: Pictures D\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"related\"\r\n\r\n--related\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n{}{}--related--\r\n",
        part("shot@example.test", "shot.png", "Content-Disposition: inline; filename=\"shot.png\"\r\n", (200, 150)),
        part("logo@example.test", "logo.png", "", (120, 90)),
    )
    .into_bytes()
}

#[test]
fn remote_pictures_load_as_in_the_app() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("remote-images-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let pictures = Arc::new(servers.block_on(ImageServer::start()));
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, format!("{}\n{}", tls.ca_pem, pictures.ca_pem)).unwrap();

    let https = |path: &str| pictures.url(path).to_string();
    let plain = format!("http://{}/png/10x10/a-plain", pictures.plain_addr);
    // A: a 300×200 picture held until the first layout (no size given, so it takes a line), a lazy
    // one, a CSS background, one over plain http, one redirected to plain http, and a tracker
    // pixel.
    let a = format!(
        r#"<div style="font-family:-apple-system,sans-serif"><p>Pictures for the quarter.</p>
<p><img src="{big}" alt="chart"></p>
<p><img src="{lazy}" loading="lazy" alt="logo"></p>
<div style="width:40px;height:40px;background-image:url({back})"></div>
<p><img src="{plain}" alt="plain"></p>
<p><img src="{redirect}" alt="moved"></p>
<img src="{pixel}" width="1" height="1" alt="">
<p>Thanks.</p></div>"#,
        big = https("/png/300x200/a-big?hold=a-big"),
        lazy = https("/png/120x80/a-lazy"),
        back = https("/png/40x40/a-back"),
        redirect = https(&format!("/redirect?to={}", encode(&format!("http://{}/png/10x10/a-redirected", pictures.plain_addr)))),
        pixel = https("/png/1x1/a-pixel"),
    );
    let b = format!(
        r#"<div style="font-family:-apple-system,sans-serif"><p>Two photos from the trip.</p>
<p><img src="{one}" alt="one"></p><p><img src="{two}" alt="two"></p></div>"#,
        one = https("/png/200x150/b-one"),
        two = https("/png/160x120/b-two"),
    );
    let now = chrono::Utc::now().to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 31),
        ImapFolder::new("Sent", r"\Sent", 32),
        ImapFolder::new("Drafts", r"\Drafts", 33),
        ImapFolder::new("Trash", r"\Trash", 34),
        ImapFolder::new("Junk", r"\Junk", 35),
    ];
    folders[0].add(html_mail("pictures-a@example.test", "Alice <alice@example.test>", "Pictures A", &now, &a), &[]);
    folders[0].add(html_mail("pictures-b@example.test", "Bea <bea@example.test>", "Pictures B", &now, &b), &[]);
    // C's picture comes in 1x and 2x: the app asks for the one for its display, as WebKit.
    let c = format!(
        r#"<p>One more.</p><p><img src="{one}" srcset="{one} 1x, {two} 2x" alt="c"></p>"#,
        one = https("/png/220x110/c-one"),
        two = https("/png/440x220/c-two"),
    );
    folders[0].add(html_mail("pictures-c@example.test", "Cy <cy@example.test>", "Pictures C", &now, &c), &[]);
    folders[0].add(mail_with_its_own_pictures("pictures-d@example.test", &now), &[]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", &format!("images-e2e:{}:{}", imap.addr.port(), smtp.addr.port())])
        .env("SSL_CERT_FILE", &ca)
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines) = (child.stdout.take().unwrap(), lines.clone());
        let pictures = pictures.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                if line == "[images-e2e] release a-big" {
                    pictures.release("a-big");
                }
                lines.lock().unwrap().push(line);
            }
        })
    };
    let started = Instant::now();
    let status = loop {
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
    assert!(status.success() && lines.iter().any(|l| l == "[images-e2e] PASS"), "{status}: {lines:#?}");

    let metrics = lines.iter().find_map(|s| s.strip_prefix("[images-e2e] metrics ")).expect("image metrics");
    let (requests, first, last, before, after): (usize, usize, usize, f32, f32) = serde_json::from_str(metrics).expect("counts and heights");
    use std::io::Write as _;
    let _ = writeln!(std::io::stdout(), "[images-e2e] answers {first}/{requests} -> {last}/{requests}, height {before} -> {after}");

    let seen = pictures.seen();
    let paths: Vec<&str> = seen.iter().map(|s| s.path.as_str()).collect();
    println!("picture server saw: {paths:?}");
    let count = |p: &str| seen.iter().filter(|s| s.path.starts_with(p)).count();
    // A's pictures: shown twice (by default, then after the setting was switched off again),
    // never while blocked (with the setting on, and when opened again between B's).
    for path in ["/png/300x200/a-big", "/png/120x80/a-lazy", "/png/40x40/a-back", "/redirect"] {
        assert_eq!(count(path), 2, "{path}: {paths:?}");
    }
    // B's: only once, after 显示这封邮件的图片. C's once, opened with the setting off.
    assert_eq!(count("/png/200x150/b-one"), 1, "{paths:?}");
    assert_eq!(count("/png/160x120/b-two"), 1, "{paths:?}");
    let scale: f32 = lines
        .iter()
        .find_map(|l| l.strip_prefix("[images-e2e] display scale: "))
        .and_then(|s| s.parse().ok())
        .expect("the app said its display scale");
    let (c_wanted, c_not) = if scale >= 2.0 { ("/png/440x220/c-two", "/png/220x110/c-one") } else { ("/png/220x110/c-one", "/png/440x220/c-two") };
    assert_eq!(count(c_wanted), 1, "at {scale}x: {paths:?}");
    assert_eq!(count(c_not), 0, "at {scale}x: {paths:?}");
    // Never the tracker pixel. Over plain http only the picture whose address is http (on a
    // port of its own, so asked for as it is), as often as A's others, and never the one an
    // https address redirected there.
    assert_eq!(count("/png/1x1/a-pixel"), 0, "{paths:?}");
    let plain_seen = pictures.plain_seen();
    let plain_paths: Vec<&str> = plain_seen.iter().map(|s| s.path.as_str()).collect();
    println!("plain http saw: {plain_paths:?}");
    assert_eq!(plain_paths, ["/png/10x10/a-plain", "/png/10x10/a-plain"], "plain http");
    for s in seen.iter().chain(&plain_seen) {
        for header in ["cookie", "referer", "authorization", "origin", "accept-language"] {
            assert!(s.header(header).is_none(), "{} sent {header}: {:?}", s.path, s.headers);
        }
        assert!(s.header("accept").is_some_and(|a| a.starts_with("image/")), "{:?}", s.headers);
        assert_eq!(s.header("user-agent"), Some(waftmail_remote_images::USER_AGENT));
    }
    let _ = std::fs::remove_dir_all(&root);
}
