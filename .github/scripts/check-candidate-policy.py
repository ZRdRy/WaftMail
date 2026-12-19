"""Read-only preflight for the rehearsal branch and the protected candidate tag."""
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile

import yaml

REPO = "peng2132/WaftMail"
BRANCH = "codex/gpui-acceptance-20261214"
# The last release built with Tauri, whose UI saves the accounts a candidate takes over.
LAST_TAURI = "0.4.8"
WORKFLOW = ".github/workflows/gpui-candidate.yml"
SCRIPTS = Path(__file__).resolve().parent


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def output(*command):
    return subprocess.check_output(command, text=True).strip()


def source(version):
    env = os.environ
    sha = env["GITHUB_SHA"]
    ref = env["GITHUB_REF"]
    require(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_EVENT_NAME"] == "push"
            and env["RUNNER_ENVIRONMENT"] == "github-hosted", "Unexpected build source")
    require(output("git", "rev-parse", "HEAD") == sha == output("git", "rev-parse", "origin/" + BRANCH),
            "Verify the exact tip of the acceptance branch")
    subprocess.run(["git", "merge-base", "--is-ancestor", "origin/main", sha], check=True)
    if ref == "refs/heads/" + BRANCH:
        print("Branch preflight only. No release environments or signing credentials.")
        return
    event = json.loads(Path(env["GITHUB_EVENT_PATH"]).read_text())
    require(re.fullmatch(r"refs/tags/v" + re.escape(version) + r"-rc\.[1-9][0-9]*", ref)
            and env["GITHUB_RUN_ATTEMPT"] == "1"
            and event["created"] and not event["deleted"] and not event["forced"]
            and event["after"] == sha and env["GITHUB_WORKFLOW_SHA"] == sha
            and env["GITHUB_WORKFLOW_REF"] == f"{REPO}/{WORKFLOW}@{ref}",
            "Expected a new lightweight candidate tag on the exact reviewed commit")


def workflow(path):
    return yaml.load(Path(path).read_text(), Loader=yaml.BaseLoader)


def separation(version):
    config = workflow(WORKFLOW)
    release = workflow(".github/workflows/release.yml")
    require(release["on"]["push"]["tags"] == ["v*", "!v*-rc.*"]
            and config["on"]["push"]["tags"] == ["v*-rc.*"],
            "Release and rehearsal tags must be disjoint")
    require(config["permissions"] == {"contents": "read"} and set(config["jobs"]) == {"preflight", "candidate"},
            "Candidate must be read-only")
    for name, job in config["jobs"].items():
        require("permissions" not in job and ("environment" in job) == (name == "candidate"),
                "Only candidate jobs can use platform environments")
        for step in job["steps"]:
            require("upload-artifact" not in step.get("uses", "") and "gh release" not in step.get("run", ""),
                    "Candidates must stay on the runner")
    build = config["jobs"]["candidate"]
    require(build["needs"] == "preflight" and "github.ref_type == 'tag'" in build["if"]
            and "github.workflow_ref" in build["if"], "Signing must require a candidate tag")
    # Run the installed clients in a fresh step after signature verification.
    # Do not let a signing or repository token leak into the mail fixture.
    handoff, rehearsal = build["steps"][-2:]
    require(handoff.get("run") == "python -IB .github/scripts/upgrade-acceptance/candidate_handoff.py"
            and set(handoff) == {"name", "run"},
            "The old UI must create its own credentials before the seeded rehearsal")
    require(rehearsal.get("run") == "python -I native/scripts/ci/candidate-transition.py rehearse"
            and set(rehearsal) == {"name", "run"}
            and not any("secrets." in v or "github.token" in v for v in build.get("env", {}).values()),
            "The final installed mailbox check must run unconditionally without signing secrets")
    platforms = {row["target"]: row["environment"] for row in build["strategy"]["matrix"]["include"]}
    require(platforms == {
        "aarch64-apple-darwin": "macos-release", "x86_64-apple-darwin": "macos-release",
        "x86_64-pc-windows-msvc": "windows-release", "x86_64-unknown-linux-gnu": "linux-release",
    }, "Unexpected platform signing environment")
    require("--candidate" not in Path(".github/workflows/release.yml").read_text(),
            "The public workflow must not select the candidate mode")
    subprocess.run(["bash", "-n", "native/scripts/package/package.sh"], check=True)
    subprocess.run(["bash", "-n", ".github/scripts/verify-gpui-macos.sh"], check=True)
    # Reject accidental use of the new mode before the builder runs.
    for ref in ("refs/heads/" + BRANCH, "refs/tags/v" + version):
        result = subprocess.run(["bash", "native/scripts/package/package.sh", "--flavour", "production", "--candidate"],
                                env=dict(os.environ, GITHUB_REF=ref), capture_output=True, text=True)
        require(result.returncode != 0 and "candidate builds require" in result.stderr,
                "Branch and stable tag must reject candidate mode")
    print("Verified separate workflows, read-only permissions and rejected branch and stable tag builds.")


def previous_signatures(previous, latest=True):
    # Authenticate the installed generation with the configured public key, then
    # exercise the cross-platform verifier on exactly the same bytes as minisign.
    release = runpy.run_path(str(SCRIPTS / "prepare-desktop-release.py"))
    verify = runpy.run_path(str(SCRIPTS / "verify-gpui-candidate.py"))["verify_signature"]
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        public = root / "updater.pub"
        public.write_bytes(base64.b64decode(os.environ["WAFT_UPDATER_PUBLIC_KEY"].strip(), validate=True))
        # An earlier release than Latest is read from the manifest published with it.
        tagged = None if latest else f"https://github.com/{REPO}/releases/download/v{previous}/latest.json"
        release["verify_upgrade_path"](REPO, "v" + previous, public, root, tagged)
        hashes = {}
        for filename in ("Waft.app.tar.gz", "Waft_x64.app.tar.gz", f"Waft_{previous}_x64-setup.exe"):
            asset = root / "previous" / filename
            verify(asset, previous, public)
            hashes[filename] = hashlib.sha256(asset.read_bytes()).hexdigest()
        with asset.open("r+b") as test_file:
            changed = test_file.read(1)[0] ^ 1
            test_file.seek(0)
            test_file.write(bytes([changed]))
        try:
            verify(asset, previous, public)
        except ValueError:
            print("Modified copy rejected. Three published updates verified with both verifiers.")
        else:
            raise SystemExit("Modified update was accepted")
        return hashes


if __name__ == "__main__":
    version = json.loads(Path("package.json").read_text())["version"]
    source(version)
    separation(version)
    subprocess.run([sys.executable, "-B", ".github/scripts/check-desktop-packaging.py", "v" + version], check=True)
    subprocess.run([sys.executable, "-B", ".github/scripts/release_notes.py", f"docs/releases/v{version}.md"],
                   check=True, stdout=subprocess.DEVNULL)
    latest = output("gh", "api", f"repos/{REPO}/releases/latest", "--jq", ".tag_name")
    require(re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", latest)
            and tuple(map(int, latest[1:].split("."))) < tuple(map(int, version.split("."))),
            "Candidate must be newer than the installed release")
    # The handover drives the last Tauri release's own UI (upgrade-acceptance/old_*_ui.py), so it
    # starts from that release after GPUI releases too. Latest's updates must still verify.
    if latest[1:] != LAST_TAURI:
        previous_signatures(latest[1:])
    digests = previous_signatures(LAST_TAURI, latest=latest[1:] == LAST_TAURI)
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        print("version=" + version, "previous=" + LAST_TAURI, "digests=" + json.dumps(digests), sep="\n", file=out)
