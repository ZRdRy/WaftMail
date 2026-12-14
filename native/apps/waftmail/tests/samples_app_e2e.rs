//! The sample mailbox leaving once a real one is added (`forgetAccounts` in the app's store,
//! `retire_demo_after_real_account` in its backend): a new data directory holding only the
//! desktop's sample mailbox (`Core::seed_desktop_samples_for_test`, the app's
//! `seed_demo_if_empty`) is opened with `--demo mail-samples-e2e` (src/app/mail/samples_e2e.rs),
//! which shows a sample mailbox on its own with one of its conversations open, adds a real
//! mailbox through 添加邮箱账号 against loopback servers, and checks that the samples are gone
//! from the window with the toast 示例邮件已移除, shown once. This test then checks the
//! database: no sample account or message is left.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1 with a certificate authority
//! made for this run, trusted only by this test build (`SSL_CERT_FILE`, `test-tls-roots`).

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";

#[test]
fn the_samples_leave_with_a_toast_once_a_real_mailbox_is_added() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("samples-app-e2e-{}", uuid::Uuid::new_v4()));
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    // A new install of the desktop: the sample mailbox and nothing else.
    {
        let core = waftmail_core::Core::open(&data).unwrap();
        assert!(core.seed_desktop_samples_for_test().unwrap(), "the samples were not seeded");
        let accounts = core.list_accounts().unwrap();
        assert!(!accounts.is_empty() && accounts.iter().all(|a| a.id.starts_with("demo")), "{accounts:?}");
    }

    let servers = tokio::runtime::Runtime::new().unwrap();
    let now = chrono::Utc::now().to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 21),
        ImapFolder::new("Sent", r"\Sent", 22),
        ImapFolder::new("Drafts", r"\Drafts", 23),
        ImapFolder::new("Trash", r"\Trash", 24),
        ImapFolder::new("Junk", r"\Junk", 25),
        ImapFolder::new("Archive", r"\Archive", 26),
    ];
    folders[0].add(
        format!(
            "From: Alice <alice@example.test>\r\nTo: {USER}\r\nSubject: Welcome to the real mailbox\r\nDate: {now}\r\n\
             Message-ID: <welcome@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello.\r\n"
        )
        .into_bytes(),
        &[],
    );
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(&data)
        .args(["--lang", "zh-CN", "--demo", &format!("mail-samples-e2e:{}:{}", imap.addr.port(), smtp.addr.port())])
        .env("SSL_CERT_FILE", &ca)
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
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            panic!("the run did not finish within three minutes");
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[samples-e2e] PASS"), "the run failed ({status}):\n{}", lines.join("\n"));
    // 示例邮件已移除, shown once, after the mailbox was added.
    let toasts: Vec<&String> = lines.iter().filter(|l| l.starts_with("[samples-e2e] toast: ")).collect();
    let added = toasts.iter().position(|l| l.contains("已添加邮箱"));
    let removed: Vec<usize> = toasts.iter().enumerate().filter(|(_, l)| l.ends_with("示例邮件已移除")).map(|(i, _)| i).collect();
    assert_eq!(removed.len(), 1, "{toasts:?}");
    assert!(added.is_some(), "{toasts:?}");

    // The database: the real mailbox, and nothing of the samples.
    let core = waftmail_core::Core::open(&data).unwrap();
    let accounts = core.list_accounts().unwrap();
    assert_eq!(accounts.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), [USER], "{accounts:?}");
    for role in ["inbox", "sent", "drafts", "archive", "spam", "trash", "starred", "snoozed"] {
        let mut query = waftmail_core::ThreadQuery::role(role);
        query.limit = 10_000;
        let left: Vec<String> =
            core.list_threads(&query).unwrap().into_iter().filter(|t| t.account_id.starts_with("demo")).map(|t| t.id).collect();
        assert!(left.is_empty(), "sample conversations left in {role}: {left:?}");
    }
    std::fs::remove_dir_all(&root).ok();
}
