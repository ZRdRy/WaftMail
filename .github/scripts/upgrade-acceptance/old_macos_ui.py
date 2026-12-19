"""Offline macOS handover of previously built artifacts. No changes to code signing or Keychain ACLs."""
from contextlib import ExitStack, contextmanager
import hashlib
import os
from pathlib import Path
import platform
import re
import runpy
import secrets
import subprocess
import sys
import time

import psutil

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
from candidate_mail import USERS
from candidate_sync import check_runner, read
from candidate_tls import loopback_tls
from candidate_vault import mac_keychain
from desktop_packages import BUILDS
from mail_profile import ACCOUNTS, SERVICE, PasswordMail, first_sync, read_profiles
from profile_evidence import fixtures, offline_drafts, snapshot
from released_ui import StageError, incoming_version, require, until
from mac_recovery import check_store_location, designated, unchanged, waiting_at

TOOLS = runpy.run_path(str(HERE.parent / "gpui-transition.py"))
ROOT = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
DB = Path.home() / "Library" / "Application Support" / SERVICE / "waftmail.sqlite"
RULE = '(version 1)(allow default)(deny network-outbound (remote ip "*:*"))(allow network-outbound (remote ip "localhost:*"))'
phase = "isolation"


def stage(name):
    global phase
    phase = name
    print("old-ui step=" + name, flush=True)


def controls(proc, operation, data="", *, timeout=110):
    command = [ROOT / "waft-mac-controls", str(proc.pid), operation]
    result = subprocess.run(command, input=data.encode(), capture_output=True, timeout=timeout)
    for value in result.stdout.decode(errors="ignore").splitlines():
        if re.fullmatch(r"proof (?:accessibility=[01] key_events=[01]|mac_control=[a-z_]{1,45}( receive_only=1)?"
                        r"|intro_(focused|dismissed)=1|provider=(unique_button|verified_window)"
                        r"|dialog=[01] provider_pair=[01] custom_count=\d{1,4} buttons=\d{1,4})", value):
            print(value, flush=True)
    if operation == "preflight" and result.returncode == 77:
        return False
    require(result.returncode == 0, "control_" + operation)
    return True


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


def command(binary):
    return ["/usr/bin/sandbox-exec", "-p", RULE, str(binary)]


def holds(proc, binary):
    return (psutil.Process(proc.pid).exe() == str(binary) and DB.is_file() and TOOLS["window"](proc.pid)
            and any(Path(f.path) == DB for f in proc.open_files()))


def alone(binary):
    return not any(p.info["exe"] == str(binary) for p in psutil.process_iter(["exe"]))


@contextmanager
def session(binary):
    require(alone(binary), "previous_still_running")
    proc = psutil.Popen(command(binary), stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL)
    try:
        def ready():
            status = proc.poll()
            if status is not None:
                print("proof app_exit=" + str(status), flush=True)
                raise StageError("early_exit")
            return holds(proc, binary)
        until(ready, "window_and_database", 75)
        yield proc
    finally:
        if proc.is_running():
            proc.terminate()
        proc.wait(timeout=15)
    require(alone(binary), "app_not_stopped")


def metadata(proc, store, accounts):
    wanted = ",".join(sorted(accounts.values()))
    controls(proc, "vault", str(store) + "\n" + wanted + "\n")


def recovery_observation(proc, store):
    # These two observations must not consume the old client's recovery
    # interval. A timeout is not evidence that the store was locked.
    for operation, payload, seconds in (("store_status", str(store) + "\n\n", 3), ("recover", "", 6)):
        try:
            controls(proc, operation, payload, timeout=seconds)
        except (StageError, subprocess.TimeoutExpired):
            print(f"proof mac_control={operation}_unverified", flush=True)
            # A timed-out click might already have reached Waft. Never repeat it.


def configure(proc, store, mail, credentials):
    metadata(proc, store, {})
    challenge = mail.advance()
    for index, email in enumerate(ACCOUNTS, start=1):
        stage("old_save_" + str(index))
        controls(proc, str(index), f"{email}\n{mail.port}\n{credentials[email]}\n")

        def saved():
            with read(DB) as db:
                return db.execute("SELECT count(*) FROM accounts WHERE provider!='demo'").fetchone() == (index,)
        until(saved, "old_save_incomplete", 45)
        time.sleep(0.8)
    stage("old_first_sync")
    identities = read_profiles(DB, mail.port)
    metadata(proc, store, identities)
    return first_sync(DB, mail, identities, challenge, proc)


def inspect_identity(app):
    output = subprocess.run(["codesign", "-d", "--verbose=4", app], capture_output=True, check=True, timeout=25)
    identifiers = re.findall(rb"^TeamIdentifier=([A-Z0-9]{10})$", output.stderr, re.M)
    require(len(identifiers) <= 1, "ambiguous_team")
    return identifiers[0] if identifiers else None


def check_inactive():
    with read(DB) as db:
        require(db.execute("SELECT id,provider FROM accounts").fetchall() == [("demo-waftmail", "demo")],
                "unexpected_account")


class NoConnection(RuntimeError):
    """Never count this as a successful upgrade, even after a good rollback."""


class ObservedMail(PasswordMail):
    def get_request(self):
        connected = super().get_request()
        with self.lock:
            self.counts["accepted"] += 1
        return connected


def observe_cold_retry(proc, binary, sync, baseline):
    # 0.4.8 background_sync starts after 3 seconds. Its 60-second poll
    # doubles after one error. Preserve the first 78-second deadline and
    # observe one separate interval without another action or new mail.
    require(sync.phases == 2 and len(sync.pending) == 2, "cold_challenge")
    try:
        sync.wait(proc, "old_recovery_cold")
        return
    except RuntimeError as error:
        if str(error) != "Timed out waiting for authenticated mailbox sync":
            raise
        require(holds(proc, binary), "cold_window_lost")
        with sync.mail.lock:
            accepted = sync.mail.counts["accepted"]
        print(f"proof cold_recovery_timeout=1 accepted={accepted}", flush=True)
        if accepted != 0:
            raise StageError("cold_rollback_sync_unverified") from error
        unchanged(DB, sync, baseline)
    stage("old_recovery_backoff")
    require(sync.mail.listener.is_alive() and holds(proc, binary), "cold_retry_precondition")
    try:
        sync.wait(proc, "old_recovery_backoff")
    except RuntimeError as error:
        if str(error) != "Timed out waiting for authenticated mailbox sync":
            raise
        require(holds(proc, binary), "cold_retry_window_lost")
        with sync.mail.lock:
            accepted = sync.mail.counts["accepted"]
        print(f"proof cold_backoff_timeout=1 accepted={accepted}", flush=True)
        if accepted == 0:
            unchanged(DB, sync, baseline)
        raise StageError("cold_rollback_sync_unverified") from error
    print("proof cold_after_backoff=1 first_timeout=1 same_challenge=1", flush=True)


def observe(binary, sync, store, baseline, name, *, crash=False, duplicate=False, pending=False):
    stage(name)
    require(snapshot(DB) == baseline, "profile_changed_while_stopped")
    if sync and not pending:
        sync.advance()
    automatic_missed = False
    with session(binary) as proc:
        if sync:
            if name == "old_recover_pending":
                require(pending and not crash and not duplicate, "wrong_recovery")
            try:
                if name == "old_recovery_cold":
                    # This case only follows a failed automatic rollback.
                    # Eventual recovery never permits a green job.
                    require(pending and not crash and not duplicate, "wrong_cold_recovery")
                    observe_cold_retry(proc, binary, sync, baseline)
                else:
                    sync.wait(proc, name)
            except RuntimeError as error:
                if str(error) != "Timed out waiting for authenticated mailbox sync":
                    raise
                if name == "gpui_first" and crash:
                    require(holds(proc, binary), "lost_first_window")
                    with sync.mail.lock:
                        print(f"proof accepted={sync.mail.counts['accepted']} primary_timeout=1", flush=True)
                    waiting_at(proc, binary)
                    unchanged(DB, sync, baseline)
                    proc.kill()
                    require(proc.wait(timeout=15) == -9, "no_forced_exit")
                    print("proof gpui_auth=0 gpui_sync=0 forced=1", flush=True)
                    raise NoConnection() from error
                if name != "old_recover_pending":
                    raise
                # The initial observation remains a timeout. Test recovery separately
                # using the installed client's actual sync action and the same mail.
                automatic_missed = True
                require(holds(proc, binary), "rollback_lost_owner")
                alive = sync.mail.listener.is_alive()
                with sync.mail.lock:
                    accepted = sync.mail.counts["accepted"]
                    print(f"proof old_auto_timeout=1 listener={int(alive)} accepted={accepted}",
                          flush=True)
                require(alive, "fixture_stopped")
                stage("old_recovery_action")
                if accepted == 0:
                    unchanged(DB, sync, baseline)
                    try:
                        check_store_location(store)
                    except (subprocess.TimeoutExpired, subprocess.CalledProcessError):
                        print("proof vault_location=unverified", flush=True)
                    recovery_observation(proc, store)
                else:
                    print("proof recovery_traffic=1 waiting_for_existing_sync=1", flush=True)
                # If the toolbar is disabled, only the client's own backoff can
                # finish the pending sync. Never queue another click or login.
                try:
                    sync.wait(proc, "old_recovery_action")
                except RuntimeError as retry_error:
                    if str(retry_error) == "Timed out waiting for authenticated mailbox sync":
                        require(holds(proc, binary), "lost_recovery_window")
                        with sync.mail.lock:
                            accepted = sync.mail.counts["accepted"]
                            print(f"proof recovery_timeout=1 accepted={accepted}", flush=True)
                        if accepted == 0:
                            unchanged(DB, sync, baseline)
                        waiting_at(proc, binary)
                        raise StageError("rollback_sync_unverified") from retry_error
                    raise
            require(read_profiles(DB, sync.mail.port) == sync.accounts, "identity_changed")
            metadata(proc, store, sync.accounts)
            if name == "old_update_cold":
                stage("update_offline")
                require(snapshot(DB) == baseline and holds(proc, binary), "update_precondition")
                controls(proc, "check_update", timeout=134)
                require(holds(proc, binary) and snapshot(DB) == baseline, "changed_after_checks")
        else:
            time.sleep(4)
            check_inactive()
        require(holds(proc, binary), "lost_original_database")
        if duplicate:
            second = subprocess.run(command(binary), stdin=subprocess.DEVNULL, capture_output=True, timeout=18)
            require(second.returncode == 0 and holds(proc, binary), "duplicate_handover")
            print("proof duplicate_exit=0 original_db_owner=1", flush=True)
        if crash:
            proc.kill()
            require(proc.wait(timeout=15) == -9, "app_not_killed")
    if sync:
        sync.persisted()
    require(snapshot(DB) == baseline, "changed_original_records")
    print(f"upgrade phase={name} accounts={2 if sync else 0} drafts=1 uncertain=1 attachment_copies=2 "
          f"forced={int(crash)}", flush=True)
    return automatic_missed


def inspect_then_quit(binary, sync, store, baseline):
    """A separate rollback scenario. Do not kill or relaunch the new app."""
    stage("gpui_direct")
    require(sync and sync.phases == 2 and not sync.pending and snapshot(DB) == baseline, "direct_precondition")
    sync.advance()
    pending = False
    with session(binary) as proc:
        try:
            sync.wait(proc, "gpui_direct")
        except RuntimeError as error:
            if str(error) != "Timed out waiting for authenticated mailbox sync":
                raise
            unchanged(DB, sync, baseline)
            pending = True
            print("proof gpui_direct_timeout=1 accepted=0 pending=2", flush=True)
        if not pending:
            require(read_profiles(DB, sync.mail.port) == sync.accounts, "identity_changed")
            metadata(proc, store, sync.accounts)
        stage("gpui_quit")
        require(holds(proc, binary), "direct_lost_owner")
        controls(proc, "quit_gpui", timeout=10)
        try:
            status = proc.wait(timeout=25)
        except subprocess.TimeoutExpired as error:
            # session() will clean up the guest. Never treat cleanup as a quit.
            raise StageError("normal_exit_unconfirmed") from error
        require(status == 0 and alone(binary), "normal_exit_failed")
        print("proof normal_quit=1 exited_zero=1 forced=0 relaunch=0", flush=True)
    if pending:
        unchanged(DB, sync, baseline)
    sync.persisted()
    require(snapshot(DB) == baseline, "changed_at_normal_quit")
    return pending


def check_failed_reopen(binary, sync, baseline):
    stage("gpui_after_failed_sync")
    unchanged(DB, sync, baseline)
    with session(binary) as proc:
        time.sleep(6)
        require(holds(proc, binary), "reopen_lost_db")
        unchanged(DB, sync, baseline)
        second = subprocess.run(command(binary), stdin=subprocess.DEVNULL, capture_output=True, timeout=18)
        require(second.returncode == 0 and holds(proc, binary), "duplicate_handover")
        print("proof duplicate_exit=0 original_db_owner=1", flush=True)
    unchanged(DB, sync, baseline)


def create_editor_draft(proc, sync):
    from ui_draft import NAME, PAYLOAD, snapshot as editor_snapshot
    stage("old_editor")
    require(sync and sync.phases == 1 and not sync.pending, "no_saved_accounts")
    src = ROOT / NAME
    with src.open("xb") as output:
        output.write(PAYLOAD)
    try:
        controls(proc, "draft", timeout=64)
        reference = until(lambda: editor_snapshot(DB, saving=True), "draft_not_autosaved", 28)
    finally:
        src.unlink()
    require(reference[0][4] in sync.accounts.values() and not src.exists()
            and editor_snapshot(DB) == reference, "draft_without_source")
    print("proof old_editor=1 user_drafts=1 recipients=0 scheduled=0 staged=1 source_removed=1", flush=True)
    return reference, DB.stat()


def verify_draft_handover(binary, sync, reference, name, *, force=False):
    """This scenario verifies local editor data only, never auth or mailbox readiness."""
    from ui_draft import snapshot as editor_snapshot
    stage(name)

    draft, source_db = reference

    def preserved():
        require(not DB.is_symlink() and os.path.samestat(source_db, DB.stat()), "editor_database_replaced")
        require(editor_snapshot(DB) == draft, "editor_draft_changed")
        require(read_profiles(DB, sync.mail.port) == sync.accounts, "editor_account_changed")
        sync.persisted()

    preserved()
    with session(binary) as proc:
        time.sleep(5)
        require(holds(proc, binary), "editor_lost_owner")
        preserved()
        if force:
            proc.kill()
            require(proc.wait(timeout=15) == -9, "no_forced_exit")
    preserved()
    print(f"proof editor_snapshot={name} unchanged=1 staged=1 recipients=0 original_db=1 forced={int(force)}",
          flush=True)


def exercise(stack):
    check_runner()
    target = os.environ["DELIVERY"]
    candidate = os.environ.get("WAFT_CANDIDATE_UI") == "1"
    ref = os.environ.get("GITHUB_REF", "")
    if candidate:
        require(re.fullmatch(r"refs/tags/v" + re.escape(incoming_version()) + r"-rc\.[1-9][0-9]*", ref)
                and os.environ.get("GITHUB_WORKFLOW_REF") ==
                f"peng2132/WaftMail/.github/workflows/gpui-candidate.yml@{ref}"
                and os.environ.get("GITHUB_WORKFLOW_SHA") == os.environ["GITHUB_SHA"]
                and os.environ.get("GITHUB_RUN_ATTEMPT") == "1"
                and ROOT.name == "saved-by-ui-" + target
                and all(os.environ.get(k, "0") == "0" for k in (
                    "WAFT_OFFLINE_UPDATE", "WAFT_EDITOR_ONLY", "WAFT_STAGE_ONLY", "WAFT_DIRECT_ROLLBACK")),
                "candidate_source")
    else:
        require(ref == "refs/heads/codex/gpui-acceptance-20261214", "inspection_source")
    require(sys.platform == "darwin" and os.environ.get("WAFT_LOCAL_ONLY") == "mac"
            and os.environ.get("GITHUB_EVENT_NAME") == "push" and os.getuid() != 0, "guest")
    require(target in ("apple", "intel")
            and platform.machine() == {"apple": "arm64", "intel": "x86_64"}[target], "architecture")
    for key in list(os.environ):
        if (key.startswith(("GITHUB_", "ACTIONS_", "RUNNER_"))
                and key not in ("GITHUB_ACTIONS", "GITHUB_REPOSITORY", "RUNNER_ENVIRONMENT", "RUNNER_TEMP")):
            os.environ.pop(key)
    require(not DB.parent.exists() and not DB.parent.is_symlink(), "existing_profile")
    stage("install_original")
    prior, staged = ROOT / "Waft Install", ROOT / "incoming"
    prior.mkdir(mode=0o700)
    staged.mkdir(mode=0o700)
    _, old, incoming, *_ = BUILDS[target]
    binary, previous = TOOLS["install_mac"](ROOT / "previous" / old, prior)
    offline_update = os.environ.get("WAFT_OFFLINE_UPDATE") == "1"
    if offline_update:
        require(os.environ["WAFT_STAGE_ONLY"] == "0" and os.environ["WAFT_EDITOR_ONLY"] == "0"
                and previous == "0.4.8" and binary.resolve() == binary
                and not (ROOT / "inspected").exists(), "wrong_offline_bundle")
        legacy = prior / "Waft.app"
        original = digest(binary)
        old_team = inspect_identity(legacy)
        require(old_team, "old_team_missing")
        subprocess.run(["/usr/bin/lipo", str(binary), "-verify_arch", platform.machine()],
                       check=True, timeout=20, capture_output=True)
        subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", legacy],
                       timeout=35, capture_output=True, check=True)
    else:
        replacement, new = TOOLS["install_mac"](ROOT / "inspected" / incoming, staged)
        require((previous, new) == ("0.4.8", incoming_version()) and binary.resolve() == binary
                and replacement.resolve() == replacement, "wrong_bundle")
        original = digest(binary)
        next_hash = digest(replacement)
        if candidate or os.environ.get("WAFT_EDITOR_ONLY") == "1":
            # Require a native slice in each bundle, including on the Intel runner.
            for executable in (binary, replacement):
                subprocess.run(["/usr/bin/lipo", str(executable), "-verify_arch", platform.machine()],
                               check=True, timeout=20, capture_output=True)
            print("proof native_slices=2", flush=True)
        require(next_hash != original, "same_build")
        legacy = prior / "Waft.app"
        updated = staged / "Waft.app"
        old_team = inspect_identity(legacy)
        inspection_team = inspect_identity(updated)
        require(old_team, "old_team_missing")
        print(f"proof mac={target} old_signature=1 incoming_team_matches={int(old_team == inspection_team)} "
              f"inspection_only={int(not candidate)}", flush=True)
        subprocess.run(["sh", "native/scripts/ci/check-release-binary.sh", "--packaged", "--identity",
                        "production", replacement], capture_output=True, check=True, timeout=40)
        matches = designated(legacy, updated)
        if candidate:
            require(matches is True and old_team == inspection_team, "changed_keychain_identity")
            for bundle in (legacy, updated):
                subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", bundle],
                               timeout=35, capture_output=True, check=True)
    stage("temporary_vault")
    store = mac_keychain(stack)
    sync = None
    unavailable = False
    editor = os.environ.get("WAFT_EDITOR_ONLY") == "1"
    direct = os.environ.get("WAFT_DIRECT_ROLLBACK") == "1"
    if direct:
        require(target == "intel" and not editor and not offline_update
                and os.environ["WAFT_STAGE_ONLY"] == "0", "invalid_direct_case")
    require(not editor or os.environ.get("WAFT_STAGE_ONLY") == "0", "mixed_scenarios")
    stage("old_first_open")
    with session(binary) as first:
        check_inactive()
        if controls(first, "preflight"):
            stage("private_imap")
            credentials = {account: secrets.token_hex(16) for account in USERS}
            tls = stack.enter_context(loopback_tls())
            mail = stack.enter_context(ObservedMail(tls, credentials))
            try:
                sync = configure(first, store, mail, credentials)
                if editor:
                    baseline = create_editor_draft(first, sync)
            finally:
                print("old-ui transport", mail.summary(), flush=True)
        else:
            require(not candidate, "missing_released_ui")
            # Continue the independent old-data/recovery assertions, and
            # make the unexercised UI explicit in both the job and its log.
            unavailable = True
            print("proof credential_ui=unavailable data_only=1", flush=True)
    if editor:
        require(not unavailable and sync, "old_editor_unavailable")
        verify_draft_handover(binary, sync, baseline, "old_cold")
    else:
        if sync:
            sync.persisted()
            fixtures(DB, sync.owner)
        else:
            offline_drafts(DB)
        baseline = snapshot(DB)
        if offline_update:
            require(sync and not unavailable and sync.phases == 1, "no_offline_accounts")
            file_id = DB.stat()
            observe(binary, sync, store, baseline, "old_update_cold")
            require(digest(binary) == original and inspect_identity(legacy) == old_team, "update_replaced_app")
            subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", legacy],
                           timeout=35, capture_output=True, check=True)
            observe(binary, sync, store, baseline, "old_after_checks")
            require(os.path.samestat(file_id, DB.stat()) and sync.phases == 3 and not sync.pending
                    and len(sync.messages) == 6 and digest(binary) == original, "post_check_reopen")
            print("proof offline_checks=2 install_unchanged=1 original_db=1 cold_reopen=1 indexed=6 accounts=2 "
                  "update_discovered=0 installation=0", flush=True)
            return
        observe(binary, sync, store, baseline, "old_cold")
    if os.environ.get("WAFT_STAGE_ONLY") == "1":
        from mac_staging import interrupted_copy, read_only_destination
        require(sync and not unavailable and sync.phases == 2, "missing_cold_login")
        for step, exercise_failure in (
            ("staging_full", lambda: interrupted_copy(ROOT / "inspected" / incoming, digest)),
            ("staging_read_only", lambda: read_only_destination(legacy)),
        ):
            stage(step)
            require(alone(binary), "old_app_busy")
            exercise_failure()
            require(digest(binary) == original and inspect_identity(legacy) == old_team, "changed_on_refusal")
            subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--deep", legacy],
                           check=True, capture_output=True, timeout=35)
            sync.persisted()
            observe(binary, sync, store, baseline, "after_" + step)
        require(sync.phases == 4 and not sync.pending and len(sync.messages) == 8, "old_login_incomplete")
        print("proof staging_only=1 cold_recovery=2 indexed=8 old_signer=1 gpui_launch=0 "
              "app_updater=unverified release_gate=unchanged", flush=True)
        return
    stage("offline_replace")
    previous_bundle = prior / "previous.app"
    require(not previous_bundle.exists() and alone(binary), "old_app_in_use")
    interrupted = False
    reopen_failure = None
    legacy.rename(previous_bundle)
    try:
        updated.rename(legacy)
        require(digest(binary) == next_hash, "installed_bytes")
        if direct:
            original_db = DB.stat()
            outstanding = inspect_then_quit(binary, sync, store, baseline)
        elif editor:
            verify_draft_handover(binary, sync, baseline, "gpui_first", force=True)
            verify_draft_handover(binary, sync, baseline, "gpui_reopen")
        else:
            try:
                observe(binary, sync, store, baseline, "gpui_first", crash=True)
            except NoConnection:
                interrupted = True
                try:
                    check_failed_reopen(binary, sync, baseline)
                except (StageError, subprocess.TimeoutExpired) as error:
                    reopen_failure = str(error) if type(error) is StageError else "timeout"
                    print("proof failed_reopen=" + reopen_failure, flush=True)
            else:
                observe(binary, sync, store, baseline, "gpui_reopen", duplicate=True)
    finally:
        require(alone(binary), "application_busy")
        if legacy.exists() and not updated.exists():
            legacy.rename(updated)
        require(not legacy.exists(), "original_location_in_use")
        previous_bundle.rename(legacy)
        require(digest(binary) == original, "rollback_bytes")
        subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", legacy],
                       timeout=35, capture_output=True, check=True)
        require(inspect_identity(legacy) == old_team, "rollback_team")
    if direct:
        require(os.path.samestat(original_db, DB.stat()), "changed_direct_db")
        if outstanding:
            unchanged(DB, sync, baseline)
            # Same two messages, no button, re-login or second GPUI launch.
            observe(binary, sync, store, baseline, "old_recovery_cold", pending=True)
            require(sync.phases == 3 and not sync.pending and len(sync.messages) == 6, "direct_not_recovered")
            print("proof direct_recovery=1 same_challenge=1 indexed=6", flush=True)
        observe(binary, sync, store, baseline, "old_rollback")
        require(os.path.samestat(original_db, DB.stat()) and sync.phases == 4
                and not sync.pending and len(sync.messages) == 8, "direct_reopen")
        print(f"proof direct_rollback=1 indexed=8 original_db=1 gpui_sync={int(not outstanding)} "
              "signed=0 discovery=unverified", flush=True)
        require(not outstanding, "gpui_direct_sync_unverified")
        return
    if editor:
        verify_draft_handover(binary, sync, baseline, "old_rollback")
        print("proof old_draft=1 profile_intact=1 auth=unverified updater=unverified signed=0", flush=True)
        return
    if interrupted:
        # This is the old application consuming the outstanding challenge,
        # followed by a different cold start with entirely fresh subjects.
        unchanged(DB, sync, baseline)
        try:
            missed = observe(binary, sync, store, baseline, "old_recover_pending", pending=True)
        except StageError as error:
            # One distinct cold-relaunch recovery scenario. Neither the initial
            # miss nor a failed action can be converted to a pass. Do not
            # regenerate the pending mail or touch any Keychain setting.
            if str(error) != "rollback_sync_unverified":
                raise
            require(alone(binary) and digest(binary) == original, "old_restart_precondition")
            subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", legacy],
                           timeout=35, capture_output=True, check=True)
            require(inspect_identity(legacy) == old_team, "old_restart_identity")
            unchanged(DB, sync, baseline)
            missed = True
            observe(binary, sync, store, baseline, "old_recovery_cold", pending=True)
            require(sync.phases == 3 and not sync.pending and len(sync.messages) == 6, "cold_not_recovered")
            print("proof old_cold_recovered=1 same_challenge=1 indexed=6 previous_timeout=1", flush=True)
        observe(binary, sync, store, baseline, "old_rollback")
        require(sync.phases == 4 and not sync.pending and len(sync.messages) == 8, "incomplete_rollback")
        print("proof rollback_recovered=1 original_signer=1 indexed=8 profiles=2 gpui_sync=0", flush=True)
        require(not missed, "gpui_first_sync_and_rollback_auto_timeout")
        require(reopen_failure is None, "gpui_first_sync_and_reopen_failed")
        raise StageError("gpui_first_sync_unverified")
    observe(binary, sync, store, baseline, "old_rollback")
    if sync:
        require(sync.phases == 5 and not sync.pending and len(sync.messages) == 10, "missing_sync")
    package = "candidate" if candidate else "inspection"
    print(f"old-ui release=0.4.8 mac={package} rollback=0.4.8 indexed={len(sync.messages) if sync else 0} "
          f"profiles={2 if sync else 0} discovery=unverified oauth=unverified smtp=unverified "
          "release_gate=unchanged", flush=True)
    require(not unavailable, "unverified_ui")


if __name__ == "__main__":
    try:
        with ExitStack() as sessions:
            exercise(sessions)
    except (Exception, SystemExit) as error:
        reason = str(error) if type(error) is StageError else type(error).__name__
        print(f"old-ui failed step={phase} reason={reason}", flush=True)
        sys.exit(1)
