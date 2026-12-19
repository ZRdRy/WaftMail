"""Negative and positive controls for the VM-only upgrade path. No installed app here."""
import base64
import hashlib
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import candidate_handoff as proof

SCRIPTS = HERE.parent
CHECKOUT = "a" * 40
REF = "refs/tags/v0.5.0-rc.123"
EVENT = dict(created=True, forced=False, deleted=False, ref=REF, after=CHECKOUT)
ENV = dict(GITHUB_ACTIONS="true", GITHUB_REPOSITORY=proof.REPO, RUNNER_ENVIRONMENT="github-hosted",
           GITHUB_EVENT_NAME="push", GITHUB_REF_TYPE="tag", GITHUB_REF=REF, GITHUB_RUN_ATTEMPT="1",
           GITHUB_WORKFLOW_REF=f"{proof.REPO}/{proof.WORKFLOW}@{REF}", GITHUB_WORKFLOW_SHA=CHECKOUT,
           GITHUB_SHA=CHECKOUT, PREVIOUS="0.4.8", VERSION="0.5.0", RUNNER_ARCH="ARM64",
           TARGET="aarch64-apple-darwin")


class Handoff(unittest.TestCase):
    def test_only_five_paths(self):
        observed = []
        for triple, os_name, arch, deliveries in (
            ("aarch64-apple-darwin", "darwin", "ARM64", ("apple",)),
            ("x86_64-apple-darwin", "darwin", "X64", ("intel",)),
            ("x86_64-pc-windows-msvc", "win32", "X64", ("windows",)),
            ("x86_64-unknown-linux-gnu", "linux", "X64", ("AppImage", "deb")),
        ):
            actual = proof.validate_source(dict(ENV, TARGET=triple, RUNNER_ARCH=arch), EVENT, CHECKOUT, os_name)
            self.assertEqual(actual, deliveries)
            observed.extend(actual)
        self.assertEqual(len(set(observed)), 5)

    def test_candidate_version_follows_its_tag(self):
        # A later GPUI candidate still takes over from 0.4.8, under its own tag and file names.
        ref = "refs/tags/v0.5.1-rc.2"
        later = dict(ENV, VERSION="0.5.1", GITHUB_REF=ref, GITHUB_WORKFLOW_REF=f"{proof.REPO}/{proof.WORKFLOW}@{ref}")
        self.assertEqual(proof.validate_source(later, dict(EVENT, ref=ref), CHECKOUT, "darwin"), ("apple",))
        for version, tag, previous in (("0.5.1", REF, "0.4.8"), ("0.4.9", "refs/tags/v0.4.9-rc.1", "0.4.8"),
                                       ("0.5.01", "refs/tags/v0.5.01-rc.1", "0.4.8"), ("0.5.1", ref, "0.5.0")):
            env = dict(later, VERSION=version, PREVIOUS=previous, GITHUB_REF=tag,
                       GITHUB_WORKFLOW_REF=f"{proof.REPO}/{proof.WORKFLOW}@{tag}")
            with self.subTest(version=version, tag=tag, previous=previous), self.assertRaises(ValueError):
                proof.validate_source(env, dict(EVENT, ref=tag), CHECKOUT, "darwin")
        with patch.dict(os.environ, VERSION="0.5.1"):
            self.assertEqual(proof.files("windows")[:2], ("Waft_0.4.8_x64-setup.exe", "Waft_0.5.1_x64-setup.exe"))
            self.assertEqual(proof.files("deb")[1], "Waft_0.5.1_amd64.deb")

    def test_wrong_source_never_installs(self):
        for key, value in (
            ("GITHUB_REF", "refs/heads/main"), ("GITHUB_REF", "refs/tags/v0.5.0"),
            ("GITHUB_REF_TYPE", "branch"), ("GITHUB_WORKFLOW_REF", "release.yml"),
            ("GITHUB_WORKFLOW_SHA", "b" * 40), ("GITHUB_SHA", "b" * 40), ("RUNNER_ARCH", "X64"),
            ("GITHUB_REPOSITORY", "another/repo"), ("GITHUB_EVENT_NAME", "pull_request"),
            ("GITHUB_RUN_ATTEMPT", "2"), ("RUNNER_ENVIRONMENT", "self-hosted"),
            ("PREVIOUS", "0.4.7"), ("VERSION", "0.5.1"), ("TARGET", "unknown"),
        ):
            with self.subTest(key=key), self.assertRaises(ValueError):
                proof.validate_source({**ENV, key: value}, EVENT, CHECKOUT, "darwin")
        for key, value in (("created", False), ("forced", True), ("deleted", True),
                           ("after", "b" * 40), ("ref", REF + "1")):
            with self.subTest(key=key), self.assertRaises(ValueError):
                proof.validate_source(ENV, {**EVENT, key: value}, CHECKOUT, "darwin")

    def test_no_signing_credentials_or_runner_ipc(self):
        for secret in proof.SECRETS:
            with self.subTest(key=secret), self.assertRaises(ValueError):
                proof.validate_source({**ENV, secret: "fixture"}, EVENT, CHECKOUT, "darwin")
        hidden = dict(GITHUB_OUTPUT="x", GITHUB_ENV="x", ACTIONS_RUNTIME_TOKEN="x",
                      WAFT_OUTLOOK_CLIENT_ID="x", WAFT_DIRECT_ROLLBACK="x", RUNNER_TRACKING_ID="x")
        with patch.dict(os.environ, {**ENV, **hidden}, clear=True):
            self.assertFalse(hidden.keys() & proof.guest_env(Path("test"), "apple").keys())

    def test_separate_fresh_profiles(self):
        with tempfile.TemporaryDirectory() as folder:
            data = Path(folder).resolve()
            paths = [data / "db" / proof.SERVICE, data / "vault" / proof.SERVICE]
            proof.clean_start(paths)
            for entry in paths:
                entry.mkdir(parents=True)
            with self.assertRaises(ValueError):
                proof.clean_start(paths)
            with self.assertRaises(ValueError):
                proof.quarantine(paths)
            (paths[0] / "waftmail.sqlite").write_bytes(b"example")
            proof.quarantine(paths)
            proof.clean_start(paths)
            self.assertEqual((paths[0].with_name(proof.SERVICE + ".saved-by-ui")
                              / "waftmail.sqlite").read_bytes(), b"example")
            paths[0].symlink_to(data / "missing")
            with self.assertRaises(ValueError):
                proof.clean_start(paths)

    def test_staging_is_bound_to_bytes_and_platform(self):
        for kind in ("apple", "intel", "windows", "AppImage", "deb"):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as folder, \
                    patch.dict(os.environ, VERSION=ENV["VERSION"]):
                root = Path(folder).resolve()
                source = root / ("transition-" + kind) / "previous"
                source.mkdir(parents=True)
                new = root / "output"
                new.mkdir()
                before, after, _ = proof.files(kind)
                for target, asset, value in ((source, before, b"old"), (new, after, b"new")):
                    (target / asset).write_bytes(value)
                    (target / "SHA256SUMS.txt").write_text(hashlib.sha256(value).hexdigest()
                                                         + "  " + asset + "\n", encoding="ascii")
                with self.assertRaises(ValueError):
                    proof.stage(root, new, kind)
                with patch.object(proof, "MANIFEST", proof.digest(source / "SHA256SUMS.txt")), \
                        patch.object(proof, "files", return_value=(before, after, proof.digest(source / before))):
                    staged = proof.stage(root, new, kind)
                    self.assertEqual((staged / "inspected" / after).read_bytes(), b"new")
                    self.assertEqual(((staged if kind in proof.LINUX_OLD else staged / "previous")
                                      / before).read_bytes(), b"old")
                    with self.assertRaises(FileExistsError):
                        proof.stage(root, new, kind)
                    (new / after).write_bytes(b"altered")
                    with self.assertRaises(ValueError):
                        proof.stage(root, new, kind)

    def test_missing_or_ambiguous_digests(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "package").write_bytes(b"fixture")
            line = proof.digest(root / "package") + " *package\n"
            for invalid in ("", line * 2, line.replace("package", "other")):
                (root / "SHA256SUMS.txt").write_text(invalid, encoding="ascii")
                with self.assertRaises(ValueError):
                    proof.verified_asset(root, "package")
            (root / "link").symlink_to(root / "package")
            with self.assertRaises(ValueError):
                proof.digest(root / "link")

    def test_candidate_order_and_permissions(self):
        policy = runpy.run_path(str(SCRIPTS / "check-candidate-policy.py"))
        policy["separation"]("0.5.0")


class UpdateContract(unittest.TestCase):
    def test_five_assembled_installers_three_routes_and_released_hook(self):
        # Both generations use this single ephemeral fixture key. Neither the
        # real public feed nor a production signing secret is needed.
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            private, public = root / "fixture.key", root / "fixture.pub"
            subprocess.run(["minisign", "-G", "-W", "-s", private, "-p", public], check=True, capture_output=True)
            key = base64.b64encode(public.read_bytes()).decode("ascii")
            release = runpy.run_path(str(SCRIPTS / "prepare-desktop-release.py"))
            verify = runpy.run_path(str(SCRIPTS / "verify-gpui-candidate.py"))["verify_signature"]
            base = "https://github.com/peng2132/WaftMail/releases"
            previous = {"version": "0.4.8", "platforms": {}}
            assets, output = root / "input", root / "output"
            fixture = {}
            old_dir = root / "legacy"
            old_dir.mkdir()
            for target, job, filename in (
                ("darwin-aarch64", "macos-arm64", "Waft.app.tar.gz"),
                ("darwin-x86_64", "macos-x64", "Waft_x64.app.tar.gz"),
                ("windows-x86_64", "windows-x64", "Waft_{version}_x64-setup.exe"),
            ):
                for version in ("0.4.8", "0.5.0"):
                    name = filename.format(version=version)
                    dest = old_dir if version == "0.4.8" else assets / ("release-" + job)
                    dest.mkdir(parents=True, exist_ok=True)
                    package = dest / name
                    package.write_bytes((target + "-" + version).encode("ascii"))
                    sig = dest / (name + ".minisig")
                    subprocess.run(["minisign", "-S", "-s", private, "-m", package, "-x", sig,
                                    "-t", f"version:{version}\tfile:{name}"], capture_output=True, check=True)
                    signature = base64.b64encode(sig.read_bytes()).decode("ascii")
                    sig.unlink()
                    (dest / (name + ".sig")).write_text(signature, encoding="ascii")
                    verify(package, version, public)
                    if version == "0.4.8":
                        url = f"{base}/download/v{version}/{name}"
                        previous["platforms"][target] = dict(url=url, signature=signature)
                        fixture[url] = package
            for job, name in (("macos-arm64", "Waft_0.5.0_aarch64.dmg"), ("macos-x64", "Waft_0.5.0_x64.dmg"),
                              ("linux-x64", "Waft_0.5.0_amd64.deb"), ("linux-x64", "Waft_0.5.0_amd64.AppImage")):
                dest = assets / ("release-" + job)
                dest.mkdir(exist_ok=True)
                (dest / name).write_bytes(b"installer fixture")
            fixture[base + "/latest/download/latest.json"] = old_dir / "latest.json"
            (old_dir / "latest.json").write_text(json.dumps(previous), encoding="utf-8")
            real_run = subprocess.run

            def local_only(command, **opts):
                if command[0] == "minisign":
                    return real_run(command, **opts)
                self.assertEqual(command[0], "curl")
                shutil.copyfile(fixture[command[-1]], command[command.index("--output") + 1])

            with patch.object(subprocess, "run", local_only):
                release["assemble"]("v0.5.0", proof.REPO, assets, Path("docs/releases/v0.5.0.md"),
                                    output, key, "v0.4.8")
            manifest = json.loads((output / "latest.json").read_text(encoding="utf-8"))
            self.assertEqual(len(list(output.iterdir())), 12)
            for target, name in (("darwin-aarch64", "Waft.app.tar.gz"), ("darwin-x86_64", "Waft_x64.app.tar.gz"),
                                 ("windows-x86_64", "Waft_0.5.0_x64-setup.exe")):
                item = manifest["platforms"][target]
                self.assertEqual(item["url"], f"{base}/download/v0.5.0/{name}")
                self.assertEqual(item["signature"], (output / (name + ".sig")).read_text("ascii").strip())
                verify(output / name, "0.5.0", public)
            subprocess.run(["node", HERE / "old_update_contract.mjs", output / "latest.json"], check=True)
            for name in ("Waft.app.tar.gz", "Waft_x64.app.tar.gz", "Waft_0.5.0_x64-setup.exe"):
                with (output / name).open("ab") as stream:
                    stream.write(b"corrupt")
                with self.assertRaises(ValueError):
                    verify(output / name, "0.5.0", public)


if __name__ == "__main__":
    unittest.main(verbosity=2)
