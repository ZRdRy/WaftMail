"""Synthetic workload regressions. No windows, mailbox or platform tools needed."""
import unittest

from check_stability import audit, leak_summary


class StabilityTest(unittest.TestCase):
    def setUp(self):
        self.metrics = dict(app="native", scenario="stability:30", status="ok", activity_s=1800,
                            first5=232, last5=236, fallback=108, peak=260, trend_second_half=0.1,
                            main_trend_second_half=0.2)
        main = {1: {"kind": "main", "fp": 108 * 1024 * 1024}}
        self.ticks = [(s * 1000, main) for s in range(1831)]
        self.events = [(0, "scenario-start", {})]
        for i in range(60):
            t = i * 30000
            self.events.append((t, "mark", {"label": f"loop-{i+1}"}))
            for kind, n in (("image", 5), ("translate", 2), ("read", 40), ("complex", 3), ("simple", 3)):
                self.events.extend((t, "open", {"kind": kind}) for _ in range(n))
            for event in ("compose-open", "compose-close", "settings-open", "settings-close", "account"):
                self.events.extend((t, event, {}) for _ in range(2))
            self.events.extend((t, "translate", {"dir": d}) for d in ("on", "off") * 2)
            self.events.extend((t, "images", {"count": "8"}) for _ in range(5))
            self.events.append((t, "scroll", {}))
        self.events.append((1800000, "done", {}))

    def check(self):
        return audit(self.metrics, self.events, self.ticks, 1.0)["problems"]

    def test_full_workload(self):
        self.assertEqual(self.check(), [])

    def test_low_total_does_not_mask_growth_in_main_process(self):
        self.metrics["main_trend_second_half"] = 1.5
        self.assertIn("main_trend_second_half", self.check()[0])

    def test_missing_photos_failed_translation_and_partial_loop(self):
        self.events[-3][2]["count"] = "7"
        self.events[-8][2]["status"] = "failed"
        self.events.pop(-2)
        self.assertEqual(len(self.check()), 3)

    def test_sampling_gap_and_missing_cooldown(self):
        del self.ticks[300:310]
        self.ticks.pop()
        self.assertEqual(len(self.check()), 2)

    def test_open_counts_are_independent_of_image_and_translation_results(self):
        self.events.pop(2)
        self.assertTrue(any("image events" in issue for issue in self.check()))

    def test_leak_summary_cannot_treat_a_failed_tool_as_zero(self):
        text = "Process 15: 2 leaks for 65536 total leaked bytes.\ntrace"
        self.assertEqual(leak_summary(text), {"blocks": 2, "bytes": 65536})
        with self.assertRaises(ValueError):
            leak_summary("process unavailable")

    def test_crash_is_not_a_short_run(self):
        self.events.pop()
        with self.assertRaises(ValueError):
            self.check()


if __name__ == "__main__":
    unittest.main()
