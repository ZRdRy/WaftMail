"""Observe an interrupted passive update on the single disposable Waft installation."""
from contextlib import contextmanager
import ctypes
from ctypes import wintypes as wt
import os
from pathlib import Path
import subprocess
import stat
import time

import psutil

from released_ui import incoming_version, require


def write_conflict(pid, expected, observations):
    """Only the launched NSIS process's file-error box. Do not click any button."""
    ui = ctypes.WinDLL("user32")
    callback = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    ui.EnumWindows.argtypes = [callback, wt.LPARAM]
    ui.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
    ui.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
    ui.GetDlgItem.argtypes = [wt.HWND, ctypes.c_int]
    ui.GetDlgItem.restype = wt.HWND
    ui.IsWindowVisible.argtypes = [wt.HWND]
    ui.FindWindowExW.argtypes = [wt.HWND, wt.HWND, wt.LPCWSTR, wt.LPCWSTR]
    ui.FindWindowExW.restype = wt.HWND
    # Read only an owned static label using bounded WM_GETTEXT.
    ui.SendMessageTimeoutW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM, wt.UINT,
                                       wt.UINT, ctypes.POINTER(ctypes.c_size_t)]
    ui.SendMessageTimeoutW.restype = ctypes.c_ssize_t
    found = False

    @callback
    def inspect(hwnd, _):
        nonlocal found
        owner = wt.DWORD()
        ui.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if pid != owner.value or not ui.IsWindowVisible(hwnd):
            return True
        observations.add("visible")
        role = ctypes.create_unicode_buffer(32)
        if not ui.GetClassNameW(hwnd, role, len(role)) or role.value != "#32770":
            return True
        observations.add("dialog")
        # IDABORT, IDRETRY, IDIGNORE. The language selector never matches.
        if not all(ui.GetDlgItem(hwnd, i) for i in (3, 4, 5)):
            return True
        observations.add("abort_retry_ignore")
        child = None
        for _ in range(16):
            child = ui.FindWindowExW(hwnd, child, "Static", None)
            if not child:
                break
            content = ctypes.create_unicode_buffer(2048)
            count = ctypes.c_size_t()
            ok = ui.SendMessageTimeoutW(child, 0x000D, len(content), ctypes.addressof(content),
                                        0x0002, 250, ctypes.byref(count))
            if ok and count.value > 0 and str(expected).casefold() in content.value.casefold():
                found = True
                break
        return True

    require(ui.EnumWindows(inspect, 0), "cannot_enumerate_installer")
    return found


def verify_paths(setup, binary):
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    require(os.name == "nt" and os.environ.get("WAFT_LOCAL_ONLY") == "windows"
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("GITHUB_REPOSITORY") == "peng2132/WaftMail"
            and binary.resolve(strict=True) == root / "Waft Install" / "Waft.exe"
            and setup.resolve(strict=True) == root / "inspected" / f"Waft_{incoming_version()}_x64-setup.exe",
            "wrong_interruption_target")


@contextmanager
def blocked_target(binary):
    """Model a directory at the destination, without a file holder NSIS may stop.

    Only on a new, private guest installation. No ACL or trust changes. The
    launcher is deliberately parked during this fault, so this is NOT evidence
    that an ordinary locked executable could be relaunched in place.
    """
    def identity(path, expected_type):
        info = path.lstat()
        require(expected_type(info.st_mode) and info.st_ino != 0
                and not (info.st_file_attributes & stat.FILE_ATTRIBUTE_REPARSE_POINT),
                "untrusted_install_entry")
        return info.st_dev, info.st_ino

    identity(binary.parent, stat.S_ISDIR)
    original = identity(binary, stat.S_ISREG)
    saved = binary.with_name("Waft.original-held")
    # Windows rename fails if the destination already exists. Never replace
    # unexpected entries or delete a tree, including during cleanup.
    binary.rename(saved)
    try:
        require(identity(saved, stat.S_ISREG) == original, "misplaced_original")
        binary.mkdir()
        guard = identity(binary, stat.S_ISDIR)
        try:
            print("proof target_directory=1 original_parked=1", flush=True)
            yield
        finally:
            require(identity(binary, stat.S_ISDIR) == guard, "changed_install_target")
            binary.rmdir()
    finally:
        require(identity(saved, stat.S_ISREG) == original, "original_not_retained")
        saved.rename(binary)
        require(identity(binary, stat.S_ISREG) == original, "original_not_restored")


def interrupt_update(setup, binary):
    """Interrupt the actual passive installer on a verified path collision."""
    verify_paths(setup, binary)
    with blocked_target(binary):
        with subprocess.Popen([str(setup), "/P", "/UPDATE", "/R"],
                              creationflags=subprocess.CREATE_NEW_CONSOLE, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as task:
            try:
                until = time.monotonic() + 55
                owner = psutil.Process(task.pid)
                require(Path(owner.exe()).resolve() == setup, "wrong_installer")
                observations = set()
                while not write_conflict(task.pid, binary, observations):
                    if task.poll() is not None or time.monotonic() >= until:
                        print(f"proof installer_live={int(task.poll() is None)} "
                              f"dialog={int('dialog' in observations)} conflict_buttons={int('abort_retry_ignore' in observations)}",
                              flush=True)
                        require(False, "no_installer_write_conflict")
                    time.sleep(0.2)
                require(task.poll() is None and owner.is_running() and Path(owner.exe()).resolve() == setup,
                        "installer_changed")
                task.kill()
                require(task.wait(timeout=18) != 0, "unexpected_completion")
                print("proof installer_write_conflict=1 interrupted_before_replace=1", flush=True)
            finally:
                if task.poll() is None:
                    task.kill()
                    task.wait(timeout=18)
