#!/usr/bin/env python3
"""The benchmark from start to finish (README.md):

  bench.py setup                      tools, native build (locked) + private copy, desktop copy, golden data
  bench.py run [options]              the scenario matrix, old and new interleaved
  bench.py analyze                    tables, charts, leak notes (analyze.py)

Work files go to $WAFT_BENCH_WORK (default: $TMPDIR/waft-bench); results to <work>/results.

run options:
  --reps N            repetitions (default 3)
  --scenarios A,B     scenario names (default: the full list below)
  --locked            each old/new pair inside one build-lock stretch (scripts/locked.sh),
                      pairs packed into stretches of at most --stretch seconds
  --stretch S         longest locked stretch (default 840)
  --tag NAME          results subdirectory (default: "unlocked" or "locked")
  --cooldown S        override every scenario's cool-down (seconds)
"""
import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent.parent
REPO = NATIVE.parent
WORK = Path(os.environ.get("WAFT_BENCH_WORK", Path(os.environ.get("TMPDIR", "/tmp")) / "waft-bench")).resolve()

# (scenario, run.py extra args, expected seconds for one run, cool-down)
SCENARIOS = {
    "idle": ("idle", [], 330),
    "read": ("read:1000", ["--cooldown", "120"], 420),
    "complex": ("complex:20", ["--cooldown", "90"], 150),
    "images": ("images", ["--cooldown", "90"], 150),
    "accounts": ("accounts:10", ["--cooldown", "90"], 140),
    "compose": ("compose:20", ["--cooldown", "90"], 160),
    "settings": ("settings:30", ["--cooldown", "90"], 140),
    "translate": ("translate:20", ["--cooldown", "90"], 150),
    "scroll": ("scroll:10", ["--cooldown", "30"], 70),
    "background": ("background", ["--cooldown", "30"], 380),
    "stability": ("stability:30", ["--cooldown", "120", "--interval", "1000", "--limit", "2100", "--leaks"], 2080),
    # Shorter forms for the locked stretches (CPU and latency; memory comes from the full forms).
    "idle-cpu": ("idle", ["--idle", "180"], 210),
    "read-300": ("read:300", ["--cooldown", "30"], 140),
}
DEFAULT = ["idle", "read", "complex", "images", "accounts", "compose", "settings", "translate", "scroll", "background"]


def tools_dir() -> Path:
    return WORK / "tools"


def sh(cmd, **kw):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    return subprocess.run([str(c) for c in cmd], check=True, **kw)


def setup() -> None:
    tools = tools_dir()
    tools.mkdir(parents=True, exist_ok=True)
    sh(["clang", "-O2", "-framework", "IOKit", "-framework", "CoreFoundation", "-o", tools / "sampler", HERE / "sampler.c"])
    sh(["clang", "-O2", "-o", tools / "disclaim", HERE / "disclaim.c"])
    # The native client, built under the lock and copied, so nobody's later build swaps it.
    bin_dir = WORK / "bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    if not (bin_dir / "waftmail-native").exists():
        sh([NATIVE / "scripts" / "locked.sh", "sh", "-c",
            f"cargo build --release -p waftmail-native && cp target/release/waftmail-native '{bin_dir}/waftmail-native'"], cwd=NATIVE)
    # The desktop app: a patched copy, built as it ships (no bundle, no signing).
    if not (WORK / "desktop" / "target" / "release" / "WaftBench").exists():
        sh([HERE / "desktop" / "prepare.sh", WORK / "desktop"])
    golden = WORK / "golden"
    if not (golden / "READY").exists():
        py = WORK / "venv" / "bin" / "python"
        if not py.exists():
            sh([sys.executable, "-m", "venv", WORK / "venv"])
            sh([py, "-m", "pip", "install", "-q", "numpy", "pillow", "matplotlib"])
        sh([py, HERE / "seed.py", golden, bin_dir / "waftmail-native"])


COOLDOWN = None  # --cooldown


def scenario(key: str):
    """(scenario, run.py args, expected seconds), with --cooldown applied."""
    name, extra, cost = SCENARIOS[key]
    if COOLDOWN is None or name == "idle":
        return name, extra, cost
    extra = list(extra)
    if "--cooldown" in extra:
        i = extra.index("--cooldown")
        cost += COOLDOWN - int(extra[i + 1])
        extra[i + 1] = str(COOLDOWN)
    else:
        cost += COOLDOWN - 120  # run.py's default
        extra += ["--cooldown", str(COOLDOWN)]
    return name, extra, cost


def run_args(app: str, key: str, rep: int, results: Path) -> list:
    scenario_name, extra, _ = scenario(key)
    return [sys.executable, HERE / "run.py", app, scenario_name, str(rep), "--out", results, "--golden", WORK / "golden",
            "--work", WORK / "runs", "--tools", tools_dir(), "--native-bin", WORK / "bin" / "waftmail-native",
            "--desktop-bin", WORK / "desktop" / "target" / "release" / "WaftBench", *extra]


def run(opts) -> None:
    keys = opts.scenarios.split(",") if opts.scenarios else DEFAULT
    tag = opts.tag or ("locked" if opts.locked else "unlocked")
    results = WORK / "results" / tag
    results.mkdir(parents=True, exist_ok=True)
    # Old and new back to back, the order alternating per repetition (A B, B A, A B, …).
    pairs = []
    for rep in range(1, opts.reps + 1):
        order = ["native", "desktop"] if rep % 2 else ["desktop", "native"]
        for key in keys:
            pairs.append([(app, key, rep) for app in order])
    if not opts.locked:
        for pair in pairs:
            for app, key, rep in pair:
                subprocess.run([str(a) for a in run_args(app, key, rep, results)])
        return
    # Locked: pairs packed into stretches no longer than --stretch seconds.
    batches, current, length = [], [], 0
    for pair in pairs:
        cost = sum(scenario(k)[2] for _, k, _ in pair)
        if current and length + cost > opts.stretch:
            batches.append(current)
            current, length = [], 0
        current += pair
        length += cost
    if current:
        batches.append(current)
    for batch in batches:
        spec = WORK / "runs" / "batch.json"
        spec.parent.mkdir(parents=True, exist_ok=True)
        spec.write_text(json.dumps({"results": str(results), "runs": batch}))
        cmd = [str(NATIVE / "scripts" / "locked.sh"), sys.executable, str(HERE / "bench.py"), "_batch", str(spec)]
        if COOLDOWN is not None:
            cmd += ["--cooldown", str(COOLDOWN)]
        subprocess.run(cmd)


def batch(spec_path: str) -> None:
    spec = json.loads(Path(spec_path).read_text())
    for app, key, rep in spec["runs"]:
        subprocess.run([str(a) for a in run_args(app, key, rep, Path(spec["results"]))])


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["setup", "run", "analyze", "_batch"])
    ap.add_argument("spec", nargs="?")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--scenarios")
    ap.add_argument("--locked", action="store_true")
    ap.add_argument("--stretch", type=int, default=840)
    ap.add_argument("--tag")
    ap.add_argument("--cooldown", type=int)
    opts = ap.parse_args()
    global COOLDOWN
    COOLDOWN = opts.cooldown
    if opts.command == "setup":
        setup()
    elif opts.command == "run":
        run(opts)
    elif opts.command == "_batch":
        batch(opts.spec)
    else:
        py = WORK / "venv" / "bin" / "python"
        sh([py, HERE / "analyze.py", WORK / "results", REPO / "docs" / "native-rewrite" / "perf"])


if __name__ == "__main__":
    main()
