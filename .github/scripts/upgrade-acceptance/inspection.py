"""Fetch a single checksum-pinned, already built package, never a release candidate."""
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import zipfile


REPO = "peng2132/WaftMail"
RUN_ID = 50137389401
REVISION = "d9e650a08d972326f4cf42efa0c6818df5babf12"
# These are the upload ID and GitHub archive digest from the protected main
# push. Every job pins the exact bytes, including SHA256SUMS inside the ZIP.
LINUX = (17158295593, "e097bf23cf36d0fdbf2f0d7eea7cba05f011e737a6017601fc5752386d5c68f8")
PACKAGE = "waftmail-native-package-production-x86_64-unknown-linux-gnu"


def check(ok):
    if not ok:
        raise SystemExit("Inspection build origin, member or digest mismatch")


def intact(asset, expected):
    with asset.open("rb") as f:
        return expected == [hashlib.file_digest(f, "sha256").hexdigest()]


def reject_damage(asset, expected):
    # The installer never receives a corrupt file. Check the same decision
    # function on an interrupted copy before allowing the intact package.
    damaged = asset.with_suffix(".incomplete")
    try:
        with asset.open("rb") as source, damaged.open("xb") as target:
            target.write(source.read(8192))
        check(0 < damaged.stat().st_size < asset.stat().st_size and not intact(damaged, expected))
        if asset.suffix == ".deb":
            # Independently exercise the real package reader on an incomplete
            # data member. Never install or execute the damaged copy.
            valid = subprocess.run(["dpkg-deb", "--contents", asset], capture_output=True, timeout=40)
            partial = subprocess.run(["dpkg-deb", "--contents", damaged], capture_output=True, timeout=40)
            check(valid.returncode == 0 and valid.stdout and partial.returncode != 0)
            print("proof deb_contents=intact_only partial_read_rejected=1", flush=True)
    finally:
        damaged.unlink(missing_ok=True)
    print("proof partial_package_rejected=1 by=inspection_checksum", flush=True)


def fetch(directory, *, asset_id, digest, package, files):
    check(os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
          and os.environ.get("GITHUB_REPOSITORY") == REPO and os.environ.get("GITHUB_EVENT_NAME") == "push"
          and os.environ.get("GITHUB_REF") == "refs/heads/codex/gpui-acceptance-20261214")
    route = f"repos/{REPO}/actions/artifacts/{asset_id}"
    meta = json.loads(subprocess.check_output(["gh", "api", route], timeout=20))
    source = meta["workflow_run"]
    check(meta["id"] == asset_id and meta["name"] == package and not meta["expired"]
          and meta["digest"] == "sha256:" + digest and source["id"] == RUN_ID
          and source["head_sha"] == REVISION and source["head_branch"] == "main"
          and source["head_repository_id"] == source["repository_id"])
    directory.mkdir(mode=0o700)
    archive = directory / "inspection.zip"
    with archive.open("xb") as output:
        subprocess.run(["gh", "api", route + "/zip"], stdout=output, check=True, timeout=150)
    with archive.open("rb") as data:
        check(hashlib.file_digest(data, "sha256").hexdigest() == digest)
    with zipfile.ZipFile(archive) as z:
        check(z.testzip() is None)
        for name in [*files, "SHA256SUMS.txt"]:
            check(z.namelist().count(name) == 1)
            info = z.getinfo(name)
            check(not stat.S_ISLNK(info.external_attr >> 16) and 0 < info.file_size < 1024**3)
            data = z.read(info)
            with (directory / name).open("xb") as f:
                f.write(data)
        rows = (directory / "SHA256SUMS.txt").read_text("ascii").splitlines()
        for name in files:
            matches = [row.split()[0] for row in rows if len(row.split()) == 2
                       and row.split()[1].lstrip("*") == name]
            if os.environ.get("FAULTS") == "1":
                reject_damage(directory / name, matches)
            check(intact(directory / name, matches))
    archive.unlink()
    print(f"inspect origin={RUN_ID} archive={asset_id} matched=1 signed_candidate=0", flush=True)


if __name__ == "__main__":
    delivery = os.environ["DELIVERY"]
    check(delivery in ("deb", "AppImage"))
    fetch(Path(os.environ["RUNNER_TEMP"]) / "inspected", asset_id=LINUX[0], digest=LINUX[1], package=PACKAGE,
          files=[f"Waft_0.5.0_amd64.{delivery}"])
