"""Pre-install failures on a disposable Mac. The installed release stays signed and intact."""
import errno
import os
from pathlib import Path
import plistlib
import shutil
import stat
import subprocess
import tempfile

from released_ui import require


def guest():
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    require(os.uname().sysname == "Darwin" and os.geteuid() != 0
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("GITHUB_REPOSITORY") == "peng2132/WaftMail"
            and os.environ.get("WAFT_LOCAL_ONLY") == "mac"
            and os.environ.get("WAFT_STAGE_ONLY") == "1", "staging_guest")
    return root


def disk_image(*args):
    result = subprocess.run(["/usr/bin/hdiutil", *args], timeout=50, check=True, capture_output=True,
                            stdin=subprocess.DEVNULL)
    return result.stdout


def interrupted_copy(archive, digest):
    root = guest()
    require(archive.is_file() and archive.resolve(strict=True).parent == root / "inspected"
            and not archive.is_symlink() and archive.stat().st_size > 4 * 1024 * 1024, "incoming_archive")
    # Keep the mount point outside any temporary directory that is removed
    # recursively. No detach-by-device-index and no writes to host volumes.
    wd = Path(tempfile.mkdtemp(dir=root))
    image = wd / "stage.dmg"
    mount = wd / "volume"
    mount.mkdir()
    disk_image("create", "-quiet", "-size", "64m", "-layout", "NONE", "-fs", "HFS+",
               "-volname", "WaftStage", image)
    mounted = plistlib.loads(disk_image("attach", "-plist", "-nobrowse", "-noautoopen",
                                        "-mountpoint", mount, image))
    owners = [entry for entry in mounted["system-entities"]
              if entry.get("mount-point") and Path(entry["mount-point"]).resolve() == mount]
    require(len(owners) == 1 and os.path.ismount(mount) and not mount.is_symlink()
            and mount.stat().st_dev != root.stat().st_dev, "private_volume")
    try:
        info = os.statvfs(mount)
        size = info.f_frsize * info.f_blocks
        free = info.f_frsize * info.f_bavail
        require(8 * 1024**2 < free <= size <= 72 * 1024**2, "unbounded_volume")
        reserve = mount / "occupancy"
        stage = mount / "update.part"
        with reserve.open("xb", buffering=0) as file:
            # Leave enough space to distinguish a mid-copy failure from
            # failure to create the file. Never exceed the verified limit.
            chunk = bytes(1024**2)
            for _ in range((free // len(chunk)) - 2):
                require(file.write(chunk) == len(chunk), "short_fill")
            os.fsync(file.fileno())
        try:
            with archive.open("rb") as source, stage.open("xb") as destination:
                shutil.copyfileobj(source, destination, 65536)
                destination.flush()
                os.fsync(destination.fileno())
        except OSError as error:
            require(error.errno == errno.ENOSPC, "expected_no_space")
        else:
            require(False, "copy_unexpectedly_fit")
        require(stage.is_file() and 0 < stage.stat().st_size < archive.stat().st_size
                and digest(stage) != digest(archive), "missing_truncated_archive")
        stage.unlink()
        reserve.unlink()
        print("proof private_image=1 staging_enospc=1 incomplete=1 installed_partial=0", flush=True)
    finally:
        disk_image("detach", "-quiet", mount)
    require(not mount.is_mount(), "still_mounted")
    image.unlink()
    if mount.exists():
        mount.rmdir()
    wd.rmdir()


def read_only_destination(bundle):
    root = guest()
    parent = bundle.parent
    target = parent / "uncommitted.app"
    require(bundle.resolve(strict=True) == root / "Waft Install" / "Waft.app"
            and not target.exists() and not target.is_symlink()
            and parent.stat().st_uid == os.getuid(), "wrong_destination")
    mode = stat.S_IMODE(parent.stat().st_mode)
    require(mode == 0o700, "expected_private_parent")
    parent.chmod(0o500)
    try:
        try:
            bundle.rename(target)
        except PermissionError as error:
            require(error.errno in (errno.EACCES, errno.EPERM), "unexpected_access_error")
        else:
            require(False, "unexpected_bundle_move")
    finally:
        parent.chmod(mode)
        if not bundle.exists() and target.exists():
            target.rename(bundle)
    require(bundle.is_dir() and not target.exists(), "old_bundle_lost")
    print("proof readonly_parent=1 replacement_refused=1 original_in_place=1", flush=True)
