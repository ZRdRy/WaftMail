#!/usr/bin/env python3
"""Run update_e2e with two real, isolated macOS test bundles.

From native/, after building the test flavour with scripts/package/package.sh:
    python3 -I scripts/package/smoke-macos-upgrade.py "path/to/Waft Native.app.tar.gz"
Use Waft Native_x64.app.tar.gz on Intel. --prepare-only checks the archive and compiles
the driver offline without opening a window. Requires the native Rust dependencies in
the local cargo cache. The window phase takes the same lock as scripts/e2e.sh.

Only a temporary copy of the GPUI test app gets an earlier synthetic version.
update_e2e's TestSigner creates a one-use key in memory for a 127.0.0.1 server.
The real updater locates and replaces its running .app. Its restart helper calls a
test launcher so the new executable always receives the same temporary --data-dir.
This does not exercise Launch Services, a published Tauri binary or a release key.
"""
import argparse
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import tarfile
import tempfile

NATIVE = Path(__file__).resolve().parents[2]
HELPERS = Path(__file__).resolve().with_name("macos-upgrade")
TARGETS = Path.home() / ".cargo" / "targets"


def archive_version(archive):
    with tarfile.open(archive, "r:gz") as package:
        # Allow only regular files/directories under the single test app.
        for entry in package:
            path = Path(entry.name)
            if (not path.parts or path.parts[0] != "Waft Native.app" or ".." in path.parts
                    or not (entry.isfile() or entry.isdir())):
                raise ValueError(f"Unexpected entry in test archive: {entry.name}")
        info = plistlib.loads(package.extractfile("Waft Native.app/Contents/Info.plist").read())
    if info["CFBundleIdentifier"] != "app.waft.native" or info["CFBundleExecutable"] != "waftmail-native":
        raise ValueError("Use a test-flavour package built on this Mac")
    version = info["CFBundleShortVersionString"]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version) or info["CFBundleVersion"] != version:
        raise ValueError("The package must have matching three-part version numbers")
    return version


def prepare(root, version, old):
    # Link read-only inputs. Both version records and the test driver are private copies.
    workspace = root / "repo/native"
    app = workspace / "apps/waftmail"
    app.parent.mkdir(parents=True)
    for name in ("src", "src-tauri", "public", "docs"):
        (workspace.parent / name).symlink_to(NATIVE.parent / name)
    for name in ("crates", "fixtures", "ui-reference", "vendor", "scripts", "rust-toolchain.toml", "Cargo.toml"):
        (workspace / name).symlink_to(NATIVE / name)
    for member in (NATIVE / "apps").iterdir():
        if member.name != app.name:
            (app.parent / member.name).symlink_to(member)
    shutil.copytree(NATIVE / "apps/waftmail", app)
    shutil.copyfile(NATIVE / "Cargo.lock", workspace / "Cargo.lock")
    for path in (app / "Cargo.toml", workspace / "Cargo.lock"):
        source = path.read_text()
        start = source.index('name = "waftmail-native"')
        marker = f'version = "{version}"'
        if source.index("version =", start) != source.index(marker, start):
            raise ValueError("Test package version differs from waftmail-native")
        path.write_text(source[:start] + source[start:].replace(marker, f'version = "{old}"', 1))
    with (HELPERS / "fixture.patch").open() as patch:
        subprocess.run(["patch", "-F0", "-t", "update_e2e.rs"], cwd=app / "tests", stdin=patch, check=True)
    return workspace


def compile_test(root, workspace, env):
    target = root / "target"
    target.mkdir()
    cache = TARGETS / "WaftMail-native-e2e/release"
    if cache.is_dir():
        # Clone the cache on APFS. Never build in the window suite's target directory.
        (NATIVE / "target").mkdir(exist_ok=True)
        subprocess.run(["lockf", "-k", NATIVE / "target/.e2e.lock", "cp", "-cR", cache,
                        target / "release"], check=True)
    stock = Path.home() / ".cargo/bin/cargo.rustup"
    cargo = stock if stock.is_file() else "cargo"
    build = subprocess.run([cargo, "test", "--release", "--locked", "--offline", "-p", "waftmail-native",
                            "--no-run", "--test", "update_e2e", "--message-format=json-render-diagnostics"],
                           cwd=workspace, env=dict(env, CARGO_TARGET_DIR=str(target)),
                           stdout=subprocess.PIPE, check=True)
    for line in build.stdout.splitlines():
        msg = json.loads(line)
        if msg.get("target", {}).get("name") == "update_e2e" and msg.get("executable"):
            return msg["executable"]
    raise RuntimeError("Cargo produced no update_e2e executable")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--prepare-only", action="store_true")
    args = parser.parse_args()
    if platform.system() != "Darwin":
        parser.error("macOS only")
    TARGETS.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="WaftMail-upgrade.", dir=TARGETS) as temp:
        root = Path(temp)
        archive = root / "test.app.tar.gz"
        shutil.copyfile(args.archive, archive)
        version = archive_version(archive)
        major, minor, patch = map(int, version.split("."))
        old, middle = "0.0.1", "0.0.2"
        if patch >= 2:
            old, middle = f"{major}.{minor}.{patch - 2}", f"{major}.{minor}.{patch - 1}"
        if (major, minor, patch) <= (0, 0, 2):
            parser.error("Need a version above 0.0.2 for two older versions")
        print(f"Isolated test upgrade {old} -> {version}", flush=True)
        workspace = prepare(root, version, old)
        env = {"HOME": str(Path.home()), "PATH": f"{Path.home()}/.cargo/bin:" + os.environ["PATH"], "LANG": "en_US.UTF-8",
               "TMPDIR": tempfile.gettempdir(), "CARGO_NET_OFFLINE": "true"}
        test = compile_test(root, workspace, env)
        if args.prepare_only:
            print("Compiled the upgrade test without launching the app.")
            return
        env.update(WAFT_TEST_ARCHIVE=str(archive), WAFT_TEST_MIDDLE=middle, WAFT_TEST_OFFERED=version,
                   WAFT_TEST_ROOT_FILE=str(root / "run-path"), WAFT_RESTART_LAUNCHER=str(HELPERS / "opener.sh"),
                   WAFT_SQLITE_CHECK=str(HELPERS / "check-data.py"))
        # A caller already holding the screen lock must not queue behind itself.
        if os.environ.get("WAFT_BUILD_LOCK_HELD") == "1" and os.environ.get("WAFT_LANE") == "build":
            env.update(WAFT_BUILD_LOCK_HELD="1", WAFT_LANE="build")
        subprocess.run([NATIVE / "scripts/locked.sh", "bash", HELPERS / "run.sh", test],
                       cwd=workspace / "apps/waftmail", env=env, check=True)


if __name__ == "__main__":
    main()
