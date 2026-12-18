"""Observe an interrupted passive update on the single disposable Waft installation."""
import ctypes
from ctypes import wintypes as wt
import os
from pathlib import Path
import subprocess
import time

import psutil

from released_ui import require


def write_conflict(pid, expected):
    """Only the launched NSIS process's file-error box. Do not click any button."""
    ui = ctypes.WinDLL("user32")
    callback = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    ui.EnumWindows.argtypes = [callback, wt.LPARAM]
    ui.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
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
        # IDABORT, IDRETRY, IDIGNORE. The language selector never matches.
        if not all(ui.GetDlgItem(hwnd, i) for i in (3, 4, 5)):
            return True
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
                return False
        return True

    ui.EnumWindows(inspect, 0)
    return found


def interrupt_update(setup, binary):
    """Stop an actual passive update only when its copy of Waft.exe is blocked.

    Never touch another process or open the executable for modification.
    The old program and profile are checked by the caller before trying again.
    """
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    require(os.name == "nt" and os.environ.get("WAFT_LOCAL_ONLY") == "windows"
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("GITHUB_REPOSITORY") == "peng2132/WaftMail"
            and binary.resolve(strict=True) == root / "Waft Install" / "Waft.exe"
            and setup.resolve(strict=True) == root / "inspected" / "Waft_0.5.0_x64-setup.exe",
            "wrong_interruption_target")
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    open_file = kernel.CreateFileW
    open_file.argtypes = [wt.LPCWSTR, wt.DWORD, wt.DWORD, wt.LPVOID, wt.DWORD, wt.DWORD, wt.HANDLE]
    open_file.restype = wt.HANDLE
    kernel.CloseHandle.argtypes = [wt.HANDLE]
    kernel.CloseHandle.restype = wt.BOOL
    # GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING. Allow inspection, deny replacement.
    handle = open_file(str(binary), 0x80000000, 1, None, 3, 0x80, None)
    require(handle not in (None, ctypes.c_void_p(-1).value), "old_install_not_protected")
    try:
        with subprocess.Popen([str(setup), "/P", "/UPDATE", "/R"], stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as task:
            try:
                until = time.monotonic() + 55
                owner = psutil.Process(task.pid)
                require(Path(owner.exe()).resolve() == setup, "wrong_installer")
                while not write_conflict(task.pid, binary):
                    require(task.poll() is None and time.monotonic() < until, "no_installer_write_conflict")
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
    finally:
        require(kernel.CloseHandle(handle), "installer_lock_not_released")
