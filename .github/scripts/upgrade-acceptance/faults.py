"""Faults only in an offline namespace and a dedicated disposable profile mount."""
from contextlib import contextmanager
import ctypes
import errno
import os
from pathlib import Path
import subprocess
import select
import struct
import threading
import time

import psutil

from released_ui import require, until


@contextmanager
def full_volume(directory):
    """Fill only a dedicated, small tmpfs with no pre-existing user data."""
    root = Path(os.environ["RUNNER_TEMP"]).resolve()
    require(directory.resolve() == root / "data" and root.name.startswith("waft-private.")
            and os.getuid() != 0 and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("GITHUB_ACTIONS") == "true"
            and directory.is_mount() and directory.stat().st_dev != root.stat().st_dev
            and not directory.is_symlink(), "not_disposable_volume")
    require(any(s.split()[4] == str(directory) and s.partition(" - ")[2].startswith("tmpfs ")
                for s in Path("/proc/self/mountinfo").read_text().splitlines()), "not_profile_tmpfs")
    stats = os.statvfs(directory)
    require(0 < stats.f_blocks * stats.f_frsize <= 256 * 1024**2, "volume_limit")
    fill = directory / "reserve"
    with fill.open("xb", buffering=0) as reserve:
        try:
            try:
                block = bytes(1024 * 1024)
                for _ in range(257):
                    reserve.write(block)
            except OSError as err:
                require(err.errno == errno.ENOSPC and os.statvfs(directory).f_bavail == 0, "not_enospc")
            else:
                raise RuntimeError("Dedicated capacity was not reached")
            yield
        finally:
            fill.unlink()
    require(os.statvfs(directory).f_bavail > 1024, "capacity_not_restored")


@contextmanager
def unavailable_service():
    """A private session bus with no activation files, separate from the real test vault.

    Count Secret Service calls only. No method arguments, replies or secrets are logged.
    """
    temp = Path(os.environ["RUNNER_TEMP"])
    address = "unix:path=" + str(temp / "empty-bus")
    config = temp / "empty-session.conf"
    require(not config.exists(), "preexisting_bus")
    config.write_text(
        "<busconfig><type>session</type><listen>" + address + "</listen>"
        "<policy context='default'><allow user='*'/><allow own='*'/>"
        "<allow send_destination='*'/><allow receive_sender='*' eavesdrop='true'/>"
        "<allow eavesdrop='true'/></policy></busconfig>", encoding="utf-8")
    bus = subprocess.Popen(["dbus-daemon", "--nofork", "--config-file=" + str(config)],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        until(lambda: (temp / "empty-bus").exists() and bus.poll() is None, "empty_bus_missing", 4)
        env = dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address)
        observer = subprocess.Popen(["stdbuf", "-oL", "dbus-monitor", "--session", "--profile",
                                     "type='method_call',destination='org.freedesktop.secrets'"], env=env,
                                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        try:
            seen = threading.Event()
            def count():
                for line in observer.stdout:
                    if line.startswith(b"mc") and b"org.freedesktop.secrets" in line:
                        seen.set()
            thread = threading.Thread(target=count, daemon=True)
            thread.start()
            time.sleep(0.4)
            require(observer.poll() is None and not seen.is_set(), "vault_monitor_not_ready")
            yield env, seen
        finally:
            observer.terminate()
            observer.wait(timeout=5)
            thread.join(timeout=2)
    finally:
        bus.terminate()
        bus.wait(timeout=5)


@contextmanager
def isolated_launch(binary, env=None):
    with psutil.Popen([str(binary)], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                      stderr=subprocess.DEVNULL) as process:
        try:
            yield process
        finally:
            if process.is_running():
                process.terminate()
                process.wait(timeout=12)


def second_open(binary, db, owner):
    # Launch normally while one process owns the original profile. Confirm the
    # sender of the handover exits and the original owner keeps its database.
    with isolated_launch(binary) as second:
        require(second.pid != owner.pid and second.wait(timeout=12) == 0, "handover_not_acknowledged")
    require(owner.is_running() and any(Path(f.path) == db for f in owner.open_files()), "owner_lost_db")
    print("proof duplicate_exit=0 original_db_owner=1", flush=True)


def capacity_probe(binary, db):
    # Watch file *names* only on this isolated profile. A full volume with an
    # application that never even tried to open the profile proves nothing.
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
    require(fd >= 0, "profile_watch_open")
    try:
        require(libc.inotify_add_watch(fd, os.fsencode(db.parent), 0x20) >= 0, "profile_watch")
        with full_volume(db.parent.parent), isolated_launch(binary) as process:
            touched = set()
            end = time.monotonic() + 12
            while time.monotonic() < end and b"waftmail.sqlite" not in touched:
                if select.select([fd], [], [], 0.2)[0]:
                    chunk = os.read(fd, 16384)
                    offset = 0
                    while offset < len(chunk):
                        _, _, _, size = struct.unpack_from("iIII", chunk, offset)
                        offset += 16
                        touched.add(chunk[offset:offset + size].split(b"\0", 1)[0])
                        offset += size
                elif process.poll() is not None:
                    break
            require(b"native-instance.lock" in touched and b"waftmail.sqlite" in touched, "profile_not_opened")
            time.sleep(3)
            require(process.poll() is None, "exit_on_full_profile")
    finally:
        os.close(fd)
    print("proof enospc=1 db_opened=1 capacity_restored=1", flush=True)


def credentials_probe(binary, db, sync, client):
    with unavailable_service() as (env, attempted), isolated_launch(binary, env) as proc:
        owner = client(binary, db)
        require(owner.pid == proc.pid, "vault_owner")
        require(attempted.wait(timeout=22), "no_secret_service_attempt")
        time.sleep(3)
        require(proc.poll() is None, "exit_while_vault_unavailable")
        with sync.mail.lock:
            require(not sync.mail.auth and not sync.mail.fetch and not sync.mail.counts["denied"],
                    "credentials_bypassed")
    print("proof service_unavailable=1 lookup_attempted=1 no_login=1", flush=True)
