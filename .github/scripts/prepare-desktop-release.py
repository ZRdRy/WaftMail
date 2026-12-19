"""Verify the signed platform attachments and assemble one GitHub Release."""

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

from release_notes import read_history, read_notes


def one_asset(directory: Path, filename: str) -> Path:
    matches = [path for path in directory.rglob(filename) if path.is_file()]
    if len(matches) != 1:
        raise ValueError(f"{directory.name}: expected one {filename}, found {len(matches)}")
    return matches[0]


def check_signature(asset: Path, version: str, pubkey: Path, scratch: Path) -> tuple[Path, str]:
    signature_path = asset.with_name(asset.name + ".sig")
    signature = signature_path.read_text(encoding="ascii").strip()
    decoded = base64.b64decode(signature, validate=True)
    lines = decoded.decode("utf-8").splitlines()
    if len(lines) != 4 or not lines[2].startswith("trusted comment: "):
        raise ValueError(f"{asset.name}: invalid Tauri signature")
    fields = lines[2].removeprefix("trusted comment: ").split("\t")
    versions = [field for field in fields if field.startswith("version:")]
    filenames = [field for field in fields if field.startswith("file:")]
    if versions != [f"version:{version}"] or filenames != [f"file:{asset.name}"]:
        raise ValueError(f"{asset.name}: signature is for another version or file")

    minisig = scratch / (asset.name + ".minisig")
    minisig.write_bytes(decoded)
    subprocess.run(
        ["minisign", "-V", "-q", "-m", str(asset), "-p", str(pubkey), "-x", str(minisig)],
        check=True,
    )
    return signature_path, signature


def verify_upgrade_path(repository: str, previous_tag: str, public_key: Path, scratch: Path,
                        manifest_url=None):
    """Check installed clients' three routes before changing Latest, including on resume.
    With `manifest_url`, check an earlier release by the manifest it was published with."""
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", previous_tag):
        raise ValueError("Missing previous stable release")
    base = f"https://github.com/{repository}/releases"
    endpoint = f"{base}/latest/download/latest.json"
    root = Path(__file__).resolve().parents[2]
    config = json.loads((root / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    updater = config["plugins"]["updater"]
    if (config["identifier"] != "app.waftmail.desktop" or config["productName"] != "Waft"
            or updater["endpoints"] != [endpoint] or updater["requireSignedVersion"] is not True
            or updater["windows"]["installMode"] != "passive"):
        raise ValueError("Installed application identity or update contract changed")

    def download(url, path):
        subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location",
                        "--proto", "=https", "--retry", "2", "--max-time", "180",
                        "--output", str(path), url], check=True)

    previous = scratch / "previous"
    previous.mkdir()
    download(manifest_url or endpoint, previous / "latest.json")
    manifest = json.loads((previous / "latest.json").read_text(encoding="utf-8"))
    version = previous_tag[1:]
    if manifest["version"] != version:
        raise ValueError("Latest does not point at the highest stable version" if manifest_url is None
                         else f"{previous_tag}: its manifest is for another version")
    for target, filename in {
        "darwin-aarch64": "Waft.app.tar.gz",
        "darwin-x86_64": "Waft_x64.app.tar.gz",
        "windows-x86_64": f"Waft_{version}_x64-setup.exe",
    }.items():
        item = manifest["platforms"][target]
        url = f"{base}/download/{previous_tag}/{filename}"
        if item["url"] != url:
            raise ValueError(f"{target}: unexpected published update URL")
        asset = previous / filename
        download(url, asset)
        (previous / (filename + ".sig")).write_text(item["signature"], encoding="ascii")
        check_signature(asset, version, public_key, previous)
        print(f"{previous_tag} {target}: previous payload verified with candidate public key")


def assemble(tag: str, repository: str, artifacts: Path, notes_path: Path, output: Path, key: str,
             previous_tag: str):
    version = tag.removeprefix("v")
    _, notes = read_notes(notes_path)
    mac = artifacts / "release-macos-arm64"
    mac_intel = artifacts / "release-macos-x64"
    windows = artifacts / "release-windows-x64"
    linux = artifacts / "release-linux-x64"
    dmg = one_asset(mac, f"Waft_{version}_aarch64.dmg")
    mac_update = one_asset(mac, "Waft.app.tar.gz")
    intel_dmg = one_asset(mac_intel, f"Waft_{version}_x64.dmg")
    intel_update = one_asset(mac_intel, "Waft_x64.app.tar.gz")
    setup = one_asset(windows, f"Waft_{version}_x64-setup.exe")
    deb = one_asset(linux, f"Waft_{version}_amd64.deb")
    appimage = one_asset(linux, f"Waft_{version}_amd64.AppImage")

    download = f"https://github.com/{repository}/releases/download/{tag}"
    platform_assets = {
        "darwin-aarch64": mac_update,
        "darwin-x86_64": intel_update,
        "windows-x86_64": setup,
    }
    # "notes" is what versions before 0.4.5 show. Newer ones read "history" and list every
    # version between the installed one and this one.
    history = read_history(notes_path.parent, tuple(int(part) for part in version.split(".")))
    manifest = {"version": version, "notes": notes, "history": history, "platforms": {}}
    attachments = [dmg, mac_update, intel_dmg, intel_update, setup, deb, appimage]

    with tempfile.TemporaryDirectory(prefix="waft-verification-", dir=artifacts.parent) as folder:
        scratch = Path(folder)
        public_key = scratch / "updater.pub"
        public_key.write_bytes(base64.b64decode(key.strip(), validate=True))
        verify_upgrade_path(repository, previous_tag, public_key, scratch)
        for target, asset in platform_assets.items():
            signature_file, signature = check_signature(asset, version, public_key, scratch)
            attachments.append(signature_file)
            manifest["platforms"][target] = {
                "url": f"{download}/{asset.name}",
                "signature": signature,
            }

    output.mkdir()
    sums = []
    for path in attachments:
        shutil.copy2(path, output / path.name)
        digest = hashlib.sha256()
        with (output / path.name).open("rb") as file:
            for block in iter(lambda: file.read(1024 * 1024), b""):
                digest.update(block)
        sums.append(f"{digest.hexdigest()}  {path.name}\n")
    (output / "SHA256SUMS.txt").write_text("".join(sums), encoding="ascii")
    (output / "latest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--tag", required=True)
    cli.add_argument("--previous-tag", required=True)
    cli.add_argument("--repository", required=True)
    cli.add_argument("--artifacts", type=Path, required=True)
    cli.add_argument("--notes", type=Path, required=True)
    cli.add_argument("--output", type=Path, required=True)
    args = cli.parse_args()
    if not re.fullmatch(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", args.tag):
        cli.error("expected a stable vMAJOR.MINOR.PATCH tag")
    key = os.getenv("WAFT_UPDATER_PUBLIC_KEY", "").strip()
    if not key:
        cli.error("set WAFT_UPDATER_PUBLIC_KEY to the release updater public key")
    try:
        assemble(args.tag, args.repository, args.artifacts, args.notes, args.output, key, args.previous_tag)
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        cli.exit(1, f"Release verification failed: {error}\n")


if __name__ == "__main__":
    main()
