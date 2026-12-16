"""Verify the desktop updater can install and reopen a native macOS test package.

From the repository root, with the desktop crates cached and the Mac unlocked:
    python3 -I tests/native/tauri-upgrade/run.py "path/to/Waft Native.app.tar.gz"

The test uses Tauri's mock runtime with the desktop lockfile's real updater.
It replaces a disposable bundle, then launches the new app directly twice.
It does not exercise the React UI, Launch Services or a published release.
"""
import argparse
import os
from pathlib import Path
import platform
import plistlib
import re
import runpy
import shutil
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
NATIVE = REPO / "native"
TARGETS = Path.home() / ".cargo/targets"


def compile_driver(work, env):
    # Use the shipped plugin and its dependency versions without adding Tauri
    # to the native workspace, or changing the desktop's dependencies.
    lock = (REPO / "src-tauri/Cargo.lock").read_text()
    manifest = ['[package]', 'name = "waft-upgrade-check"', 'version = "0.1.0"',
                'edition = "2021"', '[profile.dev]', 'debug = 0', '[dependencies]']
    for name in ("tauri", "tauri-plugin-updater", "serde_json", "ring", "blake2"):
        versions = re.findall(rf'(?m)^name = "{name}"\nversion = "([^"]+)"', lock)
        if len(versions) != 1:
            raise ValueError(f"Ambiguous desktop dependency: {name}")
        extra = ', default-features = false, features = ["test"]' if name == "tauri" else ""
        manifest.append(f'{name} = {{ version = "={versions[0]}"{extra} }}')
    manifest.append('base64 = "=0.22.1"')
    (work / "Cargo.toml").write_text("\n".join(manifest) + "\n")
    (work / "Cargo.lock").write_text(lock)
    # Reuse the GPUI test signer. No signing material is read from the machine.
    module = (NATIVE / "crates/waftmail-core/src/updater.rs").read_text()
    start = module.index("pub mod testing {")
    end = module.index("\n}", start) + 2
    (work / "src").mkdir()
    (work / "src/main.rs").write_text((HERE / "main.rs").read_text() + "\n" + module[start:end] + "\n")
    cargo = Path.home() / ".cargo/bin/cargo.rustup"
    target = TARGETS / "WaftMail-tauri-upgrade-test"
    # Only the temporary manifest changes. Resolve offline and reuse this dedicated cache.
    subprocess.run([cargo if cargo.is_file() else "cargo", "build", "--offline"],
                   cwd=work, env=dict(env, CARGO_TARGET_DIR=str(target)), check=True)
    driver = work / "check-upgrade"
    shutil.copy2(target / "debug/waft-upgrade-check", driver)
    return driver


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, nargs="?")
    parser.add_argument("--prepare-only", action="store_true")
    args = parser.parse_args()
    if platform.system() != "Darwin" or (not args.archive and not args.prepare_only):
        parser.error("Requires macOS and a test archive unless preparing the driver only")
    TARGETS.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="WaftMail-tauri-upgrade.", dir=TARGETS) as tmp:
        work = Path(tmp)
        env = dict(PATH=f"{Path.home()}/.cargo/bin:" + os.environ["PATH"], HOME=str(Path.home()),
                   TMPDIR=tempfile.gettempdir(), LANG="en_US.UTF-8",
                   RUSTUP_TOOLCHAIN=re.search(r'channel\s*=\s*"([^"]+)"', (REPO / "rust-toolchain.toml").read_text())[1])
        if "CARGO_BUILD_JOBS" in os.environ:
            env["CARGO_BUILD_JOBS"] = os.environ["CARGO_BUILD_JOBS"]
        driver = compile_driver(work, env)
        if args.prepare_only:
            return
        archive = work / "Waft Native.app.tar.gz"
        shutil.copyfile(args.archive, archive)
        validate = runpy.run_path(str(NATIVE / "scripts/package/smoke-macos-upgrade.py"))["archive_version"]
        version = validate(archive)
        root = work / "Apps With Space"
        root.mkdir()
        home = work / "isolated-home"
        home.mkdir()
        subprocess.run([driver, archive, root, version], env=dict(env, HOME=str(home), CFFIXED_USER_HOME=str(home)),
                       cwd=work, check=True, timeout=120)
        bundle = root / "Waft Native.app"
        info = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
        if info["CFBundleShortVersionString"] != version:
            raise RuntimeError("Installed app version differs from the signed package")
        # Build and download without tying up a desktop window. Serialize just the two launches.
        if os.environ.get("WAFT_BUILD_LOCK_HELD") == "1":
            if os.environ.get("WAFT_LANE") != "build":
                raise RuntimeError("The test lane may not open an application window")
            env.update(WAFT_BUILD_LOCK_HELD="1", WAFT_LANE="build")
        call = ("from pathlib import Path; import runpy, sys; "
                "runpy.run_path(sys.argv[1])['launch'](*map(Path, sys.argv[2:]))")
        subprocess.run([NATIVE / "scripts/locked.sh", "python3", "-I", "-c", call,
                        HERE / "launch.py", bundle, root, NATIVE], cwd=NATIVE, env=env, check=True)


if __name__ == "__main__":
    main()
