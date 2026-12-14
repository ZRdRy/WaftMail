"""Verify and reopen the GPUI test app installed by the desktop updater."""
from contextlib import closing
import json
import os
from pathlib import Path
import plistlib
import sqlite3
import subprocess
import sys
import tempfile
import time


def _check_data(database: Path):
    if not database.is_file() or database.resolve() != database:
        raise RuntimeError("Expected an isolated waftmail.sqlite")
    with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
        if db.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
            raise RuntimeError("Database integrity check failed")
        if db.execute("PRAGMA foreign_key_check").fetchone():
            raise RuntimeError("Database contains broken foreign keys")
        if db.execute("SELECT 1 FROM accounts LIMIT 1").fetchone():
            raise RuntimeError("The isolated database should contain no accounts")
        row = db.execute("SELECT value_json FROM kv_settings WHERE key = 'app_settings'").fetchone()
        if not row or json.loads(row[0]).get("language") != "fr":
            raise RuntimeError("First-run language was not preserved")
    stat = database.stat()
    return stat.st_dev, stat.st_ino


def _show(executable, args, work, env, probe, stage):
    with (work / f"{stage}.log").open("xb") as log:
        process = subprocess.Popen([executable, "--data-dir", work / "data", *args],
                                   cwd=work, env=env, stdin=subprocess.DEVNULL,
                                   stdout=log, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise RuntimeError(f"{stage}: exited before showing a window ({process.returncode})")
                result = subprocess.run(["/usr/bin/swift", probe, str(process.pid)], cwd=work,
                                        env=env, stdout=subprocess.PIPE, text=True, timeout=60)
                window = result.stdout.strip()
                if result.returncode == 0 and window.isdecimal() and int(window) > 0:
                    time.sleep(2)
                    if process.poll() is not None:
                        raise RuntimeError(f"{stage}: exited while the window was visible")
                    print(f"{stage}: GPUI window {window} owned by PID {process.pid}", flush=True)
                    return
                time.sleep(0.5)
            raise RuntimeError(f"{stage}: no on-screen window for the installed process")
        finally:
            # Only this child, never another running copy of the mail client.
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=10)


def launch(bundle: Path, root: Path, native: Path):
    """Run under the build lane, using first-run language adoption as the persistence check."""
    if sys.platform != "darwin" or os.environ.get("WAFT_LANE") != "build" or os.environ.get("WAFT_BUILD_LOCK_HELD") != "1":
        raise RuntimeError("Requires the macOS build lane")
    root = root.resolve(strict=True)
    bundle = bundle.resolve(strict=True)
    if bundle != root / "Waft Native.app" or root == Path("/Applications"):
        raise ValueError("Expected Waft Native.app in the isolated installation directory")
    plist = bundle / "Contents/Info.plist"
    executable = bundle / "Contents/MacOS/waftmail-native"
    if any(path.resolve(strict=True) != path or not path.is_file() for path in (plist, executable)):
        raise ValueError("Unexpected link or missing file in the installed application")
    info = plistlib.loads(plist.read_bytes())
    if info["CFBundleIdentifier"] != "app.waft.native" or info["CFBundleExecutable"] != executable.name:
        raise ValueError("Only the GPUI test identity can be started")
    probe = (native / "scripts/window-id.swift").resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="reopen-", dir=root) as tmp:
        work = Path(tmp)
        home, temp, data = work / "home", work / "tmp", work / "data"
        for directory in (home, temp, data):
            directory.mkdir(mode=0o700)
        env = dict(PATH="/usr/bin:/bin:/usr/sbin:/sbin", HOME=str(home), CFFIXED_USER_HOME=str(home),
                   TMPDIR=str(temp), TMP=str(temp), TEMP=str(temp), LANG="en_US.UTF-8")
        subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", bundle],
                       cwd=work, env=env, check=True, timeout=30)
        database = data / "waftmail.sqlite"
        _show(executable, ["--lang", "fr"], work, env, probe, "first")
        original = _check_data(database)
        _show(executable, [], work, env, probe, "reopened")
        if _check_data(database) != original:
            raise RuntimeError("The second launch replaced the database")
        print("Verified the installed GPUI test signature, both windows, saved language and SQLite integrity.")
