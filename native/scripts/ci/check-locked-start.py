"""Confirm the duplicate-start regression on the verified Linux parent binary."""

import fcntl
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile


def reproduce(archive):
    if sys.platform != "linux" or os.environ.get("GITHUB_ACTIONS") != "true":
        raise SystemExit("The parent comparison requires an isolated Linux runner")
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as tmp:
        root = Path(tmp)
        binary = root / "waftmail-native"
        with zipfile.ZipFile(archive) as bundle:
            if bundle.namelist() != [binary.name]:
                raise SystemExit("Unexpected parent binary archive")
            with bundle.open(binary.name) as source, binary.open("xb") as dest:
                shutil.copyfileobj(source, dest)
        binary.chmod(0o700)
        profile = root / "empty"
        profile.mkdir()
        # Hold the same advisory lock as File::try_lock on Linux. There is no
        # listener yet, as during a slow startup. Never use a populated profile.
        with (profile / "native-instance.lock").open("xb") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            db = profile / "waftmail.sqlite"
            process = subprocess.Popen([binary, "--data-dir", profile], cwd=root,
                                       stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                deadline = time.monotonic() + 10
                while time.monotonic() < deadline:
                    if db.is_file():
                        with db.open("rb") as stream:
                            if stream.read(16) == b"SQLite format 3\0":
                                print("Parent created a SQLite database while another process held the profile lock")
                                return
                    if process.poll() is not None:
                        break
                    time.sleep(0.05)
                raise SystemExit("Parent did not reproduce the locked-profile write")
            finally:
                if process.poll() is None:
                    process.kill()
                process.wait(timeout=10)


if __name__ == "__main__":
    reproduce(sys.argv[1])
