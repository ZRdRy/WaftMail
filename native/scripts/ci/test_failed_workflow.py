"""Exercise the actual CI shell gates with synthetic job outcomes on Linux."""
import os
from pathlib import Path
import re
import subprocess
import tempfile
import textwrap
import unittest


WORKFLOWS = Path(__file__).resolve().parents[3] / ".github" / "workflows"


def gate(filename, job, *, step=None, **env):
    workflow = (WORKFLOWS / filename).read_text()
    body = workflow.split(f"\n  {job}:\n", 1)[1]
    if step:
        body = body.split(f"      - name: {step}\n", 1)[1].split("\n      - ", 1)[0]
    # Each selected gate reads only the supplied environment.
    block = re.match(r"(?:          [^\n]*\n)+", body.split("        run: |\n", 1)[1])
    script = textwrap.dedent(block[0])
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp) / "output"
        # Negative fixtures intentionally print ::error::. Do not turn those
        # commands into annotations on a successful selector self-check.
        result = subprocess.run(["bash", "-e", "-o", "pipefail", "-c", script], cwd=tmp, capture_output=True,
                                env=dict(PATH=os.environ["PATH"], GITHUB_OUTPUT=str(output), **env))
        return result.returncode == 0, output.read_text() if output.exists() else ""


class WorkflowGateTest(unittest.TestCase):
    def test_desktop_results_require_one_successful_upload_and_its_own_id(self):
        self.check_upload("desktop", "Require the Apple silicon desktop results artifact")

    def test_mac_window_report_requires_one_successful_upload_and_its_own_id(self):
        self.check_upload("native", "Require both Mac report artifacts", LAYOUT_FIRST="success",
                          LAYOUT_FIRST_ID="201", LAYOUT_RETRIED="skipped", LAYOUT_RETRY_ID="")

    def test_mac_reports_must_succeed_independently_with_distinct_ids(self):
        def accepted(window, layout):
            return gate("native.yml", "native", step="Require both Mac report artifacts",
                        RECORDED="success", **window, **{"LAYOUT_" + k: v for k, v in layout.items()})[0]

        first = dict(FIRST="success", FIRST_ID="101", RETRIED="skipped", RETRY_ID="")
        retry = dict(FIRST="failure", FIRST_ID="", RETRIED="success", RETRY_ID="102")
        for window in (first, retry):
            for layout in (first | dict(FIRST_ID="201"), retry | dict(RETRY_ID="202")):
                self.assertTrue(accepted(window, layout))
            self.assertFalse(accepted(window, window))
            for layout in (first | dict(FIRST_ID=""), first | dict(FIRST_ID="0"), retry | dict(RETRY_ID=""),
                           retry | dict(RETRY_ID="01"), retry | dict(FIRST_ID="201"),
                           retry | dict(FIRST="cancelled"), retry | dict(RETRIED="failure"),
                           dict(FIRST="failure", FIRST_ID="", RETRIED="skipped", RETRY_ID="")):
                self.assertFalse(accepted(window, layout))

    def check_upload(self, job, step, **other):
        def accepted(**env):
            return gate("native.yml", job, step=step, **other, **env)[0]

        first = dict(RECORDED="success", FIRST="success", FIRST_ID="101", RETRIED="skipped", RETRY_ID="")
        retry = dict(RECORDED="success", FIRST="failure", FIRST_ID="", RETRIED="success", RETRY_ID="102")
        for env, key in ((first, "FIRST_ID"), (retry, "RETRY_ID")):
            self.assertTrue(accepted(**env))
            for value in ("", "0", "01", "-1", "12x"):
                self.assertFalse(accepted(**(env | {key: value})))
            self.assertFalse(accepted(**(env | {"RECORDED": "failure"})))
        for env in (first | dict(RETRIED="success", RETRY_ID="102"), first | dict(FIRST="failure"),
                    first | dict(RETRY_ID="102"), first | dict(RECORDED="skipped"),
                    retry | dict(FIRST_ID="101"), retry | dict(FIRST="cancelled"),
                    retry | dict(FIRST="skipped"), retry | dict(RETRIED="cancelled"),
                    retry | dict(RETRIED="failure"), retry | dict(RETRIED="skipped")):
            self.assertFalse(accepted(**env))

    def test_only_selected_checks_can_unlock_the_matrix(self):
        for cases, packages in ((True, False), (False, True), (True, True)):
            env = dict(SELECTED="success", REQUESTED=str(cases or packages).lower(),
                       CASES=str(cases).lower(), PACKAGES=str(packages).lower(),
                       CASES_RESULT="success" if cases else "skipped",
                       PACKAGES_RESULT="success" if packages else "skipped")
            self.assertEqual(gate("native.yml", "probe-result", **env), (True, "checked=true\n"))
            for field in ("SELECTED", "REQUESTED", "CASES_RESULT", "PACKAGES_RESULT"):
                for value in ("failure", "skipped", "cancelled", "", "false", "true", "success"):
                    if value == env[field]:
                        continue
                    with self.subTest(cases=cases, packages=packages, field=field, value=value):
                        self.assertEqual(gate("native.yml", "probe-result", **(env | {field: value})), (False, ""))

    def test_empty_selection_cannot_claim_a_successful_probe(self):
        for requested in ("true", "false", ""):
            result = gate("native.yml", "probe-result", SELECTED="success", REQUESTED=requested,
                          CASES="false", PACKAGES="false", CASES_RESULT="skipped", PACKAGES_RESULT="skipped")
            self.assertEqual(result, (False, ""))

    def test_verify_needs_full_platform_and_native_success_even_after_a_probe(self):
        for fix, checked in (("skipped", ""), ("success", "true")):
            env = dict(FIX_RESULT=fix, FIX_CHECKED=checked, PLATFORM_RESULT="success",
                       NATIVE_RESULT="success", NATIVE_CHECKED="true")
            self.assertTrue(gate("ci.yml", "verify", **env)[0])
            for field in ("PLATFORM_RESULT", "NATIVE_RESULT", "NATIVE_CHECKED"):
                for value in ("skipped", "failure", "cancelled", ""):
                    self.assertFalse(gate("ci.yml", "verify", **(env | {field: value}))[0])
            for change in (dict(FIX_RESULT="failure"), dict(FIX_RESULT="cancelled"),
                           dict(FIX_RESULT="success", FIX_CHECKED="")):
                self.assertFalse(gate("ci.yml", "verify", **(env | change))[0])
