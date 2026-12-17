"""Synthetic PR events and Actions evidence. No checkout or network required."""
from copy import deepcopy
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from test_failed_checks import APPLE, CASE, FIX, INTEL, LINUX, REPO, SHA, UNITS, WINDOWS, job, selector


PRODUCT = "e" * 40
SELECTOR = b"native/scripts/ci/failed-checks.py\0"
SELECTOR_TEST = b"native/scripts/ci/test_failed_pr.py\0"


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
        self.old = deepcopy(self.pr)
        self.old["head"]["sha"] = SHA
        self.event = dict(action="synchronize", before=SHA, after=FIX, pull_request=self.pr)
        self.source = dict(id=123, run_number=10, run_attempt=1, head_sha=SHA, head_branch=head["ref"],
                           event="pull_request", path=".github/workflows/ci.yml", head_repository=repo,
                           repository=repo, status="completed", conclusion="cancelled", pull_requests=[self.old])
        self.window = failure(f"GPUI / {APPLE}", selector.WINDOW)
        self.data = {
            "window-report.json": dict(failed=[CASE], counts=dict(failed=1), passed=[], ignored=[]),
            "unit-failures.json": UNITS, "reader-failures.json": {"failed": ["wide_mail"]},
        }

    def recovery(self):
        # Run 122 failed the window case on PRODUCT. Its direct fix (SHA) only
        # reached selection in run 123. FIX corrects that selector, one hop only.
        blocked = self.source | dict(conclusion="failure", pull_requests=[deepcopy(self.pr)],
                                     head_commit=dict(id=SHA, tree_id="2" * 40))
        original = deepcopy(blocked) | dict(id=122, run_number=9, head_sha=PRODUCT,
                                            head_commit=dict(id=PRODUCT, tree_id="3" * 40))
        select = failure("PR fix / Identify previously failed checks", "Run python3 native/scripts/ci/failed-checks.py")
        select["steps"].insert(0, dict(name="Check retry selection on synthetic failures",
                                       status="completed", conclusion="success"))
        jobs = [select, failure("PR fix / Confirm requested coverage", id=2), failure("verify", id=3),
                job(WINDOWS, id=4, conclusion="skipped")]
        window = failure(f"GPUI / {WINDOWS}", selector.WINDOW, id=5, run_id=122, head_sha=PRODUCT)
        return SimpleNamespace(blocked=blocked, jobs=jobs, original=original, window=window,
                               parents=(PRODUCT,), message="Fix\n\nGPUI-PR-Retry: 122 windows@windows\n",
                               changed=SELECTOR + SELECTOR_TEST)

    def plan(self, scope="windows@apple", *, jobs=None, source=None, parents=(SHA,), tree="1", push=False,
             recovery=None):
        if recovery:
            jobs, source = recovery.jobs, recovery.blocked
        jobs = jobs if jobs is not None else [self.window]
        responses = {"runs/123": self.source | (source or {}),
                     "runs/123/jobs?per_page=100": dict(jobs=jobs, total_count=len(jobs))}
        message = "Fix\n" + (f"\nGPUI-PR-Retry: 123 {scope}\n" if scope else "")
        header = "".join(f"parent {sha}\n" for sha in parents)
        commits = {FIX: f"tree {tree * 40}\n{header}\n{message}", SHA: f"tree {'2' * 40}\n\n"}
        if recovery:
            responses["runs/122"] = recovery.original
            responses["runs/122/jobs?per_page=100"] = dict(jobs=[recovery.window], total_count=1)
            header = "".join(f"parent {sha}\n" for sha in recovery.parents)
            commits[SHA] = f"tree {'2' * 40}\n{header}\n{recovery.message}"
        diffs = []

        def cat(command):
            if command[:2] == ["git", "diff"]:
                self.assertIsNotNone(recovery)
                self.assertEqual(command, ["git", "diff", "--name-only", "--no-renames", "-z", SHA, FIX])
                self.assertFalse(diffs)
                diffs.append(command)
                return recovery.changed
            self.assertEqual(command[:3], ["git", "cat-file", "commit"])
            return commits[command[3]].encode()  # Neither the synthetic merge nor PRODUCT is checked out.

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
            if recovery:
                self.assertEqual(len(diffs), 1)
                read.assert_called_once_with(122, "window-report-x86_64-pc-windows-msvc",
                                             "window-report.json", recovery.window)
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

    def test_associated_pr_can_follow_the_head_but_the_run_is_pinned(self):
        moved = dict(pull_requests=[deepcopy(self.pr)])
        result = self.plan(source=moved)
        self.assertEqual(result["matrix"]["include"][0]["cases"], [CASE])
        with self.assertRaises(SystemExit):
            self.plan(source=moved | dict(head_sha=FIX))
        for field, value in (("before", PRODUCT), ("after", SHA), ("before", None), ("after", None)):
            with self.subTest(field=field, value=value), patch.dict(self.event), self.assertRaises(SystemExit):
                if value is None:
                    del self.event[field]
                else:
                    self.event[field] = value
                self.plan(source=moved)

    def test_reject_wrong_source_pr_base_or_revision(self):
        for change in (dict(id=321), dict(run_number=11), dict(event="push"), dict(head_branch="topic"),
                       dict(path=".github/workflows/native.yml"), dict(head_repository={"full_name": "fork/repo"}),
                       dict(head_sha=FIX), dict(pull_requests=[]), dict(conclusion="success")):
            with self.subTest(change=change), self.assertRaises(SystemExit):
                self.plan(source=change)
        for change in (dict(number=106), dict(base=self.old["base"] | {"sha": FIX}),
                       dict(head=self.old["head"] | {"sha": PRODUCT}), dict(head=self.old["head"] | {"repo": {"id": 43}}),
                       dict(base=self.old["base"] | {"repo": {"id": 43}}), dict(head=self.old["head"] | {"ref": "topic"}),
                       dict(base=self.old["base"] | {"ref": "release"})):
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

    def test_selector_repair_reaches_only_the_original_windows_failure(self):
        for changed in (SELECTOR, SELECTOR + SELECTOR_TEST):
            recovery = self.recovery()
            recovery.changed = changed
            result = self.plan("windows@windows", recovery=recovery)
            self.assertEqual(set(result), {"requested", "matrix"})
            self.assertIs(result["requested"], True)
            row, = result["matrix"]["include"]
            self.assertEqual((row["name"], row["cases"], row["targets"]), (WINDOWS, [CASE], ["accounts_app_e2e"]))
            self.assertTrue(row["windows"])
            self.assertFalse(row["unit"] or row["reader"] or row["fixed"])

    def test_selector_repair_requires_one_changed_fix_and_identical_requests(self):
        for changed in (b"", SELECTOR_TEST, SELECTOR + b"native/apps/waftmail/src/app/intro.rs\0",
                        SELECTOR + b".github/workflows/native.yml\0"):
            recovery = self.recovery()
            recovery.changed = changed
            with self.subTest(changed=changed), self.assertRaises(SystemExit):
                self.plan("windows@windows", recovery=recovery)
        for parents in ((), (PRODUCT, FIX), (FIX,)):
            recovery = self.recovery()
            recovery.parents = parents
            with self.subTest(parents=parents), self.assertRaises(SystemExit):
                self.plan("windows@windows", recovery=recovery)
        for message in ("Fix", "GPUI-PR-Retry: 122 windows@apple", "GPUI-PR-Retry: 122 windows@windows unit@linux",
                        "GPUI-PR-Retry: 122 windows@windows\nmore", "GPUI-PR-Retry: 123 windows@windows",
                        "GPUI-Gaps: apple-fonts\nGPUI-PR-Retry: 122 windows@windows"):
            recovery = self.recovery()
            recovery.message = message
            with self.subTest(message=message), self.assertRaises(SystemExit):
                self.plan("windows@windows", recovery=recovery)

    def test_selector_repair_binds_both_runs_to_their_commits_and_pr(self):
        recovery = self.recovery()
        for run in (recovery.blocked, recovery.original):
            for key, value in (("id", FIX), ("tree_id", "A" * 40), ("tree_id", "a" * 39),
                               ("tree_id", "g" * 40), ("tree_id", "3" * 40 if run is recovery.blocked else "2" * 40)):
                with (self.subTest(run=run["id"], key=key, value=value),
                      patch.dict(run["head_commit"], {key: value}), self.assertRaises(SystemExit)):
                    self.plan("windows@windows", recovery=recovery)
            with patch.dict(run), self.assertRaises(SystemExit):
                del run["head_commit"]
                self.plan("windows@windows", recovery=recovery)
            linked = run["pull_requests"][0]
            for change in (dict(number=106), dict(base=linked["base"] | {"sha": PRODUCT}),
                           dict(head=linked["head"] | {"sha": "f" * 40})):
                with self.subTest(run=run["id"], change=change), patch.dict(linked, change), self.assertRaises(SystemExit):
                    self.plan("windows@windows", recovery=recovery)
        for change in (dict(run_number=10), dict(head_sha=SHA), dict(id=321), dict(event="push")):
            with self.subTest(change=change), patch.dict(recovery.original, change), self.assertRaises(SystemExit):
                self.plan("windows@windows", recovery=recovery)
        for change in (dict(status="in_progress", conclusion=None), dict(conclusion="cancelled")):
            with patch.dict(recovery.blocked, change), self.assertRaises(SystemExit):
                self.plan("windows@windows", recovery=recovery)

    def test_selector_repair_requires_only_the_completed_selector_failure(self):
        recovery = self.recovery()
        select, coverage, verify, skipped = recovery.jobs
        check, script = select["steps"]
        for item, change in (
            (select, dict(name="Identify previously failed checks")), (select, dict(head_sha=PRODUCT)),
            (coverage, dict(run_id=122)), (verify, dict(run_attempt=2)), (verify, dict(status="in_progress")),
            (coverage, dict(conclusion="skipped")), (skipped, dict(conclusion="success")),
            (check, dict(conclusion="failure")), (check, dict(status="in_progress")),
            (script, dict(name="other failure")), (script, dict(conclusion="cancelled")),
            (script, dict(status="in_progress")), (select, dict(steps=[script])),
            (recovery.window, dict(run_attempt=2)), (recovery.window, dict(head_sha=SHA)),
            (recovery.window, dict(steps=[])),
        ):
            with self.subTest(item=item["name"], change=change), patch.dict(item, change), self.assertRaises(SystemExit):
                self.plan("windows@windows", recovery=recovery)
        self.data["window-report.json"]["failed"] = []
        with self.assertRaises(SystemExit):
            self.plan("windows@windows", recovery=recovery)

    def test_ci_only_exception_does_not_relax_main_parent_rule(self):
        with (patch.object(selector, "commit_info", return_value=("1", [SHA])),
              patch.object(selector.subprocess, "check_output", return_value=b".github/workflows/ci.yml\0")):
            self.assertTrue(selector.selector_only(FIX, selector.CI_FILES))
            self.assertFalse(selector.selector_only(FIX))
