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
  --attempts N        locked: a stretch in which a compiler or linker ran (2 s samples, ps) or a
                      run failed is set aside under <work>/discarded and run again, up to N times
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent.parent
REPO = NATIVE.parent
WORK = Path(os.environ.get("WAFT_BENCH_WORK", Path(os.environ.get("TMPDIR", "/tmp")) / "waft-bench")).resolve()

# (scenario, run.py extra args, seconds one run takes, measured on the development machine)
SCENARIOS = {
    "idle": ("idle", [], 312),
    "read": ("read:1000", ["--cooldown", "120"], 330),
    "complex": ("complex:20", ["--cooldown", "90"], 120),
    "images": ("images", ["--cooldown", "90"], 115),
    "accounts": ("accounts:10", ["--cooldown", "90"], 120),
    "compose": ("compose:20", ["--cooldown", "90"], 135),
    "settings": ("settings:30", ["--cooldown", "90"], 125),
    "translate": ("translate:20", ["--cooldown", "90"], 125),
    "scroll": ("scroll:10", ["--cooldown", "30"], 55),
    "background": ("background", ["--cooldown", "30"], 345),
    "stability": ("stability:30", ["--cooldown", "120", "--interval", "1000", "--limit", "2100", "--leaks"], 1990),
    # Shorter forms for the locked stretches (CPU and latency; memory comes from the full forms).
    "idle-cpu": ("idle", ["--idle", "180"], 195),
    "read-300": ("read:300", ["--cooldown", "30"], 100),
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
    for number, batch in enumerate(batches, 1):
        for attempt in range(1, opts.attempts + 1):
            spec = WORK / "runs" / "batch.json"
            spec.parent.mkdir(parents=True, exist_ok=True)
            spec.write_text(json.dumps({"results": str(results), "runs": batch}))
            cmd = [str(NATIVE / "scripts" / "locked.sh"), sys.executable, str(HERE / "bench.py"), "_batch", str(spec)]
            if COOLDOWN is not None:
                cmd += ["--cooldown", str(COOLDOWN)]
            subprocess.run(cmd)
            # A stretch that met a compiler (the type checks run outside the lock) or a failed run
            # is set aside, not reported, and run again.
            why = [d for d in (disturbed(results, app, key, rep) for app, key, rep in batch) if d]
            if not why:
                print(f"stretch {number}/{len(batches)}: clean", flush=True)
                break
            aside = WORK / "discarded" / tag / f"stretch{number}-attempt{attempt}-{int(time.time())}"
            for app, key, rep in batch:
                d = run_dir(results, app, key, rep)
                if d.exists():
                    (aside / app / d.parent.name).mkdir(parents=True, exist_ok=True)
                    shutil.move(str(d), str(aside / app / d.parent.name / d.name))
            print(f"stretch {number}/{len(batches)} attempt {attempt} set aside: {'; '.join(why)}", flush=True)


def run_dir(results: Path, app: str, key: str, rep: int) -> Path:
    return results / app / scenario(key)[0].replace(":", "-") / f"rep{rep}"


def disturbed(results: Path, app: str, key: str, rep: int):
    """Why this run doesn't count as a clean locked run, or None."""
    meta = run_dir(results, app, key, rep) / "meta.json"
    if not meta.exists():
        return f"{app} {key} rep{rep}: no result"
    m = json.loads(meta.read_text())
    if m.get("status") != "ok":
        return f"{app} {key} rep{rep}: {m.get('status')}"
    during = m.get("during", {})
    if during.get("builders_cpu_max", 0) >= BUILD_CPU_LIMIT:
        return f"{app} {key} rep{rep}: compilers at {during['builders_cpu_max']} % CPU"
    return None


BUILD_CPU_LIMIT = 20.0  # % of a core used by compilers and linkers (ps) at any 2 s sample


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
    ap.add_argument("--attempts", type=int, default=3, help="locked: tries per stretch before giving up on a clean one")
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
