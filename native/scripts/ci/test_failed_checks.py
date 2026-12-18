"""Offline checks of the retry plan for a direct fix of a main push."""
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile


spec = importlib.util.spec_from_file_location("selector", Path(__file__).with_name("failed-checks.py"))
selector = importlib.util.module_from_spec(spec)
spec.loader.exec_module(selector)

APPLE, INTEL = "macOS (Apple silicon)", "macOS (Intel)"
WINDOWS, LINUX = "Windows (x64)", "Linux (x64)"
SHA, FIX = "a" * 40, "b" * 40
REPO = "example/repo"
CASE = "ways_in_storage_and_review"
UNITS = [{"package": "waftmail-native", "target": "bin", "cases": ["reader::smoke"]}]


def job(name, *steps, **changes):
    return dict(id=456, run_id=123, head_sha=SHA, run_attempt=1, name=f"GPUI / {name}",
                status="completed", conclusion="failure",
                steps=[dict(name=s, conclusion="failure") for s in steps]) | changes


def mail_job(**step_changes):
    step = dict(number=20, name="Verify mail certificate diagnostics, reply quoting, address entry and AI drafts",
                status="completed", conclusion="cancelled",
                started_at="2026-12-17T08:41:45Z", completed_at="2026-12-17T09:33:52Z")
    return job(APPLE, conclusion="cancelled", started_at="2026-12-17T08:38:40Z",
               completed_at="2026-12-17T09:34:02Z",
               steps=[step | step_changes, dict(name="Later check", conclusion="skipped")]) | {"name": APPLE}


class MailTapTest(unittest.TestCase):
    def setUp(self):
        self.tap = "\n".join([
            "TAP version 13",
            *(f"    ok {i} - {name}" for i, name in enumerate(selector.mail_ui.NESTED, 1)),
            "    1..2",
            *(f"ok {i} - Chromium: {name} example" for i, name in enumerate(selector.mail_ui.SCENARIOS, 1)),
            "1..6", "# tests 8", "# suites 0", "# pass 8", "# fail 0",
            "# cancelled 0", "# skipped 0", "# todo 0", "# duration_ms 1500.2",
        ])
        command = ("##[group]Run node .github/scripts/run-ui-test.mjs --test-reporter=tap\n"
                   "tests/browser/mail-interactions.test.mjs\nif (passed != 6) exit 1\n##[endgroup]\n")
        record = command + self.tap + "\n##[error]Process completed with exit code 1."
        self.log = "\n".join("2026-12-17T09:38:00.000Z " + line for line in record.splitlines())

    def test_six_roots_including_two_nested_assertions(self):
        self.assertIn("8 passed", selector.mail_ui.recheck(self.log))
        self.assertIn("8 passed", selector.mail_ui.verify("TAP version 13\nnot ok 1\n" + self.tap))

    def test_no_failed_incomplete_or_unrelated_coverage(self):
        for token in ("    ok 1 - ", "Chromium: AI polish", "1..6", "1..2", "# pass 8",
                      "# fail 0", "# skipped 0", "# todo 0", "# cancelled 0", "# duration_ms"):
            with self.subTest(token=token), self.assertRaises(SystemExit):
                selector.mail_ui.verify(self.tap.replace(token, "invalid"))
        with self.assertRaises(SystemExit):
            selector.mail_ui.verify(self.tap + "\nTAP version 13\nnot ok 1")

    def test_recheck_only_the_isolated_count_error(self):
        for record in (self.log * 2, self.log.replace("passed != 6", "other"),
                       self.log.replace("exit code 1.", "exit code 2."),
                       self.log.replace("##[error]", "other error\n##[error]")):
            with self.assertRaises(SystemExit):
                selector.mail_ui.recheck(record)

    def test_reject_intervening_revision_or_different_failure(self):
        source = dict(event="push", path=".github/workflows/native.yml", status="completed",
                      conclusion="failure", head_branch="codex/gpui-acceptance-20261214",
                      head_sha=SHA, run_attempt=1, id=123)
        row = job(APPLE, "other") | {
            "name": "Failed checks · Chromium mail interactions (Apple silicon)"}
        with (patch.object(selector, "os", SimpleNamespace(environ={"GITHUB_SHA": FIX})),
              patch.object(selector, "selector_only", return_value=True),
              patch.object(selector, "commit_info", return_value=("tree", [SHA])) as info):
            with self.assertRaises(SystemExit):
                selector.recheck_mail_tap(source, [row])
            info.return_value = ("tree", ["c" * 40])
            with self.assertRaises(SystemExit):
                selector.recheck_mail_tap(source, [row | {"steps": job(APPLE, selector.MAIL_UI_STEP)["steps"]}])


class DuplicateLaunchPlanTest(unittest.TestCase):
    def launch(self, *, parent=SHA, artifact_sha=SHA, expired=False, extra=None, pr=None, suffix=""):
        name = "waftmail-native-x86_64-unknown-linux-gnu"
        repo = "peng2132/WaftMail"
        origin = dict(id=123, head_branch="main", head_sha=artifact_sha, head_repository_id=4, repository_id=4)
        responses = {
            "runs/123": dict(id=123, head_sha=SHA, head_branch="main", event="push", head_repository={"full_name": repo},
                             path=".github/workflows/ci.yml", conclusion="success"),
            f"runs/123/artifacts?name={name}": dict(artifacts=[dict(
                id=45, name=name, expired=expired, workflow_run=origin, digest="sha256:" + "1" * 64)]),
        }
        paths = {"native/apps/waftmail/src/system/single_instance.rs", "native/apps/waftmail/tests/system_e2e.rs"}
        if extra:
            paths.add(extra)
        with tempfile.TemporaryDirectory() as directory:
            event, output, summary = (Path(directory) / part for part in ("event", "output", "summary"))
            event.write_text(json.dumps({"head_commit": {"message": "Guard\n\nGPUI-Launch-Check: 123" + suffix}}))
            env = dict(GITHUB_SHA=FIX, GITHUB_REPOSITORY=repo, GITHUB_REF_NAME=selector.ACCEPTANCE, GITHUB_EVENT_NAME="push",
                       GITHUB_EVENT_PATH=str(event), GITHUB_OUTPUT=str(output), GITHUB_STEP_SUMMARY=str(summary))
            with (
                patch.object(selector, "os", SimpleNamespace(environ=env)),
                patch.object(selector, "required_pr_run", return_value=pr),
                patch.object(selector, "commit_info", return_value=("tree", [parent])),
                patch.object(selector, "changed_paths", return_value=paths),
                patch.object(selector, "fetch", side_effect=lambda path: json.dumps(responses[path])),
            ):
                selector.plan()
            key, value = output.read_text().strip().split("=", 1)
            self.assertEqual(key, "matrix")
            return json.loads(value)["include"]

    def test_only_linux_launch_cases_are_selected(self):
        row, = self.launch()
        self.assertEqual((row["runner"], row["launch_artifact"], row["targets"]), ("ubuntu-24.04", "45", ["system_e2e"]))
        self.assertEqual(row["cases"], ["a_busy_profile_without_a_listener_is_not_opened_again",
                                       "a_second_launch_on_the_same_data_directory_hands_over_to_the_first"])
        unit, = selector.failed_units.validated(row["units"])
        self.assertEqual(len(unit["cases"]), 3)
        self.assertTrue(all(case.startswith("system::single_instance::tests::") for case in unit["cases"]))

    def test_launch_probe_rejects_stale_inputs_and_other_scopes(self):
        for args in (dict(parent=FIX), dict(artifact_sha=FIX), dict(expired=True), dict(pr=1),
                     dict(extra="src-tauri/src/lib.rs"), dict(suffix="\nGPUI-Retry: 123 windows@apple")):
            with self.subTest(args=args), self.assertRaises(SystemExit):
                self.launch(**args)


class RetryPlanTest(unittest.TestCase):
    def plan(self, jobs, request="windows", *, failed=(CASE,), source=None, pr=None, key="matrix",
             parent_tree="2", parent=SHA, changes=None):
        run = dict(id=123, head_sha=SHA, run_attempt=1, head_branch="main", event="push",
                   head_repository={"full_name": REPO}, path=".github/workflows/ci.yml")
        run.update(source or {})
        responses = {"runs/123": run, "runs/123/jobs?per_page=100": dict(jobs=jobs, total_count=len(jobs))}
        report = dict(failed=list(failed), passed=[], ignored=[], skipped=[],
                      counts=dict(failed=len(failed), passed=0, ignored=0))
        base = f"parent {SHA}\n" if parent != SHA else ""
        git = [f"tree {'1' * 40}\nparent {parent}\n\n".encode(),
               f"tree {parent_tree * 40}\n{base}\n".encode() if request else b"native/scripts/ci/failed-checks.py\0"]
        if request == "mail-ui@apple":
            if changes is None:
                changes = f":100644 100644 {'3' * 40} {'4' * 40} M\t.github/scripts/run-ui-test.mjs\n".encode()
            git.append(changes)
        with tempfile.TemporaryDirectory() as directory:
            event, output, summary = (Path(directory) / name for name in ("event", "output", "summary"))
            message = f"Fix\n\nGPUI-Retry: 123 {request}\n" if request else "Update retry selector"
            event.write_text(json.dumps({"head_commit": {"message": message}}))
            env = dict(GITHUB_SHA=FIX, GITHUB_REPOSITORY=REPO, GITHUB_REF_NAME="codex/gpui-acceptance-20261214",
                       GITHUB_EVENT_PATH=str(event), GITHUB_OUTPUT=str(output), GITHUB_STEP_SUMMARY=str(summary))
            with (
                patch.object(selector, "os", SimpleNamespace(environ=env)),
                patch.object(selector, "required_pr_run", return_value=pr),
                patch.object(selector, "fetch", side_effect=lambda path: json.dumps(responses[path])),
                patch.object(selector, "report", return_value=report) as read_report,
                patch.object(selector, "reader_targets", return_value=["wide_mail"]),
                patch.object(selector.failed_units, "validated", return_value=UNITS),
                patch.object(selector.subprocess, "check_output", side_effect=git) as check_output,
            ):
                selector.plan()
            self.reports = read_report.call_args_list
            if pr or not request:
                self.assertFalse(output.exists() and output.read_text().strip())
                return
            if request == "mail-ui@apple":
                self.assertEqual(output.read_text(), "mail_ui_apple=true\n")
                self.assertFalse(self.reports)
                self.assertEqual(check_output.call_args.args[0][-5:],
                                 [SHA, FIX, "--", ".github/scripts/run-ui-test.mjs", "tests/browser/engines.mjs"])
                return
            outputs = dict(line.split("=", 1) for line in output.read_text().splitlines())
            self.assertEqual(list(outputs), [key])
            rows = json.loads(outputs[key])["include"]
            self.assertEqual(len(rows), len({row["name"] for row in rows}))
            return {row["name"]: row for row in rows}

    def test_only_registered_failures_on_each_platform(self):
        platforms = {APPLE: "macos-26", INTEL: "macos-26-intel", LINUX: "ubuntu-24.04", WINDOWS: "windows-2025"}
        jobs = [job(name, "Window tests", id=i) for i, name in enumerate(platforms, 1)]
        jobs += [dict(job(WINDOWS, "Window tests"), name=WINDOWS),
                 job("Package (Linux (x64))", "Install", id=457), dict(job("verify", id=458), name="verify")]
        cases = [CASE, "receive_only_is_stored_and_tagged", "the_first_run_shows_once"]
        rows = self.plan(jobs, failed=cases)
        self.assertEqual({name: row["runner"] for name, row in rows.items()}, platforms)
        for row in rows.values():
            self.assertCountEqual(row["cases"], cases)
            self.assertCountEqual(row["targets"], ["accounts_app_e2e", "first_run_e2e"])
            self.assertFalse(row["fixed"] or row["reader"])

    def test_each_suite_stays_on_the_requested_platform(self):
        rows = self.plan([job(APPLE, "Window tests", selector.READER),
                          job(LINUX, "Window tests", id=789, status="in_progress", conclusion=None)],
                         "windows@linux reader@apple")
        self.assertEqual(set(rows), {APPLE, LINUX})
        self.assertEqual(rows[APPLE]["reader_targets"], ["wide_mail"])
        self.assertFalse(rows[APPLE]["windows"] or rows[LINUX]["reader"])
        self.assertEqual(rows[LINUX]["cases"], [CASE])
        self.assertEqual([call.args[1] for call in self.reports], ["window-report-x86_64-unknown-linux-gnu"])

    def test_only_failed_package_flavour(self):
        for step, flag in (("Install, start and uninstall the test flavour", "test_only"),
                           ("Build, bundle and inspect the production flavour", "production_only")):
            with self.subTest(step=step):
                rows = self.plan([job("Package (Windows (x64))", step)], "package@windows", key="packages")
                self.assertEqual(set(rows), {WINDOWS})
                self.assertTrue(rows[WINDOWS][flag])
                self.assertFalse(rows[WINDOWS].get("production_only" if flag == "test_only" else "test_only"))

    def test_only_validated_linux_units(self):
        rows = self.plan([job(LINUX, "Test the mail core, reader, editor and app")], "unit@linux")
        self.assertEqual(set(rows), {LINUX})
        self.assertEqual(rows[LINUX]["units"], UNITS)
        self.assertFalse(rows[LINUX]["windows"])

    def test_same_head_pr_owns_the_check(self):
        self.plan([job(APPLE, "Window tests")], pr=42)
        self.assertFalse(self.reports)

    def test_mail_ui_only_retries_the_apple_platform_group(self):
        jobs = [mail_job(), job(APPLE, "Window tests", id=457), job(LINUX, selector.UNIT, id=458)]
        self.plan(jobs, "mail-ui@apple")
        self.plan(jobs, "mail-ui@apple", pr=42)
        self.assertFalse(self.reports)

    def test_mail_ui_requires_the_exact_platform_and_step(self):
        row = mail_job()
        for jobs in ([row | {"name": "GPUI / " + APPLE}], [row | {"name": INTEL}],
                     [row, row], [row | {"steps": row["steps"] * 2}],
                     [mail_job(name=selector.MAIL_UI_STEP + " (other)")]):
            with self.subTest(jobs=jobs), self.assertRaises(SystemExit):
                self.plan(jobs, "mail-ui@apple")

    def test_mail_ui_rejects_unrelated_runs_and_attempts(self):
        for source in (dict(id=321), dict(event="pull_request"), dict(head_branch="topic"),
                       dict(head_repository={"full_name": "fork/repo"}), dict(path=".github/workflows/native.yml")):
            with self.subTest(source=source), self.assertRaises(SystemExit):
                self.plan([mail_job()], "mail-ui@apple", source=source)
        for fields in (dict(head_sha="c" * 40), dict(run_id=999), dict(run_attempt=2)):
            with self.subTest(job=fields), self.assertRaises(SystemExit):
                self.plan([mail_job() | fields], "mail-ui@apple")

    def test_mail_ui_requires_a_direct_browser_fix(self):
        mode_only = f":100644 100755 {'3' * 40} {'3' * 40} M\ttests/browser/engines.mjs\n".encode()
        for opts in (dict(parent_tree="1"), dict(parent="c" * 40), dict(changes=b""), dict(changes=mode_only)):
            with self.subTest(opts=opts), self.assertRaises(SystemExit):
                self.plan([mail_job()], "mail-ui@apple", **opts)

    def test_mail_ui_requires_completed_timeout_evidence(self):
        for fields in (dict(conclusion="success"), dict(conclusion="skipped"), dict(status="in_progress"),
                       dict(started_at=None), dict(completed_at="bad timestamp")):
            for row in (mail_job() | fields, mail_job(**fields)):
                with self.subTest(row=row), self.assertRaises(SystemExit):
                    self.plan([row], "mail-ui@apple")

    def test_mail_ui_rejects_short_or_misaligned_cancellations(self):
        for row in (mail_job() | {"started_at": "2026-12-17T08:40:00Z"},
                    mail_job(started_at="2026-12-17T09:32:00Z"),
                    mail_job(started_at="2026-12-17T08:30:00Z"),
                    mail_job(completed_at="2026-12-17T09:34:03Z"),
                    mail_job(completed_at="2026-12-17T09:32:00Z")):
            with self.subTest(row=row), self.assertRaises(SystemExit):
                self.plan([row], "mail-ui@apple")

    def test_mail_ui_must_be_requested_alone(self):
        for scope in ("mail-ui", "mail-ui@intel", "mail-ui@apple windows", "unit mail-ui@apple",
                      "mail-ui@apple mail-ui@apple", "mail-ui@apple\nGPUI-Gaps: apple-fonts"):
            with self.subTest(scope=scope), self.assertRaises(SystemExit):
                self.plan([mail_job()], scope)

    def test_artifact_must_match_job_revision_time_and_digest(self):
        source = job(APPLE, "Window tests", started_at="2026-12-17T00:00:01Z")
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w") as archive:
            archive.writestr("window-report.json", json.dumps({"failed": [CASE]}))
        data = buf.getvalue()
        artifact = dict(id=78, name="window-report", expired=False, created_at="2026-12-17T00:00:02Z",
                        workflow_run=dict(id=123, head_sha=SHA), digest="sha256:" + hashlib.sha256(data).hexdigest())

        def read(**changes):
            items = json.dumps({"artifacts": [artifact | changes]})
            with patch.object(selector, "fetch", side_effect=[items, data]):
                return selector.report(123, "window-report", "window-report.json", source)

        self.assertEqual(read(), {"failed": [CASE]})
        for changes in (dict(expired=True), dict(created_at="2026-12-17T00:00:00Z"),
                        dict(workflow_run=dict(id=123, head_sha=FIX)), dict(digest="sha256:bad")):
            with self.subTest(changes=changes), self.assertRaises(SystemExit):
                read(**changes)

    def test_selector_change_does_not_retry_an_older_failure(self):
        self.plan([], request=None)
        self.assertFalse(self.reports)

    def test_no_retry_of_an_unchanged_tree(self):
        with self.assertRaises(SystemExit):
            self.plan([job(APPLE, "Window tests")], parent_tree="1")

    def test_reader_failure_is_scoped_to_dynamic_step(self):
        group = "2026-12-17T01:02:03.000Z ##[group]Run "
        hint = "\x1b[31merror:\x1b[0m test failed, to rerun pass `-p waftmail-mail-html --test {}`\n"
        before = group + "cargo test --release\n" + hint.format("reader_actions")
        after = group + "echo summary\n" + hint.format("wide_mail")
        for command in ("bash scripts/ci/check-reader-actions.sh", 'read -ra targets <<< "$READER_TARGETS"'):
            raw = before + group + command + "\n" + hint.format("webkit_selection") + after
            with (
                self.subTest(command=command),
                patch.object(selector, "os", SimpleNamespace(environ={"GITHUB_REPOSITORY": REPO})),
                patch.object(selector.subprocess, "check_output", return_value=raw.encode()),
            ):
                self.assertEqual(selector.reader_targets(job(APPLE, selector.READER)), ["webkit_selection"])

    def test_reject_unrelated_runs_and_stale_jobs(self):
        for source in (dict(event="pull_request"), dict(head_branch="topic"), dict(head_sha="c" * 40),
                       dict(head_repository={"full_name": "fork/repo"})):
            with self.subTest(source=source), self.assertRaises(SystemExit):
                self.plan([job(APPLE, "Window tests", head_sha=source.get("head_sha", SHA))], source=source)
        for fields in (dict(head_sha="c" * 40), dict(run_id=999), dict(run_attempt=2)):
            with self.subTest(job=fields), self.assertRaises(SystemExit):
                self.plan([job(APPLE, "Window tests", **fields)])

    def test_reject_unverified_cases_and_paused_intel_picker(self):
        for cases in ([], [CASE, CASE], ["unregistered"], ["share_picker_opens_and_dismisses"]):
            with self.subTest(cases=cases), self.assertRaises(SystemExit):
                self.plan([job(INTEL, "Window tests")], failed=cases)

    def test_reject_unmatched_or_ambiguous_requests(self):
        for request in ("windows@linux", "windows@apple windows@linux", "windows windows@apple",
                        "windows windows", "windows\nGPUI-Retry: 123 windows",
                        "windows\nGPUI-Gaps: apple-fonts", "windows\nmore text"):
            with self.subTest(request=request), self.assertRaises(SystemExit):
                self.plan([job(APPLE, "Window tests")], request)
        with self.assertRaises(SystemExit):
            self.plan([job(APPLE, conclusion="success")])


if __name__ == "__main__":
    unittest.main()
