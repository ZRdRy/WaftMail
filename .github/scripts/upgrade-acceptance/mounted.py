"""Launch the actual AppImage. Extracted AppRun and unpacked directories are insufficient."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess

import psutil

from released_ui import require


def checksum(file):
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").digest()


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
    result = []
    for proc in psutil.process_iter(["exe", "uids"]):
        if proc.info["uids"].real != os.getuid() or not proc.info["exe"]:
            continue
        executable = Path(proc.info["exe"])
        if executable.name != "Waft":
            continue
        try:
            env = proc.environ()
            if env.get("APPIMAGE") != str(image):
                continue
            appdir = Path(env.get("APPDIR", ""))
            require(appdir.is_absolute() and executable.resolve().is_relative_to(appdir.resolve()),
                    "unrelated_process")
            mountinfo = Path(f"/proc/{proc.pid}/mountinfo").read_text()
            require(any(line.split()[4] == str(appdir) and line.partition(" - ")[2].split()[0].startswith("fuse")
                        for line in mountinfo.splitlines()), "not_a_fuse_mount")
            result.append(proc)
        except (psutil.NoSuchProcess, FileNotFoundError):
            continue
    require(len(result) <= 1, "duplicate_image_owners")
    return result[0] if result else None


def verify_mounted(process):
    subprocess.run(["sh", "native/scripts/ci/check-release-binary.sh", "--packaged", "--identity",
                    "production", process.exe()], check=True, capture_output=True, timeout=40)
