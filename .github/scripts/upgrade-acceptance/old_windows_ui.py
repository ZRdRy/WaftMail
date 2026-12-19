"""Offline NSIS inspection. UI provisioning, handover and rollback on one disposable VM."""
from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import runpy
import secrets
import subprocess
import sys

import psutil

SCRIPTS = Path(__file__).resolve().parent
sys.path[:0] = [str(SCRIPTS), str(SCRIPTS.parent)]
from candidate_mail import USERS
from candidate_sync import check_runner, read
from candidate_tls import loopback_tls
from mail_profile import ACCOUNTS, SERVICE, PasswordMail, check_profiles, first_sync
from profile_evidence import fixtures, snapshot as specimen_snapshot
from released_ui import StageError, incoming_version, require, until
from windows_view import attached, control_port, offline_checks
from windows_credential import verify_partial
from windows_installer import interrupt_update
from auth_only import LoginOnly
from interrupted_fetch import InterruptedMail

TRANSITION = runpy.run_path(str(SCRIPTS.parent / "gpui-transition.py"))
phase = "isolation"
TRANSFER = os.environ.get("FAULTS") == "2"
INSTALL_FAULT = os.environ.get("FAULTS") == "3"
DRAFT = os.environ.get("FAULTS") == "4"
OFFLINE_UPDATE = os.environ.get("WAFT_OFFLINE_UPDATE") == "1"
if DRAFT:
    from ui_draft import snapshot
    from windows_view import save_draft
else:
    snapshot = specimen_snapshot


def stage(name):
    global phase
    phase = name
    print("old-ui step=" + name, flush=True)


def stored(uid=None):
    # Never decrypt the files or seed a credential. Only the installed
    # client can prove decryption by completing a fresh IMAP login.
    folder = Path(os.environ["LOCALAPPDATA"]) / SERVICE / "account-secrets"
    expected = hashlib.sha256(uid.encode("ascii")).hexdigest() + ".bin" if uid else None
    if not folder.exists():
        return set()
    require(folder.is_dir() and not folder.is_symlink() and not folder.is_junction(), "vault_location")
    entries = set()
    for path in folder.iterdir():
        require(path.is_file() and not path.is_symlink() and path.suffix == ".bin"
                and path.stat().st_size > 0, "vault_contents")
        if not expected or path.name == expected:
            entries.add(path.name)
    return entries


def active(binary):
    matches = [p for p in psutil.process_iter(["exe"]) if p.info["exe"] and Path(p.info["exe"]) == binary]
    require(len(matches) <= 1, "duplicate_processes")
    return matches[0] if matches else None


def opened(proc, db):
    require(proc.is_running(), "unexpected_exit")
    return (db.is_file() and TRANSITION["window"](proc.pid)
            and any(Path(file.path) == db for file in proc.open_files()))


@contextmanager
def session(binary, db, restarted=False):
    if restarted:
        proc = until(lambda: active(binary), "nsis_not_restarted", 75)
    else:
        require(not active(binary), "previous_process")
        proc = psutil.Popen([str(binary)], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL)
    try:
        until(lambda: opened(proc, db), "no_db_owner", 75)
        require(active(binary).pid == proc.pid, "wrong_owner")
        yield proc
    finally:
        if proc.is_running():
            proc.terminate()
        proc.wait(timeout=20)
    until(lambda: not active(binary), "not_stopped")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def old_install(setup, directory):
    subprocess.run(f'"{setup}" /S /D={directory}', check=True, timeout=150, capture_output=True)
    require((directory / "Waft.exe").is_file() and (directory / "uninstall.exe").is_file(), "install")
    return TRANSITION["nsis_language"]("0.4.8")


def observe(binary, db, sync, baseline, name, outgoing, restarted=False):
    stage(name)
    if not restarted and name != "partial_recovered":
        sync.advance()
    with session(binary, db, restarted) as current:
        if TRANSFER and restarted:
            require(opened(current, db), "lost_window_or_database")
            sync.mail.interrupt(current, sync, baseline)
        else:
            sync.wait(current, name)
            require(opened(current, db), "lost_window_or_database")
        require(check_profiles(db, sync.mail.port, stored, outgoing=outgoing) == sync.accounts, "accounts_changed")
        if name == "gpui_reopen" and not (TRANSFER or DRAFT):
            second = subprocess.run([str(binary)], stdin=subprocess.DEVNULL, capture_output=True, timeout=16)
            require(second.returncode == 0 and opened(current, db) and active(binary).pid == current.pid,
                    "second_launch")
            print("proof duplicate_exit=0 original_db_owner=1", flush=True)
        if restarted and not TRANSFER:
            current.kill()
            current.wait(timeout=20)
    sync.persisted()
    require(snapshot(db) == baseline, "changed_after_stop")
    if DRAFT:
        print(f"proof editor_snapshot={name} unchanged=1 staged=1 recipients=0", flush=True)
    else:
        print(f"upgrade phase={name} accounts=2 unchanged=1 drafts=1 uncertain=1 attachment_copies=2 "
              f"forced={int(restarted)}", flush=True)


def exercise(root, binary, db, mail, passwords, language, smtp):
    stage("old_first_open")
    original = digest(binary)
    challenge = mail.advance()
    with control_port() as port, session(binary, db) as first:
        with read(db) as conn:
            require(conn.execute("SELECT id,provider FROM accounts").fetchall() ==
                    [("demo-waftmail", "demo")], "profile_not_pristine")
        require(not stored(), "preexisting_credentials")
        with attached(port, first) as browser:
            sender, receiver = ACCOUNTS
            stage("old_save_login_capable")
            browser.add_login_only_fixture(sender, passwords[sender], mail.port, smtp.port)
            require(smtp.success.is_set() and not smtp.failure.is_set(), "old_authentication")
            stage("old_save_receive_only")
            browser.add_receive_only(receiver, passwords[receiver], mail.port)
            stage("old_first_sync")
            accounts = check_profiles(db, mail.port, stored, outgoing=smtp.port)
            sync = first_sync(db, mail, accounts, challenge, first)
            if DRAFT:
                stage("old_editor")
                baseline = save_draft(browser, port, first, db, accounts)
    sync.persisted()
    if DRAFT:
        require(snapshot(db) == baseline, "changed_at_old_exit")
    else:
        fixtures(db, sync.owner)
        baseline = snapshot(db)
    if OFFLINE_UPDATE:
        require(not (TRANSFER or INSTALL_FAULT or DRAFT) and not (root / "inspected").exists(),
                "invalid_offline_case")
        stage("old_update_cold")
        file_id = db.stat()
        sync.advance()
        with control_port() as port, session(binary, db) as current:
            sync.wait(current, "old_update_cold")
            require(snapshot(db) == baseline and opened(current, db), "not_ready_for_update")
            stage("update_offline")
            with attached(port, current) as browser:
                offline_checks(browser)
            require(opened(current, db) and active(binary).pid == current.pid, "updater_restarted")
            require(check_profiles(db, mail.port, stored, outgoing=smtp.port) == accounts, "updated_accounts")
        sync.persisted()
        require(snapshot(db) == baseline and digest(binary) == original
                and TRANSITION["nsis_language"]("0.4.8") == language, "changed_during_check")
        observe(binary, db, sync, baseline, "old_after_checks", smtp.port)
        require(os.path.samestat(file_id, db.stat()) and not sync.pending and sync.phases == 3
                and len(sync.messages) == 6 and digest(binary) == original, "post_check_reopen")
        return
    observe(binary, db, sync, baseline, "old_cold", smtp.port)
    print("old-ui ui_saved=2 dpapi_files=2 receive_only=1 cold_synced=2 indexed=4", flush=True)
    if INSTALL_FAULT:
        stage("interrupt_passive_install")
        require(not active(binary), "old_process_still_live")
        interrupt_update(root / "inspected" / f"Waft_{incoming_version()}_x64-setup.exe", binary)
        require(not active(binary) and digest(binary) == original, "old_bytes_missing")
        require(TRANSITION["nsis_language"]("0.4.8") == language, "old_registration_changed")
        sync.persisted()
        require(snapshot(db) == baseline, "changed_during_install")
        observe(binary, db, sync, baseline, "old_after_interruption", smtp.port)
        print("proof original_install=1 original_login=2 indexed=6", flush=True)
    stage("passive_install")
    sync.advance()
    if TRANSFER:
        mail.begin_transfer(sync)
    TRANSITION["passive_update"](root / "inspected" / f"Waft_{incoming_version()}_x64-setup.exe")
    current_language = TRANSITION["nsis_language"](incoming_version())
    require(current_language and (not language or current_language == language), "language_changed")
    require(digest(binary) != original, "no_new_executable")
    subprocess.run(["sh", "native/scripts/ci/check-release-binary.sh", "--packaged", "--identity", "production",
                    binary.as_posix()], timeout=40, capture_output=True, check=True)
    observe(binary, db, sync, baseline, "gpui_first", smtp.port, restarted=True)
    if TRANSFER:
        observe(binary, db, sync, baseline, "partial_recovered", smtp.port)
    elif not (INSTALL_FAULT or DRAFT):
        stage("dpapi_unavailable")
        verify_partial(session, opened, binary, db, sync)
        require(snapshot(db) == baseline, "changed_while_locked")
    if not INSTALL_FAULT:
        observe(binary, db, sync, baseline, "gpui_reopen", smtp.port)
    stage("rollback")
    folder = binary.parent
    uninstaller = folder / "uninstall.exe"
    subprocess.run(f'"{uninstaller}" /S _?={folder}', check=True, timeout=150, capture_output=True)
    require(not binary.exists() and snapshot(db) == baseline, "rollback_removed_profile")
    old_install(root / "previous" / "Waft_0.4.8_x64-setup.exe", folder)
    require(digest(binary) == original, "old_bytes_not_restored")
    observe(binary, db, sync, baseline, "old_rollback", smtp.port)
    require(sync.phases == 5 and not sync.pending and len(sync.messages) == 10, "incomplete_handover")


def main():
    check_runner()
    require(sys.platform == "win32" and os.environ.get("WAFT_LOCAL_ONLY") == "windows"
            and os.environ.get("DELIVERY") == "windows", "guest")
    # Do not expose Actions command files, tokens or runner IPC to the client.
    for key in list(os.environ):
        if (key.upper().startswith(("GITHUB_", "ACTIONS_", "RUNNER_"))
                and key.upper() not in ("GITHUB_ACTIONS", "GITHUB_REPOSITORY", "RUNNER_ENVIRONMENT", "RUNNER_TEMP")):
            os.environ.pop(key)
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    folder = root / "Waft Install"
    db = Path(os.environ["APPDATA"]) / SERVICE / "waftmail.sqlite"
    require(not db.parent.exists() and not stored() and not folder.exists(), "profile_exists")
    folder.mkdir()
    binary = folder / "Waft.exe"
    stage("install_original")
    language = old_install(root / "previous" / "Waft_0.4.8_x64-setup.exe", folder)
    stage("local_fixture")
    passwords = {name: secrets.token_hex(16) for name in USERS}
    server = InterruptedMail if TRANSFER else PasswordMail
    with loopback_tls() as tls, server(tls, passwords) as mail:
        try:
            with LoginOnly(tls, ACCOUNTS[0], passwords[ACCOUNTS[0]]) as smtp:
                exercise(root, binary, db, mail, passwords, language, smtp)
        finally:
            print("old-ui transport", mail.summary(), flush=True)
    if OFFLINE_UPDATE:
        print("proof offline_checks=2 install_unchanged=1 original_db=1 cold_reopen=1 indexed=6 accounts=2 "
              "update_discovered=0 installation=0", flush=True)
        return
    candidate = os.environ.get("WAFT_CANDIDATE_UI") == "1"
    if candidate:
        # Release only this installation's NSIS registration before the
        # independent seeded rehearsal. Preserve the just-verified profile.
        stage("unregister_proof_install")
        uninstaller = folder / "uninstall.exe"
        require(not active(binary) and uninstaller.resolve(strict=True) == uninstaller, "rollback_busy")
        subprocess.run(f'"{uninstaller}" /S _?={folder}', check=True, timeout=150, capture_output=True)
        require(not binary.exists() and db.is_file() and len(stored()) == 2, "profile_after_uninstall")
    package = "candidate" if candidate else "inspection"
    print(f"old-ui release=0.4.8 nsis={package} passive=1 rollback=0.4.8 indexed=10 profiles=2 "
          "discovery=unverified oauth=unverified smtp=old_auth_only release_gate=unchanged", flush=True)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        print(f"old-ui failed step={phase} reason=interrupted", flush=True)
        sys.exit(130)
    except (Exception, SystemExit) as error:
        reason = str(error) if type(error) is StageError else type(error).__name__
        print(f"old-ui failed step={phase} reason={reason}", flush=True)
        sys.exit(1)
