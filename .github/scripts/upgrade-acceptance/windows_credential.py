"""Make exactly one synthetic account file temporarily unreadable, without touching its bytes."""
from contextlib import contextmanager
import ctypes
from ctypes import wintypes
import hashlib
import os
from pathlib import Path
import time

from mail_profile import ACCOUNTS, SERVICE
from released_ui import require, until


@contextmanager
def inaccessible(uid):
    path = Path(os.environ["LOCALAPPDATA"]) / SERVICE / "account-secrets"
    target = path / (hashlib.sha256(uid.encode("ascii")).hexdigest() + ".bin")
    require(target.is_file() and not target.is_symlink() and not path.is_junction()
            and not path.is_symlink() and os.environ["WAFT_LOCAL_ONLY"] == "windows",
            "isolated_credential_missing")
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    open_file = kernel.CreateFileW
    open_file.argtypes = [wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, wintypes.LPVOID,
                          wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE]
    open_file.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    # GENERIC_READ, share mode zero, OPEN_EXISTING. No plaintext or DPAPI
    # operation, no writing, moving or replacing any credential.
    handle = open_file(str(target), 0x80000000, 0, None, 3, 0x80, None)
    invalid = ctypes.c_void_p(-1).value
    require(handle not in (None, invalid), "could_not_hold_fixture")
    try:
        # Python's CRT file object may expose EACCES with no native code.
        # Use the same Windows API twice, preserving the actual last error.
        # The probe itself permits all sharing. Only the first handle denies it.
        ctypes.set_last_error(0)
        probe = open_file(str(target), 0x80000000, 7, None, 3, 0x80, None)
        code = ctypes.get_last_error()
        if probe not in (None, invalid):
            kernel.CloseHandle(probe)
            require(False, "fixture_still_readable")
        require(probe == invalid and code == 32, "not_sharing_violation")
        print("proof native_sharing_violation=32", flush=True)
        yield
    finally:
        require(kernel.CloseHandle(handle), "credential_unlock")
    restored = open_file(str(target), 0x80000000, 7, None, 3, 0x80, None)
    require(restored not in (None, invalid), "fixture_not_restored")
    require(kernel.CloseHandle(restored), "cannot_close_probe")


def verify_partial(session, opened, binary, db, sync):
    locked, other = ACCOUNTS
    with sync.mail.lock:
        sync.mail.auth.clear()
        sync.mail.fetch.clear()
        sync.mail.counts.clear()
    with inaccessible(sync.accounts[locked]), session(binary, db) as current:
        def visible():
            with sync.mail.lock:
                return other in sync.mail.auth
        until(visible, "second_account_stopped", 48)
        time.sleep(5)
        require(opened(current, db), "exit_with_vault_busy")
        with sync.mail.lock:
            require(sync.mail.auth == {other} and locked not in sync.mail.fetch
                    and not sync.mail.counts["denied"], "wrong_credential_path")
    sync.persisted()
    print("proof dpapi_share_denied=1 other_account_authenticated=1 no_unexpected_login=1", flush=True)
