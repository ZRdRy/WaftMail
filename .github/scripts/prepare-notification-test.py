"""Instrument the GPUI preview in a disposable GitHub-hosted checkout only."""
import os
from pathlib import Path
from shutil import copyfile

if (os.environ.get("GITHUB_ACTIONS"), os.environ.get("RUNNER_ENVIRONMENT")) != ("true", "github-hosted"):
    raise SystemExit("Only a disposable hosted runner may build the notification fixture")
if Path.cwd().resolve() != Path(os.environ["GITHUB_WORKSPACE"]).resolve():
    raise SystemExit("Not the disposable checkout")


def replace_once(path, old, new):
    file = Path(path)
    source = file.read_text(encoding="utf-8")
    if source.count(old) != 1:
        raise ValueError(f"Expected one insertion point in {path}: {old}")
    file.write_text(source.replace(old, new), encoding="utf-8")


# The native core compiles the shared sync implementation directly. Substitute only the
# synthetic account's password and its IMAP transport. Keep the real parser and events.
sync = "src-tauri/src/mail/sync.rs"
replace_once(sync, "let mut secret = load_secret(account_id)?;\n        // 1. Drain",
             "let mut secret = if account_id == crate::notification_desktop::ACCOUNT { crate::notification_desktop::secret() } "
             "else { load_secret(account_id)? };\n        // 1. Drain")
anchor = "    let (credential, is_oauth) = if let Some(password) = &secret.password {"
replace_once(sync, anchor,
             "    if account.id == crate::notification_desktop::ACCOUNT {\n"
             "        let count = crate::notification_desktop::MESSAGES.load(std::sync::atomic::Ordering::SeqCst);\n"
             "        return Ok(crate::notification_inbox::session(count, true).await.0);\n    }\n" + anchor)
core = Path("native/crates/waftmail-core/src")
copyfile("tests/native/notification_inbox.rs", core / "notification_inbox.rs")
copyfile(".github/scripts/notification-gpui-core.rs", core / "notification_desktop.rs")
with (core / "lib.rs").open("a", encoding="utf-8") as lib:
    lib.write("\nmod notification_inbox;\npub mod notification_desktop;\n")

app = Path("native/apps/waftmail/src")
copyfile(".github/scripts/notification-gpui.rs", app / "system/notification_smoke.rs")
replace_once(app / "main.rs", "let mut data_dir: Option<PathBuf> = None;",
             'let mut data_dir = Some(PathBuf::from(env!("WAFT_NOTIFICATION_SMOKE_DIR")).join("client"));')
replace_once(app / "app/mail.rs", "MailOptions { credentials, ..MailOptions::default() }",
             "MailOptions { credentials, background_sync: false, deliver_outbox: false }")
replace_once(app / "system/mod.rs", "pub mod notify;", "pub mod notify;\nmod notification_smoke;")
anchor = "    notify::follow_activation(window, view, cx);"
replace_once(app / "system/mod.rs", anchor, anchor + "\n    notification_smoke::start(cx);")
anchor = "        notifier.deliver("
replace_once(app / "system/notify.rs", anchor,
             "        super::notification_smoke::requested();\n" + anchor)
anchor = "    fn IsIconic(hwnd: isize) -> i32;"
replace_once(app / "system/window.rs", anchor, anchor.replace("fn ", "pub(super) fn "))

# Keep the actual UI, banner and sound checks. Point the observer at the isolated app.
for script in ("observe-notification.py", "notification-windows-session.ps1", "notification-windows-control.ps1"):
    path = Path(".github/scripts") / script
    source = path.read_text(encoding="utf-8")
    if "app.waftmail.desktop" not in source:
        raise ValueError(f"Missing notification identity in {script}")
    source = source.replace("app.waftmail.desktop", "app.waft.native")
    source = source.replace("/Applications/Waft.app", "/Applications/Waft Native.app")
    source = source.replace(r"WaftAcceptance\Waft.exe", r"WaftAcceptance\waftmail-native.exe")
    path.write_text(source, encoding="utf-8")
