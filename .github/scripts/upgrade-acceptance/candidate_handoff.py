"""Use the released UI before the separate, pre-seeded candidate rehearsal.

Runs only on the original signing VM, after verification and with no signing
credentials. A package handover cannot assert updater discovery or OAuth.
"""
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from desktop_packages import BUILDS, MANIFEST
from inspection import REPO

WORKFLOW = ".github/workflows/gpui-candidate.yml"
SERVICE = "app.waftmail.desktop"
LINUX = "x86_64-unknown-linux-gnu"
LINUX_OLD = {
    "AppImage": "6da2c25a7a7ca8632072e4ba001cb6ca6202eeaedd106755ce2cb6141ff633a4",
    "deb": "b8c157687b444b92b03f634c983fa82735f80537fd028e0b1f4447ae8b28c027",
}
TRIPLES = {
    BUILDS["apple"][0]: ("darwin", "ARM64", ("apple",)),
    BUILDS["intel"][0]: ("darwin", "X64", ("intel",)),
    BUILDS["windows"][0]: ("win32", "X64", ("windows",)),
    LINUX: ("linux", "X64", ("AppImage", "deb")),
}
SECRETS = (
    "APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD", "APPLE_SIGNING_IDENTITY", "APPLE_TEAM_ID",
    "APPLE_PROVISIONING_PROFILE",
    "APPLE_ID", "APPLE_PASSWORD", "APPLE_API_KEY", "APPLE_API_KEY_PATH", "GH_TOKEN", "GITHUB_TOKEN",
    "TAURI_SIGNING_PRIVATE_KEY", "TAURI_SIGNING_PRIVATE_KEY_PASSWORD",
)


def require(valid, reason):
    if not valid:
        raise ValueError(reason)


def validate_source(env, event, checkout, platform):
    ref = env.get("GITHUB_REF", "")
    require(env.get("GITHUB_ACTIONS") == "true" and env.get("GITHUB_REPOSITORY") == REPO
            and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("GITHUB_EVENT_NAME") == "push" and env.get("GITHUB_REF_TYPE") == "tag"
            and env.get("GITHUB_RUN_ATTEMPT") == "1"
            and candidate(env.get("VERSION"))
            and re.fullmatch(r"refs/tags/v" + re.escape(env["VERSION"]) + r"-rc\.[1-9][0-9]*", ref)
            and env.get("GITHUB_WORKFLOW_REF") == f"{REPO}/{WORKFLOW}@{ref}"
            and re.fullmatch(r"[a-f0-9]{40}", checkout)
            and env.get("GITHUB_WORKFLOW_SHA") == env.get("GITHUB_SHA") == checkout
            and event.get("after") == checkout and event.get("ref") == ref
            and event.get("created") is True and event.get("forced") is False
            and event.get("deleted") is False, "unexpected candidate source")
    require(env.get("PREVIOUS") == "0.4.8" and candidate(env.get("VERSION"))
            and not any(env.get(k) for k in SECRETS), "unsafe candidate environment")
    target = env.get("TARGET")
    require(target in TRIPLES and TRIPLES[target][:2] == (platform, env.get("RUNNER_ARCH")),
            "runner does not match package")
    return TRIPLES[target][2]


def candidate(version):
    # The release this candidate becomes, newer than 0.4.8, the last Tauri release (PREVIOUS).
    parts = re.fullmatch(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", version or "")
    return bool(parts) and tuple(map(int, parts.groups())) >= (0, 5, 0)


def files(kind):
    version = os.environ["VERSION"]
    require(candidate(version), "unexpected candidate version")
    if kind in LINUX_OLD:
        return (f"Waft_0.4.8_amd64.{kind}", f"Waft_{version}_amd64.{kind}", LINUX_OLD[kind])
    old, new, checksum = BUILDS[kind][1:4]
    if kind == "windows":
        new = f"Waft_{version}_x64-setup.exe"
    return old, new, checksum


def digest(file):
    require(file.is_file() and not file.is_symlink() and file.stat().st_size > 0, "invalid payload")
    with file.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verified_asset(folder, name, pinned=None):
    checksum = digest(folder / name)
    manifest = folder / "SHA256SUMS.txt"
    require(manifest.is_file() and not manifest.is_symlink(), "invalid manifest")
    if pinned is not None:
        require(digest(manifest) == MANIFEST, "unrecognized old manifest")
    records = [line.split(maxsplit=1) for line in manifest.read_text("ascii").splitlines()]
    listed = [h for h, asset in records if asset in (name, "*" + name)]
    require(listed == [checksum] and (pinned is None or pinned == checksum), "unexpected payload digest")
    return checksum


def stage(temp, output, kind):
    old, new, expected = files(kind)
    original = temp / ("transition-" + kind) / "previous"
    require(original.resolve(strict=True) == original and output.resolve(strict=True) == output,
            "unexpected package root")
    before = verified_asset(original, old, expected)
    after = verified_asset(output, new)
    require(before != after, "identical application packages")
    # These are private copies for the existing offline drivers.
    # Never download an inspection artifact for a candidate run.
    root = temp / ("saved-by-ui-" + kind)
    root.mkdir(mode=0o700)
    prior = root if kind in LINUX_OLD else root / "previous"
    if prior != root:
        prior.mkdir(mode=0o700)
    (root / "inspected").mkdir(mode=0o700)
    for source, destination, checksum in (
        (original / old, prior / old, before), (output / new, root / "inspected" / new, after)
    ):
        shutil.copyfile(source, destination)
        require(digest(destination) == checksum, "copy integrity")
    print(f"UI proof path={kind} old_sha256={before} candidate_sha256={after}", flush=True)
    return root


def guest_env(root, kind):
    # Do not pass runner command files, job tokens or provider configuration
    # to the UI, its subprocesses or the mailbox. Keep desktop settings.
    env = {k: v for k, v in os.environ.items()
           if not k.upper().startswith(("GITHUB_", "RUNNER_", "ACTIONS_", "WAFT_", "APPLE_", "TAURI_",
                                        "GH_", "GIT_", "SSH_"))
           and not k.upper().endswith(("_TOKEN", "_PASSWORD", "_SECRET", "_PRIVATE_KEY"))}
    for key in ("GITHUB_ACTIONS", "GITHUB_REPOSITORY", "GITHUB_REF", "GITHUB_EVENT_NAME", "GITHUB_SHA",
                "GITHUB_WORKFLOW_REF", "GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ATTEMPT", "RUNNER_ENVIRONMENT"):
        env[key] = os.environ[key]
    env.update(RUNNER_TEMP=str(root), DELIVERY=kind, WAFT_CANDIDATE_UI="1",
               WAFT_STAGE_ONLY="0", WAFT_EDITOR_ONLY="0", WAFT_OFFLINE_UPDATE="0",
               FAULTS="1" if kind in LINUX_OLD else "0", INBOX_ONLY="0")
    return env


def profile_paths(kind):
    if kind in LINUX_OLD:
        return []  # offline-linux.sh allocates and owns a separate home and keyring.
    if kind == "windows":
        return [Path(os.environ[key]).resolve(strict=True) / SERVICE for key in ("APPDATA", "LOCALAPPDATA")]
    return [Path.home().resolve(strict=True) / "Library" / "Application Support" / SERVICE]


def clean_start(paths):
    for folder in paths:
        require(not os.path.lexists(folder), "existing app profile")


def quarantine(paths):
    # The guest started empty. Keep its synthetic profiles intact until the
    # VM is destroyed so the following seeded test must create its own.
    for folder in paths:
        require(folder.is_dir() and not folder.is_symlink() and not folder.is_junction()
                and folder.resolve(strict=True) == folder, "unexpected UI profile")
    if paths:
        require((paths[0] / "waftmail.sqlite").is_file(), "missing old UI database")
    for folder in paths:
        saved = folder.with_name(SERVICE + ".saved-by-ui")
        require(not os.path.lexists(saved), "existing isolated profile")
        folder.rename(saved)
    clean_start(paths)


def run_ui(kind, root):
    env = guest_env(root, kind)
    paths = profile_paths(kind)
    clean_start(paths)
    if kind in ("apple", "intel"):
        env["WAFT_LOCAL_ONLY"] = "mac"
        for script, tool in (("native/scripts/window-id.swift", "waft-transition-window-id"),
                             (HERE / "mac_controls.swift", "waft-mac-controls")):
            subprocess.run(["swiftc", script, "-o", root / tool], env=env, check=True, timeout=150)
        command = [sys.executable, "-IB", HERE / "old_macos_ui.py"]
    elif kind == "windows":
        command = ["powershell.exe", "-NoProfile", "-NonInteractive", "-File", HERE / "offline-windows.ps1"]
    else:
        if kind == "AppImage":
            require(os.access("/dev/fuse", os.R_OK | os.W_OK), "missing FUSE")
        else:
            source = root / files(kind)[0]
            for asset, version in ((source, "0.4.8"), (root / "inspected" / files(kind)[1], os.environ["VERSION"])):
                for field, expected in (("Package", "waft"), ("Architecture", "amd64"), ("Version", version)):
                    actual = subprocess.check_output(["dpkg-deb", "-f", asset, field], text=True, timeout=15)
                    require(actual.strip() == expected, "wrong DEB metadata")
            subprocess.run(["sudo", "-n", "apt-get", "-q", "--no-remove", "--no-install-recommends",
                            "install", "-y", source], env=env, check=True, timeout=160)
        command = ["bash", HERE / "offline-linux.sh"]
    subprocess.run(command, env=env, check=True)
    quarantine(paths)
    print(f"candidate-ui path={kind} cold_sync=1 rollback=1 discovery=unverified "
          "oauth_refresh=unverified release_gate=unchanged", flush=True)


def main():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text("utf-8"))
    checkout = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True, timeout=15).strip()
    kinds = validate_source(os.environ, event, checkout, sys.platform)
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    output = Path.cwd().resolve(strict=True) / "gpui-release"
    require(output.resolve(strict=True) == output, "redirected output")
    verify = runpy.run_path(str(HERE.parent / "verify-gpui-candidate.py"))["verify_candidate"]
    verify(os.environ["TARGET"], output, os.environ["VERSION"])
    for kind in kinds:
        run_ui(kind, stage(root, output, kind))


if __name__ == "__main__":
    try:
        main()
    except (Exception, SystemExit) as error:
        # Never dump arguments, platform paths, UI contents or subprocess output here.
        print("candidate-ui incomplete:", type(error).__name__, flush=True)
        sys.exit(1)
