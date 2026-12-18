"""Observe an interrupted passive update on the single disposable Waft installation."""
from contextlib import contextmanager
import ctypes
from ctypes import wintypes as wt
import os
from pathlib import Path
import subprocess
import sys
import time

import psutil

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
from released_ui import require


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
            and setup.resolve(strict=True) == root / "inspected" / "Waft_0.5.0_x64-setup.exe",
            "wrong_interruption_target")


def hold_install():
    # Only the helper owns Waft.exe. No console, window, user inputs or
    # inherited credentials. The parent owns the installer and cancellation.
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    binary = root / "Waft Install" / "Waft.exe"
    verify_paths(root / "inspected" / "Waft_0.5.0_x64-setup.exe", binary)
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
        ready = root / "waft-installer-held"
        ready.touch(exist_ok=False)
        # EOF releases the handle, including on controller death.
        if sys.stdin.buffer.read(1) != b"":
            raise RuntimeError("unexpected_input")
    finally:
        require(kernel.CloseHandle(handle), "installer_lock_not_released")


@contextmanager
def held_install():
    ready = Path(os.environ["RUNNER_TEMP"]) / "waft-installer-held"
    require(not ready.exists() and not ready.is_symlink(), "unexpected_lock_marker")
    with subprocess.Popen([sys.executable, "-IB", str(Path(__file__).resolve()), "hold"],
                          stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                          creationflags=subprocess.CREATE_NO_WINDOW) as keeper:
        try:
            deadline = time.monotonic() + 12
            while not ready.is_file():
                require(keeper.poll() is None and time.monotonic() < deadline, "no_install_guard")
                time.sleep(0.1)
            require(keeper.poll() is None, "guard_exited")
            print("proof isolated_file_guard=1", flush=True)
            yield keeper
        finally:
            keeper.stdin.close()
            try:
                status = keeper.wait(timeout=8)
            except subprocess.TimeoutExpired:
                keeper.kill()
                keeper.wait(timeout=10)
                raise
            finally:
                ready.unlink(missing_ok=True)
        require(status == 0, "guard_did_not_release")


def interrupt_update(setup, binary):
    """Stop an actual passive update only when its copy of Waft.exe is blocked.

    Never touch another process or open the executable for modification.
    The old program and profile are checked by the caller before trying again.
    """
    verify_paths(setup, binary)
    with held_install() as keeper:
        # Isolate the faulting installer from the controller's console, leaving
        # its GUI on this desktop. Do not ignore interrupts in the controller.
        with subprocess.Popen([str(setup), "/P", "/UPDATE", "/R"],
                              creationflags=subprocess.CREATE_NEW_CONSOLE, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as task:
            try:
                until = time.monotonic() + 55
                owner = psutil.Process(task.pid)
                require(Path(owner.exe()).resolve() == setup, "wrong_installer")
                observations = set()
                while not write_conflict(task.pid, binary, observations):
                    if keeper.poll() is not None or task.poll() is not None or time.monotonic() >= until:
                        print(f"proof keeper_alive={int(keeper.poll() is None)} installer_live={int(task.poll() is None)} "
                              f"dialog={int('dialog' in observations)} conflict_buttons={int('abort_retry_ignore' in observations)}",
                              flush=True)
                    require(keeper.poll() is None, "guard_interrupted")
                    require(task.poll() is None and time.monotonic() < until, "no_installer_write_conflict")
                    time.sleep(0.2)
                require(task.poll() is None and owner.is_running() and Path(owner.exe()).resolve() == setup,
                        "installer_changed")
                require(keeper.poll() is None, "guard_lost")
                task.kill()
                require(task.wait(timeout=18) != 0, "unexpected_completion")
                print("proof installer_write_conflict=1 interrupted_before_replace=1", flush=True)
            finally:
                if task.poll() is None:
                    task.kill()
                    task.wait(timeout=18)


if __name__ == "__main__":
    require(sys.argv[1:] == ["hold"], "bad_action")
    hold_install()
