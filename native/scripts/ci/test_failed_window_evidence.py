"""Synthetic libtest sections only. No app, desktop session or real logs."""

import json
from pathlib import Path
import runpy
import unittest


report = runpy.run_path(str(Path(__file__).with_name("window-report.py")))["report"]
PALETTE = "the_palette_opens_finds_and_runs_like_the_app"
LAYOUT = "the_columns_and_the_sidebar_move_and_are_kept_like_the_app"
FIRST_RUN = "the_first_run_shows_once"
SCOPED = ('[palette-check] scoped query confirmed\n'
          '[palette-check] 包裹 in private-account: ["status 未找到匹配 “包裹” 的邮件", "search-all-accounts"]\n')


def failure(output="", wrapper="exit status: 1: [", case=PALETTE, target="palette_e2e"):
    return (f"test {case} ... FAILED\n---- {case} stdout ----\n{output}\n"
            f"thread '{case}' (123) panicked at apps/waftmail/tests/{target}.rs:50:5:\n{wrapper}\n")


class WindowEvidenceTest(unittest.TestCase):
    def parse(self, text):
        result = report(text.splitlines())
        self.assertNotIn("private-", json.dumps(result, ensure_ascii=False))
        return result

    def test_scoped_then_expanded_results_are_summarized_separately(self):
        result = self.parse(failure(SCOPED + '[palette-check] expanded query confirmed\n'
                                    '[palette-check] 在全部账号中搜索: ["# 全部账号中的邮件 (1)", '
                                    '"mail:private-id private-subject, search-all-accounts"]\n'
                                    '[palette-check] FAIL: 在全部账号中搜索 listed ["private-body"]'))
        self.assertEqual(result["failed_at_line"], {PALETTE: 50})
        self.assertEqual(result["failed_drivers"][PALETTE], dict(
            last_marker="all_accounts_search", result="failed", failed_stage="expanded_rows", exit_code=1,
            scoped=dict(answered=True, rows=2, mail_rows=0, no_match=True, offer_all=True),
            expanded=dict(answered=True, rows=2, mail_rows=1, no_match=False, offer_all=False)))

    def test_timeout_does_not_imply_no_answer_or_reuse_a_previous_one(self):
        text = failure(SCOPED + "[palette-check] expanded query confirmed\n"
                       "[palette-check] FAIL: timed out: 包裹 in all mailboxes")
        info = self.parse(text)["failed_drivers"][PALETTE]
        self.assertTrue(info["scoped"]["answered"])
        self.assertNotIn("expanded", info)
        self.assertEqual(info["failed_wait"], "all_accounts_search")
        self.assertEqual(info["result"], "timeout")
        text = failure("[palette-check] 包裹: private-snippet\n[palette-check] scoped query confirmed\n"
                       "[palette-check] FAIL: timed out: 包裹 in the other mailbox")
        self.assertEqual(self.parse(text)["failed_drivers"][PALETTE], dict(
            last_marker="scoped_query", result="timeout", failed_wait="scoped_search", exit_code=1))

    def test_known_failure_reasons_only(self):
        for reason, extra in (
            ("包裹 in the other mailbox: the search failed", dict(failed_stage="scoped_search", search_error="failed")),
            ("lumen again: the palette or request changed while waiting",
             dict(failed_stage="repeated_query", search_error="request_changed")),
            ("the palette searched the wrong query or mailbox scope", dict(failed_stage="query_or_scope")),
            ("the palette did not schedule a search", dict(failed_stage="schedule")),
            ('包裹 in private-id: ["mail:private-id private-subject"]', dict(failed_stage="scoped_rows")),
            ("private-query: the search failed", {}),
            ("migration: private-error", {}),
        ):
            with self.subTest(reason=reason):
                result = self.parse(failure("[palette-check] FAIL: " + reason))
                self.assertEqual(result["failed_drivers"][PALETTE], dict(result="failed", exit_code=1, **extra))

    def test_reader_timeout_reports_presence_and_equality_without_ids(self):
        text = failure('[palette-check] FAIL: timed out: a hit in another mailbox; reader '
                       'Ok((Some("private-selected"), Some("private-loaded"), None))')
        self.assertEqual(self.parse(text)["failed_drivers"][PALETTE], dict(
            result="timeout", failed_wait="other_account_hit", exit_code=1,
            reader=dict(selected=True, loaded=True, focused=False, same_thread=False)))

    def test_incomplete_or_non_string_rows_are_not_treated_as_answers(self):
        for rows in ('["private-body"', '["private-body", 123]', r'["private-\u{1}"]', '["' + "x" * 65536 + '"]'):
            result = self.parse(failure("[palette-check] 包裹 in private-id: " + rows))
            self.assertNotIn("scoped", result["failed_drivers"][PALETTE])

    def test_outer_timeout_after_pass_keeps_the_child_marker(self):
        text = failure("[palette-check] PASS", 'the app did not finish: ["private-body"]\nsignal: 9 (SIGKILL)')
        self.assertEqual(self.parse(text)["failed_drivers"][PALETTE], dict(result="pass_marker", wrapper_error="timeout"))

    def test_other_registered_wrappers_and_windows_paths(self):
        for line, expected in (
            ("signal: 9 (SIGKILL): [", dict(signal=9)),
            ("exit code: 0xc0000005: [", dict(exit_code=0xc0000005)),
            ("the client failed: exit code: 2", dict(exit_code=2)),
            ('the app did not finish: ["private-body"]', dict(wrapper_error="timeout")),
            ("no word from the app: timed out waiting on channel", dict(wrapper_error="ipc_timeout")),
            ('start the app: Os { code: 2, message: "private-path" }', dict(wrapper_error="spawn")),
        ):
            with self.subTest(line=line):
                text = failure("[palette-check] PASS", line, LAYOUT, "layout_e2e")
                text = text.replace("/", "\\").replace("\n", "\r\n")
                self.assertEqual(self.parse(text)["failed_drivers"], {LAYOUT: expected})

    def test_wrong_panic_source_or_replayed_dump_cannot_supply_a_status(self):
        for text in (failure(target="layout_e2e"), failure(case="private-case"),
                     failure(wrapper="private-assertion\nexit status: 1\n[palette-check] PASS")):
            self.assertEqual(self.parse(text)["failed_drivers"], {})

    def test_duration_belongs_to_the_whole_target_and_requires_consistent_counts(self):
        first = "ways_in_storage_and_review"
        summary = ("test result: FAILED. 1 passed; 1 failed; 0 ignored; "
                   "0 measured; 0 filtered out; finished in 12.34s\n")
        text = ("running 2 tests\ntest receive_only_is_stored_and_tagged ... ok\n"
                + failure(case=first, target="accounts_app_e2e") + summary)
        result = self.parse(text + "running 1 test\n" + failure() + summary)
        self.assertEqual(result["counts"], dict(passed=2, failed=2, ignored=0))
        self.assertEqual(result["failed_drivers"][first], dict(exit_code=1, target_elapsed_ms=12340))
        self.assertEqual(result["failed_drivers"][PALETTE], dict(exit_code=1))

    def test_hurried_button_time_is_truncated_separately_from_the_target(self):
        for duration, elapsed in (("3.0417149s", 3041), ("2.4s", 2400), ("3s", 3000), ("3.999999999s", 3999)):
            with self.subTest(duration=duration):
                text = ("running 2 tests\ntest a_mailbox_is_asked_for_after_the_welcome_only ... ok\n"
                        + failure("[first-run-e2e] welcome shown\n"
                                  f"[first-run-e2e] FAIL: the hurried scene took {duration} to its button",
                                  wrapper="private-assertion", case=FIRST_RUN, target="first_run_e2e")
                        + "test result: FAILED. 1 passed; 1 failed; 0 ignored; "
                          "0 measured; 0 filtered out; finished in 9.24s\n")
                self.assertEqual(self.parse(text)["failed_drivers"][FIRST_RUN], dict(
                    last_marker="welcome", result="failed", failed_wait="hurried_button",
                    hurried_button_elapsed_ms=elapsed, target_elapsed_ms=9240))

    def test_hurried_button_time_requires_the_exact_child_line(self):
        prefix = "[first-run-e2e] FAIL: the hurried scene took "
        for suffix in ("3.041s to its button private-body", "3.041s", "private-id to its button",
                       "3041ms to its button", "３.０４１s to its button", "-3s to its button",
                       "1234567s to its button", "3.1234567891s to its button"):
            with self.subTest(suffix=suffix):
                text = failure(prefix + suffix, case=FIRST_RUN, target="first_run_e2e")
                self.assertEqual(self.parse(text)["failed_drivers"][FIRST_RUN], dict(
                    result="failed", failed_wait="hurried_button", exit_code=1))
        line = prefix + "3.0417149s to its button"
        self.assertEqual(self.parse(failure(line))["failed_drivers"][PALETTE], dict(exit_code=1))
        replay = failure(wrapper="private-assertion\n" + line, case=FIRST_RUN, target="first_run_e2e")
        self.assertEqual(self.parse(replay)["failed_drivers"], {})


if __name__ == "__main__":
    unittest.main()
