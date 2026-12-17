"""Synthetic Cargo output only. No test binary or workspace build is invoked."""

from types import SimpleNamespace
import unittest
from unittest.mock import patch

import failed_units as units


LIB = {"package": "waftmail-core", "target": "lib", "cases": ["mail::retry"]}
BIN = {"package": "waftmail-native", "target": "bin", "cases": ["model::open"]}
TEST = {"package": "waftmail-core", "target": "test:drafts", "cases": ["reopens"]}


def log(source="unittests src/lib.rs", executable="waftmail_core", case="mail::retry",
        hint="-p waftmail-core --lib", status="FAILED"):
    result = "FAILED" if status == "FAILED" else "ok"
    line = f"error: test failed, to rerun pass `{hint}`\n" if hint else ""
    return (f"     Running {source} (target/release/deps/{executable}-01ab23cd)\n"
            f"running 1 test\ntest {case} ... {status}\n"
            f"test result: {result}. {int(status == 'ok')} passed; {int(status == 'FAILED')} failed; "
            f"{int(status == 'ignored')} ignored; 0 measured; 0 filtered out; finished in 0.03s\n{line}")


class FailedUnitsTest(unittest.TestCase):
    def test_failed_names_only(self):
        text = log().replace("running 1 test", "running 3 tests\ntest a ... ok\ntest b ... ignored, slow")
        text = text.replace("0 passed", "1 passed").replace("0 ignored", "1 ignored")
        text = text.replace("test result:", "thread panic: synthetic payload\ntest result:")
        self.assertEqual(units.parse(text), [LIB])

    def test_multi_target_hints_and_windows_paths(self):
        text = (log("unittests src/main.rs", "waftmail_native", "model::open", None)
                + log("tests/drafts.rs", "drafts", "reopens", None)
                + "error: 2 targets failed:\n    `-p waftmail-core --test drafts`\n"
                  "    `-p waftmail-native --bin waftmail-native`\n")
        text = text.replace("Running", "\033[1mRunning\033[0m").replace("/", "\\")
        text = text.replace("23cd)", "23cd.exe)").replace("\n", "\r\n")
        self.assertEqual(units.parse(text), [BIN, TEST])

    def test_reject_incomplete_and_conflicting_evidence(self):
        for bad in ("error: could not compile", log(hint=None), log(hint="-p waftmail-dirs --lib"),
                    log(case="--ignored"), log().replace("1 failed", "2 failed"),
                    log().replace("running 1 test", "running 0 tests"), log() + log(),
                    log(source="tests/drafts.rs"), log(source="unittests other-src/lib.rs"),
                    log().replace("FAILED", "ok")):
            with self.subTest(log=bad), self.assertRaises(SystemExit):
                units.parse(bad)

    def test_reject_untrusted_matrix_before_cargo(self):
        for rows in ([], [dict(LIB, cases=[])], [dict(LIB, cases=["a", "a"])],
                     [dict(LIB, shell="echo")], [dict(LIB, package="unregistered")],
                     [dict(BIN, target="test:text_menu_e2e")], [LIB, dict(LIB, cases=["a\nb"])]):
            with self.subTest(rows=rows), patch.object(units.subprocess, "run") as run:
                with self.assertRaises(SystemExit):
                    units.retry(rows)
                run.assert_not_called()

    def test_exact_retry_returns_only_still_failing_targets(self):
        passed = log(status="ok", hint=None)
        failed = log("tests/drafts.rs", "drafts", "reopens", "--test drafts")
        outputs = [SimpleNamespace(stdout=passed.encode(), returncode=0),
                   SimpleNamespace(stdout=failed.encode(), returncode=101)]
        with patch.object(units.subprocess, "run", side_effect=outputs) as run:
            self.assertEqual(units.retry([LIB, TEST]), [TEST])
            self.assertEqual(run.call_args_list[0].args[0][-4:], ["--lib", "--", "--exact", "mail::retry"])
            self.assertEqual(run.call_args_list[1].args[0][-5:], ["--test", "drafts", "--", "--exact", "reopens"])

    def test_reject_ignored_filtered_wrong_case_or_exit(self):
        passed = log(status="ok", hint=None)
        for text, code in ((log(status="ignored", hint=None), 0), (passed.replace("mail::retry", "other"), 0),
                           (passed.replace("running 1 test", "running 0 tests"), 0), (passed, 1), (log(), 0),
                           (log(), 1), (log(), -9)):
            with self.subTest(output=text), patch.object(units.subprocess, "run",
                    return_value=SimpleNamespace(stdout=text.encode(), returncode=code)), self.assertRaises(SystemExit):
                units.retry([LIB])


if __name__ == "__main__":
    unittest.main()
