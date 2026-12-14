#!/usr/bin/env python3
"""The benchmark from start to finish (README.md):

  bench.py setup                      tools, native build (locked) + private copy, desktop copy, golden data
  bench.py run [options]              the scenario matrix, old and new interleaved
  bench.py analyze                    tables, charts, leak notes (analyze.py)

Work files go to $WAFT_BENCH_WORK (default: $TMPDIR/waft-bench); results to <work>/results.

run options:
  --reps N            repetitions (default 3)
  --first-rep N       number of the first repetition (default 1), to add repetitions later
  --apps A,B          which clients (default native,desktop)
  --scenarios A,B     scenario names (default: the full list below)
  --locked            old/new pairs under the build lane of scripts/locked.sh, as many as fit
                      in --stretch seconds per turn, started only while its test lane is free
  --stretch S         longest locked stretch in seconds (default 840)
  --tag NAME          results subdirectory (default: "unlocked" or "locked")
  --cooldown S        override every scenario's cool-down (seconds)
  --attempts N        locked: a pair during which a compiler or linker ran (2 s samples, ps),
                      the test lane was held, or a run failed is set aside under
                      <work>/discarded and run again later, up to N times (default 12); clean
                      pairs from an earlier call are kept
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
    "stability-60": ("stability:60", ["--cooldown", "120", "--interval", "1000", "--limit", "3900", "--leaks"], 3790),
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
    for rep in range(opts.first_rep, opts.first_rep + opts.reps):
        order = [a for a in (["native", "desktop"] if rep % 2 else ["desktop", "native"]) if a in opts.apps.split(",")]
        for key in keys:
            pairs.append([(app, key, rep) for app in order])
    if not opts.locked:
        for pair in pairs:
            for app, key, rep in pair:
                subprocess.run([str(a) for a in run_args(app, key, rep, results)])
        return
    # Locked: each time this gets the build lane it runs pairs while the test lane stays free,
    # for at most --stretch seconds. A pair that met a compiler (type checks take no lock), the
    # test lane (`cargo test` runs beside the build lane) or a failure is set aside under
    # <work>/discarded, not reported, and run again later. Clean pairs from an earlier call
    # are kept, so the command can be run again after an interruption.
    todo = [pair for pair in pairs if any(disturbed(results, *r) for r in pair)]
    print(f"locked: {len(pairs) - len(todo)} of {len(pairs)} pairs already clean", flush=True)
    tries, given_up = [0] * len(todo), 0
    spec = WORK / "runs" / f"locked-{tag}.json"
    spec.parent.mkdir(parents=True, exist_ok=True)
    out = spec.with_suffix(".out.json")
    while todo:
        while test_lane_busy():
            time.sleep(15)
        spec.write_text(json.dumps({"results": str(results), "pairs": todo, "budget": opts.stretch, "tag": tag}))
        out.unlink(missing_ok=True)
        cmd = [str(NATIVE / "scripts" / "locked.sh"), sys.executable, str(HERE / "bench.py"), "_batch", str(spec)]
        if COOLDOWN is not None:
            cmd += ["--cooldown", str(COOLDOWN)]
        subprocess.run(cmd)
        outcome = json.loads(out.read_text()) if out.exists() else []
        if not outcome:
            print("locked: the test lane was held when the build lane came free; waiting", flush=True)
        keep, keep_tries = [], []
        tried = {i: why for i, why in outcome}
        for i, pair in enumerate(todo):
            if i in tried and tried[i] is None:
                continue
            n = tries[i] + (1 if i in tried else 0)
            if n >= opts.attempts:
                print(f"locked: gave up on {pair[0][1]} rep{pair[0][2]} after {n} disturbed tries", flush=True)
                given_up += 1
                continue
            keep.append(pair)
            keep_tries.append(n)
        todo, tries = keep, keep_tries
        print(f"locked: {len(pairs) - len(todo) - given_up} of {len(pairs)} pairs clean, {given_up} given up", flush=True)


def set_aside(results: Path, pair: list, tag: str) -> None:
    aside = WORK / "discarded" / tag / f"{pair[0][1]}-rep{pair[0][2]}-{int(time.time())}"
    for app, key, rep in pair:
        d = run_dir(results, app, key, rep)
        if d.exists():
            (aside / app / d.parent.name).mkdir(parents=True, exist_ok=True)
            shutil.move(str(d), str(aside / app / d.parent.name / d.name))


def test_lane_busy() -> bool:
    try:
        line = (NATIVE / "target" / ".test.lock.holder").read_text().strip()
        os.kill(int(line.split()[0]), 0)
        return True
    except (OSError, ValueError, IndexError):
        return False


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
    if during.get("test_lane_busy", 0):
        return f"{app} {key} rep{rep}: the test lane was held ({len(during.get('test_lane_holders', []))} commands)"
    return None


BUILD_CPU_LIMIT = 20.0  # % of a core used by compilers and linkers (ps) at any 2 s sample


def batch(spec_path: str) -> None:
    """One stretch under the build lane: pairs in order while the test lane is free and the
    stretch stays under its budget; the outcome of each pair (None when clean) goes to
    <spec>.out.json. Waits up to 90 s for a held test lane before giving the lane back."""
    spec = json.loads(Path(spec_path).read_text())
    results, budget, tag = Path(spec["results"]), spec["budget"], spec["tag"]
    out = Path(spec_path).with_suffix(".out.json")
    start, outcome = time.time(), []
    waited = 0
    while test_lane_busy() and waited < 90:
        time.sleep(5)
        waited += 5
    for i, pair in enumerate(spec["pairs"]):
        cost = sum(scenario(k)[2] for _, k, _ in pair)
        if test_lane_busy() or (outcome and time.time() - start + cost > budget):
            break
        why = None
        for app, key, rep in pair:
            d = run_dir(results, app, key, rep)
            if d.exists():
                set_aside(results, [(app, key, rep)], tag)
            subprocess.run([str(a) for a in run_args(app, key, rep, results)])
            why = disturbed(results, app, key, rep)
            if why:
                break
        if why:
            set_aside(results, pair, tag)
        outcome.append([i, why])
        out.write_text(json.dumps(outcome))
        print(f"locked: {pair[0][1]} rep{pair[0][2]}: {why or 'clean'}", flush=True)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["setup", "run", "analyze", "_batch"])
    ap.add_argument("spec", nargs="?")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--first-rep", type=int, default=1)
    ap.add_argument("--apps", default="native,desktop")
    ap.add_argument("--scenarios")
    ap.add_argument("--locked", action="store_true")
    ap.add_argument("--stretch", type=int, default=840)
    ap.add_argument("--tag")
    ap.add_argument("--cooldown", type=int)
    ap.add_argument("--attempts", type=int, default=12, help="locked: disturbed tries per pair before giving up on it")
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
