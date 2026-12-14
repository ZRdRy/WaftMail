"""Audit a finished native stability run. Only aggregate measurements leave this script."""
import argparse
from collections import Counter
import json
import math
import re
from pathlib import Path
import sys

import analyze


def leak_summary(report):
    """Return only Apple's aggregate counts. Never print raw memory or paths."""
    match = re.search(r"(?m)^Process [0-9]+: ([0-9]+) leaks? for ([0-9]+) total leaked bytes?\.", report)
    if not match:
        raise ValueError("leaks report has no process summary")
    return dict(blocks=int(match[1]), bytes=int(match[2]))


def audit(metrics, events, ticks, max_growth):
    """Check the workload as well as the footprint. A skipped picture is not a memory win."""
    problems = []
    scenario = metrics["scenario"].split(":")
    if metrics["app"] != "native" or scenario[0] != "stability":
        raise ValueError("expected a native stability run")
    minutes = float(scenario[1]) if len(scenario) == 2 else 30
    starts = [t for t, name, _ in events if name == "scenario-start"]
    ends = [t for t, name, _ in events if name == "done"]
    if metrics["status"] != "ok" or len(starts) != 1 or len(ends) != 1:
        raise ValueError("the run did not complete normally")
    start, end = starts[0], ends[0]
    if not math.isfinite(minutes) or minutes < 30 or end - start < minutes * 60000:
        problems.append("activity shorter than the requested duration or below 30 minutes")
    samples = [t for t, procs in ticks if start <= t <= end and any(
        p["kind"] == "main" and p["fp"] > 0 for p in procs.values())]
    if not samples or max(b - a for a, b in zip([start] + samples, samples + [end])) > 5000:
        problems.append("main process absent or a sampling gap exceeded five seconds")
    if not any(t >= end + 30000 and any(p["kind"] == "main" and p["fp"] > 0 for p in procs.values())
               for t, procs in ticks):
        problems.append("missing 30-second cool-down")
    loops = []
    for t, name, fields in events:
        if name == "error" or fields.get("status") == "failed":
            problems.append(f"driver reported failure in {name}")
        if not start <= t <= end:
            continue
        if name == "mark" and fields.get("label", "").startswith("loop-"):
            if fields["label"] != f"loop-{len(loops) + 1}":
                problems.append("nonsequential round markers")
            loops.append(Counter())
        if loops:
            key = fields.get("kind") if name == "open" else name
            if name == "open":
                loops[-1]["opens"] += 1
            if name == "translate":
                key += "-" + fields.get("dir", "")
            loops[-1][key] += 1
            if name == "images" and fields.get("count") != "8":
                problems.append(f"round {len(loops)} did not load all eight photos")
    if not loops:
        problems.append("no workload rounds")
    expected = {"opens": 53, "image": 5, "translate": 2, "read": 40, "complex": 3, "simple": 3, "compose-open": 2, "compose-close": 2,
                "settings-open": 2, "settings-close": 2, "translate-on": 2, "translate-off": 2,
                "images": 5, "scroll": 1}
    for index, counts in enumerate(loops, 1):
        for name, count in expected.items():
            if counts[name] != count:
                problems.append(f"round {index}: {counts[name]} {name} events, expected {count}")
        if counts["account"] < 2:
            problems.append(f"round {index} did not switch accounts")
    result = {"rounds": len(loops), "samples": len(samples), "max_growth_mib_min": max_growth,
              "opens": sum(counts["opens"] for counts in loops),
              "photo_messages": sum(counts["images"] for counts in loops)}
    for name in ("activity_s", "first5", "last5", "peak", "fallback", "trend_second_half", "main_trend_second_half"):
        value = metrics.get(name)
        if value is None or not math.isfinite(value):
            problems.append(f"missing {name}")
        else:
            result[name] = round(value, 3)
            if "trend" in name and value > max_growth:
                problems.append(f"{name} exceeded {max_growth} MiB/min")
    result["problems"] = problems
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="the repN directory from bench.py")
    parser.add_argument("--max-growth", type=float, default=1.0, help="second-half slope in MiB/min")
    args = parser.parse_args()
    if not math.isfinite(args.max_growth) or args.max_growth < 0:
        parser.error("expected a finite nonnegative slope limit")
    d = args.directory
    try:
        result = audit(analyze.run_metrics(d, "audit"), analyze.parse_events(d / "stderr.log"),
                       analyze.load_samples(d / "samples.csv", "native"), args.max_growth)
        result["leaks_report"] = leak_summary((d / "leaks-main.txt").read_text())
    except (OSError, ValueError, KeyError, IndexError) as e:
        parser.error(str(e))
    print(json.dumps(result, indent=2))
    return int(bool(result["problems"]))


if __name__ == "__main__":
    sys.exit(main())
