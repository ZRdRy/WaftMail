"""Fetch existing, pinned installations before isolating the guest from the network."""
import base64
import os
from pathlib import Path
import runpy
import subprocess
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from inspection import REPO, check, fetch, intact

MANIFEST = "e5b4e691353d7f950513ce9906700389ff672afeab209d5d30792b49f99661a9"
BUILDS = {
    "windows": (
        "x86_64-pc-windows-msvc", "Waft_0.4.8_x64-setup.exe", "Waft_0.5.0_x64-setup.exe",
        "49131ea507537d82a12374ae91e6d266fb8a1c2b3d76101f2dc30885a15aef64",
        17158698457, "82d4a0e9abd7297c5286bf0ecd8848b466064df7ad24a2521f68cc6b9826e1b2"),
    "apple": (
        "aarch64-apple-darwin", "Waft.app.tar.gz", "Waft.app.tar.gz",
        "f9794a311281a5425d47d06ef704dbf2e803447a139b28f5a37fb4fcf92e77e6",
        17182752923, "832e12324a36317c67c9cf44383b2f91df1a554e73b4ec4127229ca5a129def9"),
    "intel": (
        "x86_64-apple-darwin", "Waft_x64.app.tar.gz", "Waft_x64.app.tar.gz",
        "9b70fc8ded51a9f48052832ac7ad49c58d24c75cbfa4a623b797243210d643d4",
        17184050752, "1c1a5895427721d3ab0ee73989da6e3c9223563c740875a9cd5edc0fd089fca6"),
}


def prepare(target):
    triple, old, incoming, checksum, uid, archive_hash = BUILDS[target]
    root = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    if os.environ.get("WAFT_OFFLINE_UPDATE") == "1":
        # Negative discovery only. No manifest injection or 0.5.0 payload on the guest.
        check(not (root / "inspected").exists())
        print("proof negative_check=1 incoming_payload=0", flush=True)
    else:
        fetch(root / "inspected", asset_id=uid, digest=archive_hash, files=[incoming],
              package="waftmail-native-package-production-" + triple)
    folder = root / "previous"
    folder.mkdir(mode=0o700)
    subprocess.run(["gh", "release", "download", "v0.4.8", "--repo", REPO,
                    "-p", old, "-p", old + ".sig", "-p", "SHA256SUMS.txt"],
                   cwd=folder, timeout=120, check=True)
    manifest = folder / "SHA256SUMS.txt"
    check(intact(manifest, [MANIFEST]))
    matches = [r.split()[0] for r in manifest.read_text("ascii").splitlines()
               if len(r.split()) == 2 and r.split()[1].lstrip("*") == old]
    check(matches == [checksum] and intact(folder / old, matches))
    key = folder / "updater.pub"
    key.write_bytes(base64.b64decode(os.environ["WAFT_UPDATER_PUBLIC_KEY"].strip(), validate=True))
    verify = runpy.run_path(str(HERE.parent / "verify-gpui-candidate.py"))["verify_signature"]
    verify(folder / old, "0.4.8", key)
    print("previous version=0.4.8 manifest=1 asset=1 updater_signature=1", flush=True)


if __name__ == "__main__":
    prepare(os.environ["DELIVERY"])
