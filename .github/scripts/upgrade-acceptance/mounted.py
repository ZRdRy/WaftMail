"""Launch the actual AppImage. Extracted AppRun and unpacked directories are insufficient."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess

import psutil

from released_ui import require


def checksum(file):
    # The distribution's PyGObject on the packaging VM uses Python 3.10.
    digest = hashlib.sha256()
    with file.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.digest()


def place(image, package):
    # No cross-device move or contact with a system application directory.
    require(package.is_file() and not package.is_symlink() and not image.is_symlink()
            and package.parent == image.parent, "image_location")
    temp = image.with_suffix(".partial")
    with package.open("rb") as src, temp.open("xb") as dst:
        shutil.copyfileobj(src, dst)
        dst.flush()
        os.fsync(dst.fileno())
    require(checksum(temp) == checksum(package), "image_digest")
    temp.chmod(0o700)
    temp.replace(image)
    require(checksum(image) == checksum(package), "installed_image_digest")


def match(image):
    # AppImage execs a different image under the launcher's PID. process_iter
    # may reuse a Process whose exe() still names the pre-exec launcher. Read
    # the kernel link anew, even when the PID and creation time didn't change.
    result = []
    for pid in psutil.pids():
        directory = Path("/proc") / str(pid)
        try:
            if directory.stat().st_uid != os.getuid():
                continue
            try:
                executable = Path(os.readlink(directory / "exe"))
            except PermissionError:
                # A non-dumpable service can share the runner UID. Never
                # ignore an inaccessible Waft, or substitute comm as proof.
                name = (directory / "comm").read_bytes().rstrip(b"\n")
                require(bool(name) and name.lower() not in (b"waft", b"waft.appimage"), "inaccessible_image")
                continue
            if executable.name != "Waft":
                continue
            proc = psutil.Process(pid)
            require(proc.uids().real == os.getuid(), "wrong_image_owner")
            env = proc.environ()
            if env.get("APPIMAGE") != str(image):
                continue
            appdir = Path(env.get("APPDIR", ""))
            require(appdir.is_absolute() and executable.resolve().is_relative_to(appdir.resolve()),
                    "unrelated_process")
            mountinfo = (directory / "mountinfo").read_text()
            require(any(line.split()[4] == str(appdir) and line.partition(" - ")[2].split()[0].startswith("fuse")
                        for line in mountinfo.splitlines()), "not_a_fuse_mount")
            require(proc.is_running() and Path(os.readlink(directory / "exe")) == executable,
                    "image_changed_during_check")
            result.append(proc)
        except (psutil.NoSuchProcess, FileNotFoundError, ProcessLookupError):
            continue
    require(len(result) <= 1, "duplicate_image_owners")
    return result[0] if result else None


def draft_volume(process, db, token):
    """AppImage data must survive unmount, outside the private FUSE bundle."""
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    mount = Path(process.environ()["APPDIR"]).resolve(strict=True)
    store = root / "data" / "app.waftmail.desktop"
    staged = store / "staged-attachments" / token
    require(db.resolve(strict=True) == store / "waftmail.sqlite" and staged.resolve(strict=True) == staged
            and not store.is_relative_to(mount) and staged.stat().st_dev == db.stat().st_dev
            and staged.stat().st_dev != mount.stat().st_dev, "mounted_draft_location")
    require(any(row.split()[4] == str(mount) and row.partition(" - ")[2].split()[0].startswith("fuse")
                for row in Path("/proc/self/mountinfo").read_text().splitlines()), "unobserved_mount")
    print("proof draft_on_profile_volume=1", flush=True)
    return mount


def after_unmount(mount):
    # Check only. The launcher owns its mount and may finish tearing it down
    # just after the application exits. Never unmount any other file system.
    from released_ui import until
    until(lambda: not any(row.split()[4] == str(mount) for row in
                          Path("/proc/self/mountinfo").read_text().splitlines()), "image_still_mounted", 15)
    print("proof source_image_unmounted=1", flush=True)


def verify_mounted(process):
    subprocess.run(["sh", "native/scripts/ci/check-release-binary.sh", "--packaged", "--identity",
                    "production", process.exe()], check=True, capture_output=True, timeout=40)
