"""Keep the verified packages on their own disposable runner, including on public repos."""

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys


def download(old, asset, kind):
    old.mkdir(parents=True)
    subprocess.run(["gh", "release", "download", "v" + os.environ["PREVIOUS"],
                    "--repo", "peng2132/WaftMail", "--pattern", asset,
                    "--pattern", "SHA256SUMS.txt", "--dir", old], check=True)
    if kind not in ("deb", "AppImage"):
        # Pin downloads to the exact payload verified against Latest at preflight.
        expected = json.loads(os.environ["OLD_DIGESTS"])[asset]
        with (old / asset).open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
                raise SystemExit("Prior update differs from the signed bytes verified at preflight")
    # gpui-transition checks both generations' SHA256SUMS before launching.


def rehearse(root, kind):
    # Check before invoking any installer or the old executable. The previous
    # payload download needs GH_TOKEN, but this later step must not inherit it.
    if any(os.environ.get(k) for k in (
            "GH_TOKEN", "GITHUB_TOKEN", "APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD",
            "APPLE_ID", "APPLE_TEAM_ID", "APPLE_PASSWORD", "APPLE_API_KEY", "APPLE_API_KEY_PATH",
            "APPLE_PROVISIONING_PROFILE",
            "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD")):
        raise SystemExit("Unexpected signing or repository credential in the installation step")
    env = dict(os.environ, RUNNER_TEMP=str(root))
    shutil.copytree("gpui-release", root / "candidate")
    cmd = [sys.executable, "-I", ".github/scripts/gpui-transition.py", kind, "--sync"]
    if kind in ("deb", "AppImage"):
        # Each path starts from a clean profile. AppImage runs first so the
        # installed DEB cannot affect its desktop integration.
        # The signed job exercises two package paths in the same VM. Keep both
        # the at-rest keyrings and the daemon control sockets separate.
        runtime = root / "runtime"
        runtime.mkdir(mode=0o700)
        env["XDG_RUNTIME_DIR"] = str(runtime)
        env["XDG_DATA_HOME"] = str(root / "data")
        cmd.insert(0, "native/scripts/ci/x11-session.sh")
    print(f"{kind} {env['PREVIOUS']} -> {env['VERSION']} -> {env['PREVIOUS']}", flush=True)
    subprocess.run(cmd, env=env, check=True)


if __name__ == "__main__":
    if (os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.environ.get("GITHUB_ACTIONS") != "true"
            or os.environ.get("GITHUB_REF_TYPE") != "tag"):
        raise SystemExit("Only on disposable hosted candidate runners")
    previous = os.environ["PREVIOUS"]
    paths = {
        "aarch64-apple-darwin": [("apple", "Waft.app.tar.gz")],
        "x86_64-apple-darwin": [("intel", "Waft_x64.app.tar.gz")],
        "x86_64-pc-windows-msvc": [("windows", f"Waft_{previous}_x64-setup.exe")],
        "x86_64-unknown-linux-gnu": [(kind, f"Waft_{previous}_amd64.{kind}") for kind in ("AppImage", "deb")],
    }
    for kind, asset in paths[os.environ["TARGET"]]:
        root = Path(os.environ["RUNNER_TEMP"]).resolve() / ("transition-" + kind)
        if sys.argv[1:] == ["download"]:
            download(root / "previous", asset, kind)
        elif sys.argv[1:] == ["rehearse"]:
            rehearse(root, kind)
        else:
            raise SystemExit("Expected download or rehearse")
