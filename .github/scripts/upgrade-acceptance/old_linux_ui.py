"""Old-client proof on a disposable, offline Linux VM. Never writes a release record."""
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess
import sys

import psutil
from gi.repository import Gio, GLib

SCRIPTS = Path(__file__).resolve().parent
sys.path[:0] = [str(SCRIPTS), str(SCRIPTS.parent)]
from released_ui import StageError, installed_window, require, until
from candidate_mail import MailServer, USERS
from candidate_sync import Sync, check_runner, prepare_secret_service, read
from candidate_tls import loopback_tls
from profile_evidence import fixtures, snapshot
import mounted
import faults

SERVICE = "app.waftmail.desktop"
ACCOUNTS = ("password@waft.invalid", "appcode@waft.invalid")
phase = "isolation"
APPIMAGE = os.environ.get("WAFT_DELIVERY") == "AppImage"
RECOVERY = os.environ.get("WAFT_FAULTS") == "1"


def stage(name):
    global phase
    phase = name
    print("old-ui step=" + name, flush=True)


class PasswordMail(MailServer):
    """The third fixture identity may never authenticate in this test."""
    def advance(self):
        subjects = super().advance()
        return {name: subjects[name] for name in ACCOUNTS}

    def ready(self):
        with self.lock:
            return self.auth == self.fetch == set(ACCOUNTS) and not self.counts["denied"]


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


def profiles(db, port):
    with read(db) as conn:
        rows = conn.execute("SELECT id,email,provider,auth_method,needs_reauth,server_config_json "
                            "FROM accounts WHERE provider!='demo'").fetchall()
        require(conn.execute("PRAGMA quick_check").fetchall() == [("ok",)], "sqlite_integrity")
    identities = {}
    items = set()
    for uid, name, provider, method, needs_login, config in rows:
        require(name in ACCOUNTS and name not in identities and re.fullmatch(r"acc-[0-9a-f-]{36}", uid)
                and method == "password" and provider == "customImap" and not needs_login, "profile_identity")
        settings = json.loads(config)
        require(settings["imapHost"] == "127.0.0.1" and settings["imapPort"] == port
                and settings["imapTls"] is True and settings["receiveOnly"] is True
                and "pop3" not in settings and settings["smtpHost"] == "" and settings["smtpPort"] == 0
                and settings["smtpTls"] == "", "profile_endpoints")
        refs = stored(uid)
        require(len(refs) == 1 and items.isdisjoint(refs), "missing_separate_vault_entries")
        items.update(refs)
        identities[name] = uid
    require(set(identities) == set(ACCOUNTS) and len(set(identities.values())) == 2, "profile_count")
    require(stored() == items, "unexpected_store_items")
    return identities


def exercise(binary, db, mail, credentials):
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
            browser.add_receive_only(name, credentials[name], mail.port)
        stage("old_first_sync")
        accounts = profiles(db, mail.port)
        sync = Sync(db, mail, accounts)
        sync.before = dict.fromkeys(accounts.values(), 0)
        sync.pending = {(accounts[name], subject) for name, subject in challenge.items()}
        sync.first_inbox = {(uid, subject, f"{uid}:inbox") for uid, subject in sync.pending}
        sync.wait(first, "old_ui")
    stage("stop")
    until(lambda: not running(binary), "old_process_still_live", 25)
    sync.persisted()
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
            require(profiles(db, mail.port) == accounts, "accounts_changed")
        finally:
            if proc.is_running():
                proc.terminate()
                proc.wait(timeout=15)
    until(lambda: not running(binary), "second_process_still_live")
    sync.persisted()
    require(sync.phases == 2 and not sync.pending and len(sync.messages) == 4, "missing_challenge")
    require(profiles(db, mail.port) == accounts, "entries_after_stop")
    require(baseline == snapshot(db), "old_draft_changed")
    print("old-ui ui_saved=2 secret_service=2 receive_only=2 cold_synced=2 indexed=4", flush=True)
    switch("upgrade", binary)
    current = installed()
    require(current == binary and digest(current) != original, "unexpected_new_executable")
    if not APPIMAGE:
        subprocess.run(["sh", "native/scripts/ci/check-release-binary.sh", "--packaged", "--identity",
                        "production", str(current)], check=True, capture_output=True, timeout=40)
    probe(current, db, sync, baseline, "gpui_first", force=True)
    if RECOVERY:
        stage("space_exhausted")
        faults.capacity_probe(current, db)
        sync.persisted()
        require(snapshot(db) == baseline and profiles(db, mail.port) == accounts, "changed_on_disk_full")
    probe(current, db, sync, baseline, "gpui_reopen")
    if RECOVERY:
        stage("vault_offline")
        sync.advance()
        faults.credentials_probe(current, db, sync, client)
        sync.persisted()
        require(snapshot(db) == baseline and profiles(db, mail.port) == accounts, "changed_while_locked")
        probe(current, db, sync, baseline, "vault_restored", advance=False)
    switch("rollback", current)
    previous = installed()
    require(previous == binary and digest(previous) == original, "old_bytes_not_restored")
    probe(previous, db, sync, baseline, "old_rollback")
    count = 6 if RECOVERY else 5
    require(sync.phases == count and not sync.pending and len(sync.messages) == count * 2, "incomplete_handover")
    return len(sync.messages)


def digest(binary):
    with binary.open("rb") as f:
        return hashlib.file_digest(f, "sha256").digest()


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
    with psutil.Popen([str(binary)], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                      stderr=subprocess.DEVNULL) as proc:
        try:
            current = client(binary, db)
            require(current.pid == proc.pid, "not_the_installed_process")
            if APPIMAGE and name == "gpui_first":
                mounted.verify_mounted(current)
            sync.wait(current, name)
            require(profiles(db, sync.mail.port) == sync.accounts, "profile_reconfigured")
            if RECOVERY and name == "gpui_reopen":
                faults.second_open(binary, db, current)
            if force:
                proc.kill()
                require(proc.wait(timeout=15) == -9, "no_forced_exit")
        finally:
            if proc.is_running():
                proc.terminate()
                proc.wait(timeout=15)
    until(lambda: not running(binary), "process_not_stopped")
    sync.persisted()
    require(snapshot(db) == baseline, "local_data_changed")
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
    with loopback_tls() as tls, PasswordMail(tls, credentials) as mail:
        try:
            indexed = exercise(binary, db, mail, credentials)
        finally:
            print("old-ui transport", mail.summary(), flush=True)
    print(f"old-ui release=0.4.8 {os.environ['WAFT_DELIVERY']}=inspection rollback=0.4.8 indexed={indexed} profiles=2 "
          "oauth=unverified smtp=unverified signed=0 release_gate=unchanged", flush=True)


if __name__ == "__main__":
    try:
        run()
    except Exception as error:
        # No WebDriver payloads, account metadata, subprocess output or stack traces.
        reason = str(error) if type(error) is StageError else type(error).__name__
        print(f"old-ui failed step={phase} reason={reason}", flush=True)
        sys.exit(1)
