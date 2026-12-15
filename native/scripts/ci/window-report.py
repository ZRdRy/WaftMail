#!/usr/bin/env python3
"""Publish only registered test names, known skips and numeric window measurements."""

import json
import os
from pathlib import Path
import re


def report(lines):
    registry = Path(__file__).with_name("window-tests.txt").read_text(encoding="utf-8")
    tests = {}
    for line in registry.splitlines():
        if line.strip() and not line.lstrip().startswith("#"):
            target, name = line.split()
            tests[name] = target
    outcomes, panics = {}, {}
    counts = dict(passed=0, failed=0, ignored=0)
    result = {"counts": counts, "skipped": [], "other_skips": 0}
    for raw in lines:
        line = re.sub(r"\x1b\[[0-9;]*m", "", raw.strip())
        test = re.fullmatch(r"test (\w+) \.\.\. (ok|FAILED|ignored)(?:, .*)?", line)
        if test and test[1] in tests:
            outcomes[test[1]] = test[2]
        # Only a line number in the registered test itself, never arbitrary
        # paths, stack traces or assertion text (which can include mail data).
        panic = re.fullmatch(
            r"thread '(\w+)'(?: \(\d+\))? panicked at apps/waftmail/tests/(\w+)\.rs:(\d+):\d+:",
            line.replace("\\", "/"))
        if panic and tests.get(panic[1]) == panic[2]:
            panics[panic[1]] = int(panic[3])
        summary = re.match(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;", line)
        if summary:
            for key, value in zip(counts, summary.groups()):
                counts[key] += int(value)
        if line.startswith("ci-skipped: text_menu_e2e share_picker:"):
            result["skipped"].append("text_menu_e2e.share_picker")
        elif line.startswith("ci-skipped:"):
            result["other_skips"] += 1

        calendar = re.fullmatch(
            r"\[calendar-e2e\] date order ([MDY]{3}), parent key (\d)/2, window down (\d)/2, "
            r"picker down (\d)/2, action (\d)/2", line)
        if calendar and set(calendar[1]) == set("MDY"):
            result["calendar"] = dict(month_position=calendar[1].index("M") + 1,
                                      day_position=calendar[1].index("D") + 1,
                                      year_position=calendar[1].index("Y") + 1,
                                      parent_key=int(calendar[2]), window_down=int(calendar[3]),
                                      picker_down=int(calendar[4]), action=int(calendar[5]))
        images = re.fullmatch(
            r"\[images-e2e\] answers (\d+)/(\d+) -> (\d+)/(\d+), height "
            r"(\d+(?:\.\d+)?) -> (\d+(?:\.\d+)?)", line)
        if images:
            result["images"] = dict(requests=[int(images[2]), int(images[4])],
                                    answers=[int(images[1]), int(images[3])],
                                    heights=[float(images[5]), float(images[6])])
        reader = re.fullmatch(
            r"\[system-e2e\] reader (before|dock) (\[-?\d+(?:, -?\d+){5}\])", line)
        if reader:
            keys = ("x", "y", "width", "height", "scroll", "extent")
            result.setdefault("reader", {})[reader[1]] = dict(zip(keys, json.loads(reader[2])))
        dock = re.fullmatch(
            r"\[system-e2e\] Dock (\d+)x(\d+) painted (\d)/2, active \[(true|false), (true|false)\], "
            r"changed (\d+\.\d{2})%, 4x4 (\[(?:\[\d+(?:, \d+){3}\], ){3}\[\d+(?:, \d+){3}\]\])", line)
        if dock:
            grid = json.loads(dock[7])
            result["dock"] = dict(width=int(dock[1]), height=int(dock[2]), painted=int(dock[3]),
                                  active=[int(dock[4] == "true"), int(dock[5] == "true")],
                                  changed_pct=float(dock[6]), grid=grid,
                                  changed_pixels=sum(map(sum, grid)))

    for status, key in [("ok", "passed"), ("FAILED", "failed"), ("ignored", "ignored")]:
        result[key] = sorted(name for name, outcome in outcomes.items() if outcome == status)
    result["failed_at_line"] = {name: panics[name] for name in result["failed"] if name in panics}
    # Includes platform-specific and interrupted tests. Missing results are never a pass.
    result["not_reported"] = sorted(tests.keys() - outcomes.keys())
    return result


if __name__ == "__main__":
    directory = Path(os.environ["RESULTS"])
    with (directory / "window.log").open(encoding="utf-8", errors="replace") as log:
        summary = report(log)
    (directory / "window-report.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
