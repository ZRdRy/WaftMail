import unittest

import reader_report


def hint(target):
    return f"error: test failed, to rerun pass `-p waftmail-mail-html --test {target}`"


class ReaderReportTest(unittest.TestCase):
    def test_only_exact_cargo_targets_are_reported(self):
        lines = ["sample fixture output", "\x1b[31m" + hint("wide_mail") + "\x1b[0m", hint("reader_actions")]
        report = {"failed": reader_report.extract(lines, 101)}
        self.assertEqual(reader_report.validated(report), ["reader_actions", "wide_mail"])

    def test_no_guesses_on_build_failure_or_unrecognized_output(self):
        for code in (0, 1, 124):
            self.assertEqual(reader_report.extract([hint("webkit_selection")], code), [])
        for extra in (hint("unrelated"), hint("wide_mail"), hint("reader_actions") + " --other"):
            self.assertEqual(reader_report.extract([hint("wide_mail"), extra], 101), [])
        self.assertEqual(reader_report.extract(["error: could not compile"], 101), [])

    def test_untrusted_or_empty_artifact_cannot_schedule_a_runner(self):
        for data in (None, {}, {"failed": []}, {"failed": "wide_mail"},
                     {"failed": ["reader_actions", "reader_actions"]}, {"failed": [[]]},
                     {"failed": ["other"]}, {"failed": ["wide_mail"], "raw": "sample"}):
            with self.subTest(data=data), self.assertRaises(SystemExit):
                reader_report.validated(data)
