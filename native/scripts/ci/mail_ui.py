"""Check the final Node TAP attempt without printing any browser output."""
from pathlib import Path
import re
import sys


SCENARIOS = ("address entry", "AI polish", "an AI reply", "a stopped sorting pass",
             "certificate errors", "reply quote")
NESTED = ("testing a model key leaves sorting off and history requires its own action",
          "a late initial read preserves the selected decision service and pending edits")


def verify(tap):
    # Node includes nested t.test calls in the totals but not in the root plan.
    lines = tap.splitlines()
    starts = [i for i, line in enumerate(lines) if line == "TAP version 13"]
    if not starts:
        raise SystemExit("Missing Chromium TAP")
    lines = lines[starts[-1]:]
    roots = [line for line in lines if line.startswith("ok ")]
    children = [line for line in lines if line.startswith("    ok ")]
    plans = [line for line in lines if re.match(r"^\s*1\.\.", line)]
    if (plans != ["    1..2", "1..6"] or len(roots) != len(SCENARIOS)
            or not all(line.startswith(f"ok {i} - Chromium: {title}")
                       for i, (line, title) in enumerate(zip(roots, SCENARIOS), 1))
            or children != [f"    ok {i} - {title}" for i, title in enumerate(NESTED, 1)]
            or lines.index(children[-1]) > lines.index(roots[0])
            or any(re.match(r"^\s*(not ok |Bail out!)", line) for line in lines)):
        raise SystemExit("Incomplete Chromium mail scenarios")
    total = len(roots) + len(children)
    if (lines[-8:-1] != [f"# tests {total}", "# suites 0", f"# pass {total}",
                        "# fail 0", "# cancelled 0", "# skipped 0", "# todo 0"]
            or not re.fullmatch(r"# duration_ms [0-9]+(?:\.[0-9]+)?", lines[-1])):
        raise SystemExit("Missing or unsuccessful Chromium totals")
    return f"Chromium mail: {len(roots)} scenarios, {len(children)} nested checks, {total} passed."


def recheck(log):
    """Accept only the old six-count guard failing immediately after a complete TAP."""
    log = re.sub(r"(?m)^[0-9T:.Z-]+ ", "", log)
    groups = [part for part in log.split("##[group]Run ")[1:]
              if part.startswith("node .github/scripts/run-ui-test.mjs --test-reporter=tap")]
    if len(groups) != 1:
        raise SystemExit("Ambiguous Chromium step")
    command, _, output = groups[0].partition("##[endgroup]")
    tap, marker, _ = output.partition("##[error]Process completed with exit code 1.")
    if ("tests/browser/mail-interactions.test.mjs" not in command
            or "if (passed != 6) exit 1" not in command or not marker
            or output.count("##[error]") != 1 or tap.count("TAP version 13") != 1):
        raise SystemExit("No isolated six-count error")
    return verify(tap)


if __name__ == "__main__":
    print(verify(Path(sys.argv[1]).read_text()))
