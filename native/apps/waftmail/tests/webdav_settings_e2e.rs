//! Settings › 账号 → WebDAV 同步 used end to end in the native window (`--demo
//! settings-webdav-e2e`, src/app/settings/webdav/e2e.rs) against a loopback WebDAV server with
//! a certificate it made itself (the core's tests/support/mock_webdav.rs), on a seeded,
//! isolated data directory with the in-memory credential store: the home device's certificate
//! shown and trusted, a password the server refuses, the right one, the preview, 开始同步,
//! 立即同步, the mail credential backup refused for a mailbox this run never signed in to, a
//! malformed recovery key, and 断开连接.
//!
//! The test checks what the card showed after each step, what the server holds (the
//! encrypted accounts file, no plain text), and that no secret reached the app's output, its
//! data directory or anything the server was sent outside the login header.

#[path = "../../../crates/waftmail-core/tests/support/mock_webdav.rs"]
#[allow(dead_code)]
mod mock_webdav;

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use mock_webdav::MockWebDav;

const USER: &str = "waft-e2e-user";
const PASSWORD: &str = "dav-app-password-0d1f";
const WRONG: &str = "dav-wrong-password-9a2c";
const PASSPHRASE: &str = "sync passphrase for the e2e 41c7";

fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() { files(&path, out) } else { out.push(path) }
    }
}

#[test]
fn the_webdav_card_connects_syncs_and_disconnects_through_its_own_buttons() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("webdav-settings-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let server = runtime.block_on(MockWebDav::start(USER, PASSWORD));

    let data = root.join("data");
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(&data)
        .args(["--seed", "--lang", "zh-CN", "--size", "1280x820", "--demo", "settings-webdav-e2e"])
        .env("WAFT_WEBDAV_E2E_URL", &server.url)
        .env("WAFT_WEBDAV_E2E_USER", USER)
        .env("WAFT_WEBDAV_E2E_PASSWORD", PASSWORD)
        .env("WAFT_WEBDAV_E2E_WRONG", WRONG)
        .env("WAFT_WEBDAV_E2E_PASSPHRASE", PASSPHRASE)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .env("RUST_LOG", "debug")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the app");
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let reader = std::thread::spawn(move || BufReader::new(stdout).lines().map_while(Result::ok).inspect(|l| println!("{l}")).collect::<Vec<_>>());
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let output = reader.join().unwrap();
    let errors = errors.join().unwrap();
    let lines: Vec<&String> = output.iter().filter(|l| l.starts_with("settings-webdav-e2e:")).collect();
    assert!(
        status.success() && lines.last().map(|l| l.as_str()) == Some("settings-webdav-e2e: done"),
        "{status}: {lines:#?}\n{errors}"
    );
    assert!(!lines.iter().any(|l| l.contains("timed out")), "{lines:#?}");
    let step = |name: &str| -> &str {
        let prefix = format!("settings-webdav-e2e: {name}: ");
        lines.iter().find_map(|l| l.strip_prefix(&prefix)).unwrap_or_else(|| panic!("no step {name}: {lines:#?}"))
    };

    // A fresh data directory: not connected, the seeded mailboxes listed.
    let opened = step("opened");
    assert!(opened.starts_with("connected=false accounts=0 synced=false expanded=false busy=false error=None"), "{opened}");
    assert!(opened.contains("mailboxes=alex.chen@example.test,alex@lumen.example"), "{opened}");

    // 连接 opens the form below the fold; the page scrolls as `scrollIntoView({ block:
    // "nearest" })` does with the row's `scroll-mb-6`: just far enough that 24 px below the
    // 连接并预览 row meets the bottom of the page's box. Not to the end of the page (the card's
    // and the page's padding stay below).
    assert_eq!(step("before 连接"), "offset=0.00");
    assert!(step("连接").contains("expanded=true"));
    let scrolled = step("scrolled");
    let value = |name: &str| -> f32 {
        let field = scrolled.split(' ').find_map(|f| f.strip_prefix(&format!("{name}="))).unwrap_or_else(|| panic!("{scrolled}"));
        field.parse().unwrap_or_else(|_| panic!("{scrolled}"))
    };
    let (offset, max, gap) = (value("offset"), value("max"), value("gap"));
    assert!(offset > 0.0, "{scrolled}");
    assert!(gap.abs() <= 0.5, "the row's margin doesn't meet the bottom: {scrolled}");
    assert!(max - offset > 8.0, "scrolled to the end, not to the row: {scrolled}");

    // 连接并预览 on the loopback device: its own certificate is shown for review, with the
    // fingerprint the server really has.
    let certificate = step("连接并预览");
    assert!(certificate.contains(&format!("certificate=Some(\"127.0.0.1 {}\")", server.fingerprint)), "{certificate}");
    assert!(certificate.contains("error=None"), "{certificate}");

    // 信任并连接 with the wrong password: the server's refusal, as the app words it.
    let refused = step("信任并连接 with the wrong password");
    assert!(refused.contains("error=Some(\"WebDAV 登录失败或没有文件夹权限\")"), "{refused}");
    assert!(refused.contains("preview=None"), "{refused}");

    // The right password, the trusted certificate still pinned: what connecting would do.
    let preview = step("the right password");
    assert!(preview.contains("error=None"), "{preview}");
    assert!(preview.contains("alex@lumen.example=Upload") && preview.contains("alex.chen@example.test=Upload"), "{preview}");

    // 开始同步: connected, the form folded, both mailboxes in the folder.
    let synced = step("开始同步");
    assert!(synced.starts_with("connected=true accounts=2 synced=true expanded=false busy=false error=None"), "{synced}");
    assert!(synced.contains("preview=None"), "{synced}");
    {
        let state = server.state();
        let file = state.file("waftmail-accounts.v1.enc").expect("the accounts file on the server");
        assert!(file.starts_with(b"WAFTDAV1"), "the desktop's format");
        for plain in ["alex@lumen.example", "alex.chen@example.test", PASSWORD, PASSPHRASE] {
            assert!(!file.windows(plain.len()).any(|w| w == plain.as_bytes()), "{plain} in plain text on the server");
        }
    }

    // 立即同步: nothing changed, nothing to decide.
    let again = step("立即同步");
    assert!(again.starts_with("connected=true accounts=2 synced=true"), "{again}");
    assert!(again.contains("error=None") && again.contains("preview=None") && again.contains("issue=None"), "{again}");

    // 凭据同步 for the work mailbox, 下一步: no backup on WebDAV yet, so a new one is staged
    // with a new recovery key, shown once.
    let backup = step("凭据同步 下一步");
    assert!(backup.contains("credential_step=Some(Backup)") && backup.contains("credential_error=None"), "{backup}");
    assert_eq!(step("recovery key"), "shown=true well_formed=true");
    // 同步所选凭据 reads the mailbox password: the sample mailbox never signed in, so there is
    // none, and nothing is uploaded.
    let confirm = step("同步所选凭据");
    assert!(confirm.contains("credential_error=Some(\"所选邮箱需要先登录，再开启凭据同步\")"), "{confirm}");
    assert!(confirm.contains("credentials_enabled=Some(false)"), "{confirm}");
    assert!(server.state().file("waftmail-credentials.v1.enc").is_none());

    // 恢复邮箱登录 with something that isn't a recovery key.
    let unlock = step("恢复邮箱登录 with a malformed key");
    assert!(
        unlock.contains("credential_error=Some(\"恢复密钥格式无效\")") || unlock.contains("credential_error=Some(\"未找到邮箱凭据备份\")"),
        "{unlock}"
    );

    // 确认断开: not connected; the mailboxes and the file in the folder stay.
    let gone = step("确认断开");
    assert!(gone.starts_with("connected=false"), "{gone}");
    assert!(gone.contains("mailboxes=alex.chen@example.test,alex@lumen.example"), "{gone}");
    assert!(server.state().file("waftmail-accounts.v1.enc").is_some());

    // No secret in what the app printed, in its data directory, or in any request the server
    // got outside the Authorization header.
    let secrets = [PASSWORD, WRONG, PASSPHRASE];
    for secret in secrets {
        assert!(!output.iter().any(|l| l.contains(secret)), "{secret} printed");
        assert!(!errors.contains(secret), "{secret} logged");
    }
    // Nor the recovery key the app made (all of them begin with "wv1-").
    assert!(!output.iter().any(|l| l.contains("wv1-")) && !errors.contains("wv1-"), "a recovery key printed");
    let mut stored = Vec::new();
    files(&data, &mut stored);
    assert!(!stored.is_empty());
    for path in stored {
        let bytes = std::fs::read(&path).unwrap();
        for secret in secrets {
            assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "{secret} stored in {}", path.display());
        }
    }
    let state = server.state();
    assert!(state.log.len() >= 8, "{} requests", state.log.len());
    for request in &state.log {
        let head: String = request.head.lines().filter(|l| !l.to_ascii_lowercase().starts_with("authorization:")).collect::<Vec<_>>().join("\n");
        for secret in secrets {
            assert!(!head.contains(secret) && !request.body.windows(secret.len()).any(|w| w == secret.as_bytes()), "{secret} sent");
        }
    }
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}
