"""Exercise the actual CI shell gates with synthetic job outcomes on Linux."""
import os
from pathlib import Path
import re
import subprocess
import tempfile
import textwrap
import unittest


WORKFLOWS = Path(__file__).resolve().parents[3] / ".github" / "workflows"


def gate(filename, job, **env):
    workflow = (WORKFLOWS / filename).read_text()
    body = workflow.split(f"\n  {job}:\n", 1)[1]
    # Both gates have a single shell block and read only the supplied environment.
    block = re.match(r"(?:          [^\n]*\n)+", body.split("        run: |\n", 1)[1])
    script = textwrap.dedent(block[0])
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp) / "output"
        result = subprocess.run(["bash", "-e", "-o", "pipefail", "-c", script], cwd=tmp,
                                env=dict(PATH=os.environ["PATH"], GITHUB_OUTPUT=str(output), **env))
        return result.returncode == 0, output.read_text() if output.exists() else ""


class WorkflowGateTest(unittest.TestCase):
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
