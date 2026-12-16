"""Hosted-only installed application transition. Never writes the release acceptance ledger.

Runs both inspection and signed candidates. With --sync, the two installed
clients also authenticate to a disposable loopback server. Neither mode claims
to exercise the old client's public update feed or a real provider.
"""
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import plistlib
import sqlite3
import subprocess
import sys
import time
import uuid

import psutil


def require(condition, reason):
    if not condition:
        raise SystemExit(reason)


def run(*args, cwd=None, timeout=150):
    return subprocess.run(args, cwd=cwd, check=True, timeout=timeout,
                          stdout=subprocess.PIPE, encoding="utf-8", errors="replace").stdout.strip()


def checked(directory, name):
    path = directory / name
    lines = (directory / "SHA256SUMS.txt").read_text().splitlines()
    hashes = [line.split(maxsplit=1)[0] for line in lines
              if line.strip() and line.split(maxsplit=1)[-1].lstrip("*") == name]
    with path.open("rb") as stream:
        require(hashes == [hashlib.file_digest(stream, "sha256").hexdigest()], "Package digest mismatch")
    return path


def seed(db, owner="demo-waftmail"):
    # Only the released client initializes the schema. There is no outgoing queue.
    with sqlite3.connect(db.as_uri() + "?mode=rw", uri=True) as c:
        if owner == "demo-waftmail":
            require(c.execute("SELECT id,provider FROM accounts").fetchall() == [("demo-waftmail","demo")],
                    "Expected the released client's built-in offline mailbox alone")
        c.execute("PRAGMA foreign_keys=ON")
        now = int(time.time() * 1000)
        c.execute("""INSERT INTO threads(id,account_id,subject,last_date,in_inbox,is_draft,has_attachments)
                     VALUES ('thread',?,'Sample draft',?,0,1,1)""", (owner,now))
        c.execute("""INSERT INTO messages(id,thread_id,account_id,subject,date,in_inbox,is_draft)
                     VALUES ('message','thread',?,'Sample draft',?,0,1)""", (owner,now))
        c.execute("""INSERT INTO message_bodies(message_id,text,accessed_at)
                     VALUES ('message','Offline body',?)""", (now,))
        # Compose reads the staged UUID, independently of the reader's local_path.
        file = db.parent / "fixture-附件.txt"
        payload = b"offline fixture"
        staged = db.parent / "staged-attachments" / str(uuid.uuid4())
        staged.parent.mkdir(exist_ok=True)
        with staged.open("xb") as stream:
            stream.write(payload)
        attachment = dict(filename=file.name, mimeType="text/plain", size=len(payload),
                          dataBase64="", stagedId=staged.name)
        draft = dict(accountId=owner, to=[], cc=[], bcc=[], subject="Sample draft",
                     htmlBody="<p>Offline body</p>", textBody="Offline body", attachments=[attachment])
        c.execute("INSERT INTO draft_payloads(message_id,request,state) VALUES ('message',?,'draft')",
                  (json.dumps(draft),))
        c.execute("INSERT INTO kv_settings(key,value_json) VALUES ('upgrade.sample','true')")
        file.write_bytes(payload)
        c.execute("""INSERT INTO attachments(id,message_id,filename,mime_type,size,local_path)
                     VALUES ('file','message',?,'text/plain',15,?)""", (file.name, str(file)))


def snapshot(db, syncing=False):
    with sqlite3.connect(db.as_uri() + "?mode=ro", uri=True) as c:
        require(c.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "Database integrity")
        require(not c.execute("PRAGMA foreign_key_check").fetchall(), "Database relations")
        # The demo is removed when a real mailbox first appears. The sync probe
        # checks every incoming message and its index entry as the inbox grows.
        accounts = c.execute("SELECT id,email,provider,auth_method,signature,server_config_json,needs_reauth "
                             "FROM accounts " + ("WHERE provider!='demo' " if syncing else "") + "ORDER BY id").fetchall()
        require(len(accounts) == (3 if syncing else 1), "Expected account set changed")
        rows = [c.execute("SELECT " + query).fetchall() for query in (
            "id,subject,is_draft,has_attachments FROM threads WHERE id='thread'",
            "id,account_id,subject,is_draft FROM messages WHERE id='message'",
            "message_id,text FROM message_bodies WHERE message_id='message'",
            "count(*),sum(length(html)),sum(length(text)) FROM message_bodies" + (" WHERE message_id='message'" if syncing else ""),
            "count(*),sum(length(subject)) FROM messages" + (" WHERE id='message'" if syncing else ""),
            "message_id,request,state,send_at FROM draft_payloads WHERE message_id='message'",
            "key,value_json FROM kv_settings WHERE key='upgrade.sample'",
            "id,filename,size,local_path,mime_type FROM attachments WHERE id='file' AND message_id='message'")]
        require(all(len(row) == 1 for row in rows), "Missing fixture data")
        file = db.parent / "fixture-附件.txt"
        require(file.read_bytes() == b"offline fixture", "Attachment changed")
        _, request, state, send_at = rows[5][0]
        draft = json.loads(request)
        require(state == "draft" and send_at is None and all(draft[k] == [] for k in ("to", "cc", "bcc")),
                "Expected an unscheduled draft without recipients")
        require(rows[-1][0] == ("file", file.name, 15, str(file), "text/plain"), "Attachment metadata changed")
        attachments = draft["attachments"]
        require(len(attachments) == 1, "Expected one draft attachment")
        token = attachments[0]["stagedId"]
        require(str(uuid.UUID(token)) == token, "Invalid staged attachment token")
        require(attachments[0] == dict(filename=file.name, mimeType="text/plain", size=15,
                                       dataBase64="", stagedId=token), "Draft attachment metadata changed")
        staged = db.parent / "staged-attachments" / token
        require(staged.is_file() and staged.read_bytes() == b"offline fixture", "Draft attachment missing or changed")
        print("Verified the saved draft's staged attachment and the reader copy", flush=True)
        return accounts, rows


def mac_window_probe():
    return Path(os.environ["RUNNER_TEMP"]) / "waft-transition-window-id"


def window(pid):
    if sys.platform == "darwin":
        cmd = [mac_window_probe(), str(pid)]
    elif sys.platform == "win32":
        cmd = ["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {pid}).MainWindowHandle.ToInt64()"]
    else:
        cmd = ["xdotool", "search", "--onlyvisible", "--pid", str(pid)]
    ids = subprocess.run(cmd, capture_output=True, timeout=35, text=True).stdout.split()
    return any(x.isdigit() and int(x) > 0 for x in ids)


def launch(binary, db, phase, restarted=False, sync=None, force_exit=False):
    if restarted:
        proc = None
        for _ in range(90):
            matches = [p for p in psutil.process_iter(["exe"]) if p.info["exe"] and
                       Path(p.info["exe"]) == binary]
            if matches:
                require(len(matches) == 1, "Expected one restarted process")
                proc = matches[0]
                break
            time.sleep(1)
        require(proc, "NSIS did not restart the installed client")
    else:
        proc = psutil.Popen([str(binary)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        end = time.monotonic() + 90
        while time.monotonic() < end:
            require(proc.is_running() and proc.status() != psutil.STATUS_ZOMBIE, "Client exited")
            if db.is_file() and window(proc.pid):
                # An error window or a database left behind by the old client is insufficient.
                opened = {Path(f.path) for f in proc.open_files()}
                if any(Path(str(db) + suffix) in opened for suffix in ("", "-wal", "-shm")):
                    break
            time.sleep(1)
        else:
            raise RuntimeError(f"{phase}: expected a visible client using the original database")
        if sync:
            sync.wait(proc, phase)
        time.sleep(3)
        require(window(proc.pid), "Client window disappeared")
        if force_exit:
            # This runner has no other profile. Stop after a committed sync,
            # before a normal close can checkpoint or save additional state.
            proc.kill()
            proc.wait(timeout=30)
            print("Forced exit after committed sync. Verify persistence before relaunch.", flush=True)
    finally:
        if proc.is_running():
            proc.terminate()
        proc.wait(timeout=30)
    print(phase, "window and original database handle confirmed", flush=True)


def nsis_language(version):
    """Read what the installed NSIS package actually registered. Never seed the language."""
    import winreg
    key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Waft"
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as install:
        require(winreg.QueryValueEx(install, "DisplayVersion")[0] == version, "Unexpected NSIS version")
        publisher = winreg.QueryValueEx(install, "Publisher")[0]
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, fr"Software\{publisher}\Waft") as mui:
            language = int(winreg.QueryValueEx(mui, "Installer Language")[0])
    except FileNotFoundError:
        language = None
    print("NSIS version", version, "MUI language", language if language else "absent", flush=True)
    return language


def passive_update(update):
    """Fail on an interactive language prompt. Do not click or dismiss it."""
    import ctypes
    from ctypes import wintypes as wt
    ui = ctypes.WinDLL("user32")
    callback = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    ui.EnumWindows.argtypes = [callback, wt.LPARAM]
    ui.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
    ui.IsWindowVisible.argtypes = [wt.HWND]
    ui.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
    ui.FindWindowExW.argtypes = [wt.HWND, wt.HWND, wt.LPCWSTR, wt.LPCWSTR]
    ui.FindWindowExW.restype = wt.HWND
    proc = subprocess.Popen([update, "/P", "/UPDATE", "/R"])
    end = time.monotonic() + 180
    previous = None
    try:
        while proc.poll() is None:
            state = set()
            @callback
            def observe(hwnd, _):
                pid = wt.DWORD()
                ui.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                if pid.value == proc.pid and ui.IsWindowVisible(hwnd):
                    title = ctypes.create_unicode_buffer(256)
                    ui.GetWindowTextW(hwnd, title, len(title))
                    combo = bool(ui.FindWindowExW(hwnd, None, "ComboBox", None))
                    if title.value.endswith("Installer language") and combo:
                        state.add("interactive-language-selector")
                    else:
                        state.add("other-combo" if combo else "other-window")
                return True
            require(ui.EnumWindows(observe, 0), "Could not inspect NSIS windows")
            if state != previous:
                print("Passive NSIS UI:", sorted(state), flush=True)
                previous = state
            require("interactive-language-selector" not in state,
                    "Passive update blocked by the installer language selector")
            remaining = end - time.monotonic()
            require(remaining > 0, "Passive NSIS update timed out after 180 seconds")
            try:
                proc.wait(timeout=min(remaining, 0.25))
            except subprocess.TimeoutExpired:
                pass
        require(proc.returncode == 0, f"Passive NSIS exit code {proc.returncode}")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=15)


def install_mac(asset, root):
    run("tar", "-xzf", asset, "-C", root)
    app = root / "Waft.app"
    run("codesign", "--verify", "--deep", "--strict", app)
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    require(info["CFBundleIdentifier"] == "app.waftmail.desktop", "Different installed identity")
    return app / "Contents/MacOS/Waft", info["CFBundleShortVersionString"]


def install_linux(asset, root, kind, downgrade=False):
    if kind == "deb":
        options = ["--allow-downgrades"] if downgrade else []
        run("sudo", "apt-get", "install", "-y", *options, asset, timeout=420)
        require(run("dpkg-query", "-W", "-f=${Version}", "waft") == run("dpkg-deb", "-f", asset, "Version"),
                "Installed DEB version mismatch")
        files = run("dpkg-query", "-L", "waft").splitlines()
        binaries = [Path(f) for f in files if Path(f).parent == Path("/usr/bin") and Path(f).is_file()]
        require(len(binaries) == 1, "Expected one Waft executable")
        return binaries[0]
    asset.chmod(0o755)
    run(asset, "--appimage-extract", cwd=root)
    return root / "squashfs-root/AppRun"


def main(stack):
    require(os.getenv("GITHUB_ACTIONS") == "true" and os.getenv("RUNNER_ENVIRONMENT") == "github-hosted",
            "Disposable GitHub-hosted VMs only")
    kind = sys.argv[1]
    root = Path(os.environ["RUNNER_TEMP"]).resolve()
    old, candidate = root / "previous", root / "candidate"
    version = json.loads(Path("package.json").read_text())["version"]
    previous = os.environ["PREVIOUS"]
    require(tuple(map(int, previous.split("."))) < tuple(map(int, version.split("."))), "No version advance")
    home = Path.home()
    data = {"darwin": home / "Library/Application Support", "win32": Path(os.getenv("APPDATA", ".")),
            "linux": Path(os.getenv("XDG_DATA_HOME", str(home / ".local/share")))}[sys.platform]
    db = data / "app.waftmail.desktop/waftmail.sqlite"
    require(not db.parent.exists(), "Refuse to use an existing profile")
    installed, stage = root / "Waft Install", root / "staged"
    installed.mkdir()
    stage.mkdir()
    if kind in ("apple", "intel"):
        # Compile the same on-screen window probe once, outside the client's
        # startup deadline. Each query still has the original 35-second limit.
        run("swiftc", "native/scripts/window-id.swift", "-o", mac_window_probe())
        print("Compiled the Mac window probe before launching either version", flush=True)
        name = "Waft.app.tar.gz" if kind == "apple" else "Waft_x64.app.tar.gz"
        current, before = install_mac(checked(old, name), installed)
        incoming, after = install_mac(checked(candidate, name), stage)
        require((before, after) == (previous, version), "Wrong Mac bundle versions")
    elif kind == "windows":
        setup = checked(old, f"Waft_{previous}_x64-setup.exe")
        update = checked(candidate, f"Waft_{version}_x64-setup.exe")
        subprocess.run(f'"{setup}" /S /D={installed}', check=True, timeout=150)
        original_language = nsis_language(previous)
        current = installed / "Waft.exe"
        with current.open("rb") as binary:
            old_digest = hashlib.file_digest(binary, "sha256").digest()
    else:
        require(kind in ("deb", "AppImage"), "Unknown package")
        setup = checked(old, f"Waft_{previous}_amd64.{kind}")
        update = checked(candidate, f"Waft_{version}_amd64.{kind}")
        current = install_linux(setup, installed, kind)
    if sys.platform == "linux":
        os.environ.update(GDK_BACKEND="x11", WEBKIT_DISABLE_DMABUF_RENDERER="1")
    sync = None
    if sys.argv[2:] == ["--sync"]:
        sys.path.insert(0, str(Path(__file__).resolve().parent))
        from candidate_sync import prepare_secret_service, probe
        if sys.platform == "linux":
            prepare_secret_service()
    else:
        require(not sys.argv[2:], "Unknown transition mode")
    launch(current, db, "released first start")
    if sys.argv[2:] == ["--sync"]:
        sync = stack.enter_context(probe(db, [current, incoming] if sys.platform == "darwin" else []))
    seed(db, sync.owner if sync else "demo-waftmail")
    baseline = snapshot(db, bool(sync))
    if sync:
        sync.advance()
    launch(current, db, "released reopen", sync=sync)
    require(snapshot(db, bool(sync)) == baseline, "Old client did not retain data")
    if sync:
        # NSIS restarts the new binary before passive_update returns.
        sync.advance()
    if kind in ("apple", "intel"):
        (installed / "Waft.app").rename(installed / "old.app")
        (stage / "Waft.app").rename(installed / "Waft.app")
    elif kind == "windows":
        passive_update(update)
        updated_language = nsis_language(version)
        require(updated_language and (not original_language or original_language == updated_language),
                "NSIS did not save or preserve the installer language")
        with current.open("rb") as binary:
            require(hashlib.file_digest(binary, "sha256").digest() != old_digest,
                    "NSIS did not replace the previous executable")
        print("NSIS /P /UPDATE /R replaced the installed executable", flush=True)
    else:
        current = install_linux(update, stage, kind)
    binary = stage / "squashfs-root/usr/bin/Waft" if kind == "AppImage" else current
    run("sh", "native/scripts/ci/check-release-binary.sh", "--packaged", "--identity", "production", binary.as_posix())
    launch(current, db, "GPUI upgrade", restarted=kind == "windows", sync=sync, force_exit=bool(sync))
    require(snapshot(db, bool(sync)) == baseline, "Data changed after installation")
    if sync:
        sync.advance()
    launch(current, db, "GPUI reopen", sync=sync)
    require(snapshot(db, bool(sync)) == baseline, "Data changed after reopening")
    if kind in ("apple", "intel"):
        (installed / "Waft.app").rename(stage / "Waft.app")
        (installed / "old.app").rename(installed / "Waft.app")
    elif kind == "windows":
        # Like /D=, NSIS expects the last _?= directory unquoted, even with spaces.
        # Passing argv as a list would quote the whole switch for "Waft Install".
        uninstaller = installed / "uninstall.exe"
        subprocess.run(f'"{uninstaller}" /S _?={installed}', check=True, timeout=150)
        require(not current.exists(), "GPUI executable remained after uninstall")
        subprocess.run(f'"{setup}" /S /D={installed}', check=True, timeout=150)
        nsis_language(previous)
        with current.open("rb") as binary:
            require(hashlib.file_digest(binary, "sha256").digest() == old_digest,
                    "Rollback did not restore the released executable")
        print("NSIS rollback restored the original executable bytes", flush=True)
    elif kind == "deb":
        current = install_linux(setup, installed, kind, downgrade=True)
    else:
        current = installed / "squashfs-root/AppRun"
    if sync:
        sync.advance()
    launch(current, db, "released rollback", sync=sync)
    require(snapshot(db, bool(sync)) == baseline, "Data changed on rollback")
    if sync:
        print("Installed transition passed with loopback sync. No public feed or provider refresh claim.")
    else:
        print("Offline transition passed: old version, GPUI, reopen, rollback. No login or in-app update claim.")


if __name__ == "__main__":
    with ExitStack() as stack:
        main(stack)
