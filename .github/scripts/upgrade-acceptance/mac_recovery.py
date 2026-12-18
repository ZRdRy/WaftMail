"""Read-only handover diagnostics and preservation checks on the disposable Mac."""
import os
from pathlib import Path
import subprocess
import tempfile

import psutil

from candidate_sync import read
from mail_profile import read_profiles
from profile_evidence import snapshot
from released_ui import require


def designated(original, installed):
    # Compare code *without* reading a credential or editing a trust list.
    result = subprocess.run(["/usr/bin/codesign", "-d", "-r-", original],
                            check=True, capture_output=True, timeout=20)
    requirements = [line.partition(" => ")[2] for line in (result.stdout + result.stderr).decode().splitlines()
                    if line.startswith("designated => ")]
    require(len(requirements) == 1 and bool(requirements[0]), "missing_designated_requirement")

    def satisfies(bundle):
        return subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "-R=" + requirements[0], bundle],
                              capture_output=True, timeout=25).returncode

    require(satisfies(original) == 0, "prior_signature_requirement")
    code = satisfies(installed)
    if code not in (0, 3):
        print("proof incoming_requirement=undetermined", flush=True)
        return None
    print(f"proof original_requirement=1 incoming_satisfies_prior={int(code == 0)}", flush=True)
    return code == 0


def check_store_location(store):
    """Observe the isolated guest's default and search list. Never grant access."""
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    require(store.resolve(strict=True).parent == root and not store.is_symlink()
            and store.name.startswith("waft-") and store.suffix == ".keychain-db", "wrong_keychain")

    def paths(command):
        result = subprocess.run(["/usr/bin/security", command, "-d", "user"], capture_output=True,
                                stdin=subprocess.DEVNULL, timeout=10, check=True)
        return [Path(s.strip().strip('"')).resolve() for s in result.stdout.decode().splitlines() if s.strip()]

    default = paths("default-keychain") == [store.resolve()]
    listed = store.resolve() in paths("list-keychains")
    print(f"proof vault_default={int(default)} vault_listed={int(listed)}", flush=True)


def waiting_at(proc, binary):
    # An optional one-second snapshot of the test process only. Nothing is
    # retained, uploaded, or printed other than the three category flags.
    require(Path(psutil.Process(proc.pid).exe()).resolve() == binary.resolve(), "unexpected_sample_target")
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as folder:
        dest = Path(folder) / "offline.trace"
        try:
            result = subprocess.run(["/usr/bin/sample", str(proc.pid), "1", "10", "-mayDie", "-file", dest],
                                    stdin=subprocess.DEVNULL, capture_output=True, timeout=12)
        except (OSError, subprocess.TimeoutExpired):
            print("proof mac_sample=unavailable", flush=True)
            return
        if result.returncode or not dest.is_file() or dest.stat().st_size > 64 * 1024 * 1024:
            print("proof mac_sample=unavailable", flush=True)
            return
        data = dest.read_bytes().split(b"Binary Images:", 1)[0]
        keyring = any(s in data for s in (b"SecItemCopyMatching", b"SecKeychainFindGenericPassword",
                                           b"SecKeychainItemCopyContent", b"SecKeychainItemCopyAttributesAndData"))
        auth = any(s in data for s in (b"SecKeychainPrompt", b"SecKeychainItemCopyAccess",
                                        b"LAContext", b"SecPasswordAction"))
        ipc = any(s in data for s in (b"xpc_connection_send_message_with_reply_sync",
                                       b"_dispatch_mach_send_and_wait_for_reply"))
        print(f"proof mac_sample=1 keychain_read={int(keyring)} security_context={int(auth)} sync_ipc={int(ipc)}",
              flush=True)


def unchanged(db, sync, baseline):
    require(bool(sync.pending) and sync.phases == 2 and len(sync.messages) == 4
            and len(sync.pending) == 2, "wrong_challenge")
    with sync.mail.lock:
        require(not sync.mail.auth and not sync.mail.fetch and not sync.mail.counts["denied"]
                and not any(sync.mail.counts[k] for k in ("errors", "tls", "tls_error", "no_cipher", "accepted")),
                "unexpected_credential_recovery")
    require(read_profiles(db, sync.mail.port) == sync.accounts, "credential_state_changed")
    require(snapshot(db) == baseline, "local_data_changed")
    sync.persisted()
    with read(db) as c:
        stamps = dict(c.execute("SELECT id,coalesce(last_synced_at,0) FROM accounts"))
        require(all(stamps[uid] == sync.before[uid] for uid in sync.accounts.values()), "unexpected_sync")
        for (uid, subject), fields in sync.messages.items():
            found = c.execute("SELECT message_id FROM message_search WHERE account_id=? AND message_search MATCH ?",
                              (uid, 'subject:"' + subject.replace('"', '""') + '"')).fetchall()
            require(found == [(fields[0],)], "lost_index")
    print("proof offline_preserved=1 unchanged_accounts=2 prior_messages=4 pending=2", flush=True)
