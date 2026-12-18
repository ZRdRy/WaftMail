"""Old-client proof on a disposable, offline Linux VM. Never writes a release record."""
import json
import os
from contextlib import ExitStack
from pathlib import Path
import secrets
import socket
import subprocess
import sys

import psutil
from gi.repository import Gio, GLib

SCRIPTS = Path(__file__).resolve().parent
sys.path[:0] = [str(SCRIPTS), str(SCRIPTS.parent)]
from released_ui import StageError, installed_window, require, until
from candidate_mail import USERS
from candidate_sync import check_runner, prepare_secret_service, read
from mail_profile import ACCOUNTS, SERVICE, PasswordMail, check_profiles, first_sync
from candidate_tls import loopback_tls
from profile_evidence import fixtures, snapshot as specimen_snapshot
from auth_only import LoginOnly, refusal
from interrupted_fetch import InterruptedMail
import mounted
import faults

phase = "isolation"
APPIMAGE = os.environ.get("WAFT_DELIVERY") == "AppImage"
RECOVERY = os.environ.get("WAFT_FAULTS") == "1"
TRANSFER = os.environ.get("WAFT_FAULTS") == "2"
CHECK_SENDER = TRANSFER and os.environ.get("WAFT_INBOX_ONLY") != "1"
DRAFT = os.environ.get("WAFT_FAULTS") == "4"
if DRAFT:
    from ui_draft import snapshot, save_linux
else:
    snapshot = specimen_snapshot


def stage(name):
    global phase
    phase = name
    print("old-ui step=" + name, flush=True)


def stored(uid=None):
    # Only item references from this private keyring. Do not read any secret or
    # use secret-tool to provision an entry. The restarted Waft must load it.
    attrs = {"service": SERVICE}
    if uid:
        attrs["username"] = uid
    unlocked, locked = Gio.bus_get_sync(Gio.BusType.SESSION).call_sync(
        "org.freedesktop.secrets", "/org/freedesktop/secrets", "org.freedesktop.Secret.Service",
        "SearchItems", GLib.Variant("(a{ss})", (attrs,)), GLib.VariantType.new("(aoao)"),
        Gio.DBusCallFlags.NONE, 5000, None).unpack()
    require(not locked, "locked_entries")
    return set(unlocked)


def installed():
    if APPIMAGE:
        return Path(os.environ["RUNNER_TEMP"]) / "Waft.AppImage"
    listing = subprocess.check_output(["dpkg-query", "-L", "waft"], text=True).splitlines()
    choices = [Path(item) for item in listing if Path(item).parent == Path("/usr/bin")
               and Path(item).is_file()]
    require(len(choices) == 1 and not choices[0].is_symlink(), "installer_entry")
    return choices[0]


def running(binary):
    if APPIMAGE:
        return mounted.match(binary)
    matches = [p for p in psutil.process_iter(["exe", "uids"])
               if p.info["exe"] == str(binary) and p.info["uids"].real == os.getuid()]
    require(len(matches) <= 1, "duplicate_owners")
    return matches[0] if matches else None


def client(binary, db):
    def process():
        proc = running(binary)
        if proc and db.is_file() and any(Path(f.path) == db for f in proc.open_files()):
            return proc
    proc = until(process, "no_db_owner", 40)
    if APPIMAGE:
        print("proof appimage=mounted fuse=1 original_db_handle=1", flush=True)
    until(lambda: subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(proc.pid)],
                                 capture_output=True, timeout=8).returncode == 0, "no_visible_window")
    return proc


def profiles(db, mail):
    return check_profiles(db, mail.port, stored, outgoing=mail.outgoing if CHECK_SENDER else None)


def exercise(binary, db, mail, credentials, smtp):
    original = digest(binary)
    stage("old_first_open")
    challenge = mail.advance()
    with installed_window(binary) as browser:
        first = client(binary, db)
        with read(db) as conn:
            require(conn.execute("SELECT id,provider FROM accounts").fetchall() ==
                    [("demo-waftmail", "demo")], "profile_not_pristine")
        require(not stored(), "nonempty_keyring")
        for n, name in enumerate(ACCOUNTS, start=1):
            stage(f"old_save_{n}")
            if TRANSFER and not CHECK_SENDER and n == 1:
                # Keep the failed sender case explicit. Prove no half-account
                # survives TLS rejection, then opt into receive-only via the UI.
                with refusal(mail.context) as (outgoing, rejected):
                    browser.submit_sender_form(name, credentials[name], mail.port, outgoing)
                    require(rejected.wait(25), "missing_smtp_handshake_refusal")
                    until(lambda: browser.inspect(
                        "document.getElementById('waft-receive-only')?.disabled === false && "
                        "document.getElementById('waft-receive-only')?.checked === false"),
                        "form_not_returned", 10)
                    with read(db) as conn:
                        require(conn.execute("SELECT id,provider FROM accounts").fetchall() ==
                                [("demo-waftmail", "demo")], "partial_profile")
                    require(not stored(), "partial_keyring_entry")
                    with mail.lock:
                        require(mail.auth == {name} and not mail.counts["denied"], "incoming_auth_not_seen")
                print("proof smtp_no_cipher=1 partial_accounts=0 partial_credentials=0", flush=True)
                browser.save_incoming_after_rejection()
            elif smtp and name == ACCOUNTS[0]:
                browser.add_login_only_fixture(name, credentials[name], mail.port, smtp.port)
                require(smtp.success.is_set() and not smtp.failure.is_set(), "old_authentication")
            else:
                browser.add_receive_only(name, credentials[name], mail.port)
        stage("old_first_sync")
        accounts = profiles(db, mail)
        sync = first_sync(db, mail, accounts, challenge, first)
        if DRAFT:
            stage("old_editor")
            baseline = save_linux(browser, db, accounts)
            if APPIMAGE:
                token = json.loads(baseline[0][1])["attachments"][0]["stagedId"]
                old_mount = mounted.draft_volume(first, db, token)
    stage("stop")
    until(lambda: not running(binary), "old_process_still_live", 25)
    sync.persisted()
    if DRAFT:
        if APPIMAGE:
            mounted.after_unmount(old_mount)
        require(snapshot(db) == baseline, "changed_at_old_exit")
    else:
        fixtures(db, sync.owner)
        baseline = snapshot(db)
    sync.advance()
    # Start the installed application without automation or a WebDriver.
    stage("old_cold_start")
    with psutil.Popen([str(binary)], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                      stderr=subprocess.DEVNULL) as proc:
        try:
            current = client(binary, db)
            require(current.pid == proc.pid and first.pid != proc.pid, "reused_process")
            sync.wait(current, "old_cold")
            require(profiles(db, mail) == accounts, "accounts_changed")
        finally:
            if proc.is_running():
                proc.terminate()
                proc.wait(timeout=15)
    until(lambda: not running(binary), "second_process_still_live")
    sync.persisted()
    require(sync.phases == 2 and not sync.pending and len(sync.messages) == 4, "missing_challenge")
    require(profiles(db, mail) == accounts, "entries_after_stop")
    require(baseline == snapshot(db), "old_draft_changed")
    print(f"old-ui ui_saved=2 secret_service=2 receive_only={1 if smtp else 2} cold_synced=2 indexed=4", flush=True)
    switch("upgrade", binary)
    current = installed()
    require(current == binary and digest(current) != original, "unexpected_new_executable")
    if not APPIMAGE:
        subprocess.run(["sh", "native/scripts/ci/check-release-binary.sh", "--packaged", "--identity",
                        "production", str(current)], check=True, capture_output=True, timeout=40)
    probe(current, db, sync, baseline, "gpui_first", force=True)
    if TRANSFER:
        probe(current, db, sync, baseline, "partial_recovered", advance=False)
    if RECOVERY:
        stage("space_exhausted")
        faults.capacity_probe(current, db)
        sync.persisted()
        require(snapshot(db) == baseline and profiles(db, mail) == accounts, "changed_on_disk_full")
    probe(current, db, sync, baseline, "gpui_reopen")
    if RECOVERY:
        stage("vault_offline")
        sync.advance()
        faults.credentials_probe(current, db, sync, client)
        sync.persisted()
        require(snapshot(db) == baseline and profiles(db, mail) == accounts, "changed_while_locked")
        probe(current, db, sync, baseline, "vault_restored", advance=False)
    switch("rollback", current)
    previous = installed()
    require(previous == binary and digest(previous) == original, "old_bytes_not_restored")
    probe(previous, db, sync, baseline, "old_rollback")
    count = 6 if RECOVERY else 5
    require(sync.phases == count and not sync.pending and len(sync.messages) == count * 2, "incomplete_handover")
    return len(sync.messages)


def digest(binary):
    return mounted.checksum(binary)


def switch(name, current):
    stage(name)
    require(not running(current), "app_still_running")
    work = Path(os.environ["RUNNER_TEMP"])
    if APPIMAGE:
        mounted.place(current, work / {"upgrade": "incoming.AppImage", "rollback": "original.AppImage"}[name])
        print(f"proof appimage={name} bytes_checked=1", flush=True)
        return
    (work / (name + "-request")).touch(exist_ok=False)
    until((work / (name + "-done")).is_dir, "package_switch", 65)


def probe(binary, db, sync, baseline, name, force=False, advance=True):
    stage(name)
    require(snapshot(db) == baseline, "profile_changed_while_stopped")
    if advance:
        sync.advance()
    if TRANSFER and force:
        sync.mail.begin_transfer(sync)
    with psutil.Popen([str(binary)], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                      stderr=subprocess.DEVNULL) as proc:
        try:
            current = client(binary, db)
            require(current.pid == proc.pid, "not_the_installed_process")
            if APPIMAGE and name == "gpui_first":
                mounted.verify_mounted(current)
            if TRANSFER and force:
                sync.mail.interrupt(proc, sync, baseline)
            else:
                sync.wait(current, name)
            require(profiles(db, sync.mail) == sync.accounts, "profile_reconfigured")
            if RECOVERY and name == "gpui_reopen":
                faults.second_open(binary, db, current)
            if force and not TRANSFER:
                proc.kill()
                require(proc.wait(timeout=15) == -9, "no_forced_exit")
        finally:
            if proc.is_running():
                proc.terminate()
                proc.wait(timeout=15)
    until(lambda: not running(binary), "process_not_stopped")
    sync.persisted()
    require(snapshot(db) == baseline, "local_data_changed")
    if DRAFT:
        print(f"proof editor_snapshot={name} unchanged=1 staged=1 recipients=0", flush=True)
    else:
        print(f"upgrade phase={name} accounts=2 unchanged=1 drafts=1 uncertain=1 attachment_copies=2 "
              f"forced={int(force)}", flush=True)


def run():
    check_runner()
    require(os.getuid() != 0 and {n for _, n in socket.if_nameindex()} == {"lo"}
            and os.environ.get("WAFT_X11_SESSION") == "1", "nonprivate_session")
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    require(root.name.startswith("waft-private.") and Path.home().resolve() == root / "home"
            and Path(os.environ["XDG_DATA_HOME"]).resolve() == root / "data"
            and Path(os.environ["XDG_RUNTIME_DIR"]).resolve() == root / "runtime", "wrong_directories")
    db = root / "data" / SERVICE / "waftmail.sqlite"
    require(not db.parent.exists(), "profile_exists")
    require(os.environ.get("WAFT_DELIVERY") in ("AppImage", "deb"), "unknown_path")
    stage("installed_owner_check")
    binary = installed()
    require(not running(binary), "preexisting_app")
    if APPIMAGE:
        stage("place_released_image")
        require(not binary.exists(), "existing_image")
        mounted.place(binary, root / "original.AppImage")
    stage("private_keyring")
    prepare_secret_service()
    credentials = {name: secrets.token_hex(16) for name in USERS}
    server = InterruptedMail if TRANSFER else PasswordMail
    with loopback_tls() as tls, server(tls, credentials) as mail, ExitStack() as stack:
        try:
            smtp = None
            if CHECK_SENDER:
                smtp = stack.enter_context(LoginOnly(tls, ACCOUNTS[0], credentials[ACCOUNTS[0]]))
                mail.outgoing = smtp.port
            elif TRANSFER:
                print("proof transfer_receive_only=2 smtp=unverified", flush=True)
            indexed = exercise(binary, db, mail, credentials, smtp)
        finally:
            print("old-ui transport", mail.summary(), flush=True)
    package = "candidate" if os.environ.get("WAFT_CANDIDATE_UI") == "1" else "inspection"
    print(f"old-ui release=0.4.8 {os.environ['WAFT_DELIVERY']}={package} rollback=0.4.8 indexed={indexed} profiles=2 "
          f"oauth=unverified smtp={'old_auth_only' if CHECK_SENDER else 'unverified'} release_gate=unchanged",
          flush=True)


if __name__ == "__main__":
    try:
        run()
    except Exception as error:
        # No WebDriver payloads, account metadata, subprocess output or stack traces.
        reason = str(error) if type(error) is StageError else type(error).__name__
        print(f"old-ui failed step={phase} reason={reason}", flush=True)
        sys.exit(1)
