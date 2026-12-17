"""Synthetic PR events and Actions evidence. No checkout or network required."""
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from test_failed_checks import APPLE, CASE, FIX, INTEL, LINUX, REPO, SHA, UNITS, WINDOWS, job, selector


def failure(title, *steps, **fields):
    return job(title, **fields) | {
        "name": title,
        "steps": [dict(name=s, status="completed", conclusion="failure") for s in steps],
    }


class PRRetryTest(unittest.TestCase):
    def setUp(self):
        repo = dict(id=42, full_name=REPO)
        head = dict(ref=selector.ACCEPTANCE, sha=FIX, repo=repo)
        base = dict(ref="main", sha="c" * 40, repo=repo)
        self.pr = dict(number=105, head=head, base=base)
        self.old = dict(number=105, head=head | {"sha": SHA}, base=base)
        self.event = dict(action="synchronize", pull_request=self.pr)
        self.source = dict(id=123, run_number=10, run_attempt=1, head_sha=SHA, head_branch=head["ref"],
                           event="pull_request", path=".github/workflows/ci.yml", head_repository=repo,
                           repository=repo, status="completed", conclusion="cancelled", pull_requests=[self.old])
        self.window = failure(f"GPUI / {APPLE}", selector.WINDOW)
        self.data = {
            "window-report.json": dict(failed=[CASE], counts=dict(failed=1), passed=[], ignored=[]),
            "unit-failures.json": UNITS, "reader-failures.json": {"failed": ["wide_mail"]},
        }

    def plan(self, scope="windows@apple", *, jobs=None, source=None, parents=(SHA,), tree="1", push=False):
        jobs = jobs if jobs is not None else [self.window]
        responses = {"runs/123": self.source | (source or {}),
                     "runs/123/jobs?per_page=100": dict(jobs=jobs, total_count=len(jobs))}
        message = "Fix\n" + (f"\nGPUI-PR-Retry: 123 {scope}\n" if scope else "")
        header = "".join(f"parent {sha}\n" for sha in parents)
        commits = {FIX: f"tree {tree * 40}\n{header}\n{message}", SHA: f"tree {'2' * 40}\n\n"}

        def cat(command):
            self.assertEqual(command[:3], ["git", "cat-file", "commit"])
            return commits[command[3]].encode()  # The synthetic merge SHA has no entry.

        with tempfile.TemporaryDirectory() as directory:
            event, output, summary = (Path(directory) / name for name in ("event", "output", "summary"))
            event.write_text(json.dumps(dict(head_commit=dict(message=message)) if push else self.event))
            env = dict(GITHUB_EVENT_NAME="push" if push else "pull_request", GPUI_PR_PROBE="false" if push else "true",
                       GITHUB_SHA="d" * 40, GITHUB_REPOSITORY=REPO, GITHUB_RUN_NUMBER="11",
                       GITHUB_EVENT_PATH=str(event), GITHUB_OUTPUT=str(output), GITHUB_STEP_SUMMARY=str(summary))
            with (patch.object(selector, "os", SimpleNamespace(environ=env)),
                  patch.object(selector.subprocess, "check_output", side_effect=cat),
                  patch.object(selector, "fetch", side_effect=lambda path: json.dumps(responses[path])),
                  patch.object(selector, "report", side_effect=lambda run, name, file, row: self.data[file]) as read):
                selector.plan()
            self.reports = [call.args[1] for call in read.call_args_list]
            if not output.exists():
                return {}
            return {key: json.loads(value) for key, value in
                    (line.split("=", 1) for line in output.read_text().splitlines())}

    def test_real_head_with_early_reports_from_full_ci_or_repeated_probe(self):
        for probe in (False, True):
            prefix = "PR fix / Failed checks · " if probe else "GPUI / "
            installer = "PR fix / GPUI installer" if probe else "GPUI / Package"
            jobs = [failure(prefix + APPLE, selector.WINDOW, conclusion="cancelled"),
                    failure(prefix + LINUX, selector.UNIT, id=2, status="in_progress", conclusion=None),
                    failure(prefix + INTEL, selector.READER, id=3),
                    failure(f"{installer} ({WINDOWS})", selector.PRODUCTION_PACKAGE, id=4)]
            result = self.plan("windows@apple unit@linux reader@intel package@windows", jobs=jobs)
            self.assertIs(result["requested"], True)
            rows = {r["name"]: r for r in result["matrix"]["include"]}
            self.assertEqual(rows[APPLE]["cases"], [CASE])
            self.assertEqual(rows[LINUX]["units"], UNITS)
            self.assertEqual(rows[INTEL]["reader_targets"], ["wide_mail"])
            self.assertEqual([(r["name"], r["production_only"]) for r in result["packages"]["include"]],
                             [(WINDOWS, True)])
            self.assertEqual(self.reports, [("pr-fix-" if probe else "") + name for name in (
                "window-report-aarch64-apple-darwin", "unit-failures-x86_64-unknown-linux-gnu",
                "reader-failures-x86_64-apple-darwin")])

    def test_missing_package_upload_is_only_repaired_with_its_own_build(self):
        name = f"GPUI / Package ({WINDOWS})"
        upload = "Upload production inspection package"
        rows = self.plan("package@windows", jobs=[
            failure(name, selector.PRODUCTION_PACKAGE, upload)])["packages"]["include"]
        self.assertTrue(rows[0]["production_only"])
        for steps in ((upload,), ("Build and bundle the test flavour", upload)):
            with self.assertRaises(SystemExit):
                self.plan("package@windows", jobs=[failure(name, *steps)])

    def test_no_push_duplicate_or_implicit_probe(self):
        self.assertEqual(self.plan(push=True), {})
        self.assertEqual(self.plan(None), {"requested": False})
        self.event["action"] = "opened"
        self.assertEqual(self.plan(), {"requested": False})
        self.event["action"] = "synchronize"
        for side, fields in (("head", dict(ref="topic")), ("head", dict(repo={"full_name": "fork/repo"})),
                             ("base", dict(ref="release"))):
            with patch.dict(self.pr[side], fields):
                self.assertEqual(self.plan(), {"requested": False})

    def test_reject_wrong_source_pr_base_or_revision(self):
        for change in (dict(id=321), dict(run_number=11), dict(event="push"), dict(head_branch="topic"),
                       dict(path=".github/workflows/native.yml"), dict(head_repository={"full_name": "fork/repo"}),
                       dict(head_sha=FIX), dict(pull_requests=[]), dict(conclusion="success")):
            with self.subTest(change=change), self.assertRaises(SystemExit):
                self.plan(source=change)
        for change in (dict(number=106), dict(base=self.old["base"] | {"sha": FIX}),
                       dict(head=self.old["head"] | {"sha": FIX}), dict(head=self.old["head"] | {"repo": {"id": 43}})):
            with self.subTest(change=change), self.assertRaises(SystemExit):
                self.plan(source=dict(pull_requests=[self.old | change]))
        for options in (dict(parents=()), dict(parents=(SHA, FIX)), dict(tree="2")):
            with self.subTest(options=options), self.assertRaises(SystemExit):
                self.plan(**options)

    def test_reject_unmapped_incomplete_or_wrong_attempt(self):
        for change in (dict(name=APPLE), dict(name=f"PR fix / {APPLE}"), dict(run_id=321), dict(run_attempt=2),
                       dict(head_sha=FIX), dict(conclusion="success"), dict(steps=[]),
                       dict(steps=[dict(name=selector.WINDOW, status="completed", conclusion="cancelled")]),
                       dict(steps=[dict(name=selector.WINDOW, status="in_progress", conclusion="failure")]),
                       dict(steps=self.window["steps"] * 2),
                       dict(steps=failure(APPLE, selector.WINDOW, "unknown")["steps"])):
            with self.subTest(change=change), self.assertRaises(SystemExit):
                self.plan(jobs=[self.window | change])

    def test_reject_wildcards_other_selectors_and_missing_evidence(self):
        for scope in ("windows", "windows@apple windows@apple", "windows@apple unit@linux", "fixed@apple",
                      "windows@apple\nmore", "windows@apple\nGPUI-PR-Retry: 123 windows@apple",
                      "windows@apple\nGPUI-Gaps: apple-fonts", "windows@apple\nGPUI-Retry: 123 windows"):
            with self.subTest(scope=scope), self.assertRaises(SystemExit):
                self.plan(scope)
        self.data["reader-failures.json"] = {"failed": ["unknown"]}
        with self.assertRaises(SystemExit):
            self.plan("reader@intel", jobs=[failure(f"GPUI / {INTEL}", selector.READER)])

    def test_ci_only_exception_does_not_relax_main_parent_rule(self):
        with (patch.object(selector, "commit_info", return_value=("1", [SHA])),
              patch.object(selector.subprocess, "check_output", return_value=b".github/workflows/ci.yml\0")):
            self.assertTrue(selector.selector_only(FIX, selector.CI_FILES))
            self.assertFalse(selector.selector_only(FIX))
