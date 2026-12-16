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
  --locked            CPU-sensitive: a job starts only while the test lane is free, and a run
                      during which a compiler or linker ran (2 s samples, ps), the test lane
                      was held, or another app was in front for over 5 % of the activity
                      (frontmost.py) is set aside and run again
  --stretch S         the most seconds of runs one build-lane job takes on (default 540; jobs
                      stay under about 10 minutes); 1 makes every run a job of its own
  --per-scenario      a job takes on runs of one scenario only (both clients' runs of it when
                      they fit in --stretch)
  --quiet             allow runs longer than a job (stability, 30 and 60 min): only once the
                      queue is empty and feature work has stopped
  --tag NAME          results subdirectory (default: "lane" or "locked")
  --cooldown S        override every scenario's cool-down (seconds)
  --native-bin PATH   measure another native build (for example a frozen build of a later tree,
                      with its own --tag); default <work>/bin/waftmail-native
  --ahead N           queue each job N places earlier (WAFT_QUEUE_AHEAD, at most 20): the runs
                      only start binaries built beforehand, so they need not wait behind
                      compiling jobs
  --attempts N        tries per run before giving up on it (default 12); a run that failed is
                      set aside under <work>/discarded and run again in a later job; clean
                      runs from an earlier call are kept

Every run opens a window, so every run is a job in the build lane of scripts/locked.sh (the
lane for anything that opens a window); run.py refuses to start outside it.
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
sys.path.insert(0, str(HERE))
import frontmost  # noqa: E402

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
        # What was built: the commit, and the uncommitted changes to native/ at that moment
        # (their count and a hash of the diff), recorded inside the lock with the build.
        state = ("{ git rev-parse HEAD; date; echo \"uncommitted files under native/: $(git status --porcelain -- . | wc -l)\"; "
                 "echo \"diff hash: $(git diff HEAD -- . | shasum -a 256 | cut -c1-16)\"; }")
        sh([NATIVE / "scripts" / "locked.sh", "sh", "-c",
            f"cargo build --release -p waftmail-native && cp target/release/waftmail-native '{bin_dir}/waftmail-native'"
            f" && {state} > '{bin_dir}/native-commit.txt'"], cwd=NATIVE)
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
NATIVE_BIN = None  # --native-bin (default <work>/bin/waftmail-native)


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
            "--work", WORK / "runs", "--tools", tools_dir(), "--native-bin", NATIVE_BIN or WORK / "bin" / "waftmail-native",
            "--desktop-bin", WORK / "desktop" / "target" / "release" / "WaftBench", *extra]


JOB_LIMIT = 600  # seconds: the longest a benchmark job may hold the build lane


def run(opts) -> None:
    keys = opts.scenarios.split(",") if opts.scenarios else DEFAULT
    tag = opts.tag or ("locked" if opts.locked else "lane")
    results = WORK / "results" / tag
    results.mkdir(parents=True, exist_ok=True)
    # Old and new back to back, the order alternating per repetition (A B, B A, A B, …).
    runs = []
    for rep in range(opts.first_rep, opts.first_rep + opts.reps):
        order = [a for a in (["native", "desktop"] if rep % 2 else ["desktop", "native"]) if a in opts.apps.split(",")]
        for key in keys:
            runs += [(app, key, rep) for app in order]
    long = sorted({key for _, key, _ in runs if scenario(key)[2] > JOB_LIMIT})
    if long and not opts.quiet:
        raise SystemExit(f"{', '.join(long)}: one run takes longer than a build-lane job may ({JOB_LIMIT} s); "
                         "these wait for a quiet machine (--quiet, when the queue is empty)")
    # Every run opens a window, so every run is a job in the build lane (scripts/locked.sh),
    # with as many runs per job as fit in --stretch seconds. A run that failed, or with
    # --locked met a compiler or the test lane, is set aside under <work>/discarded, not
    # reported, and run again in a later job. Clean runs from an earlier call are kept, so the
    # command can be run again after an interruption.
    todo = [r for r in runs if disturbed(results, *r, strict=opts.locked)]
    print(f"{tag}: {len(runs) - len(todo)} of {len(runs)} runs already clean", flush=True)
    tries, given_up = [0] * len(todo), 0
    spec = WORK / "runs" / f"jobs-{tag}.json"
    spec.parent.mkdir(parents=True, exist_ok=True)
    out = spec.with_suffix(".out.json")
    while todo:
        while opts.locked and test_lane_busy():
            time.sleep(15)
        budget = max(scenario(todo[0][1])[2], opts.stretch) if opts.quiet else opts.stretch
        spec.write_text(json.dumps({"results": str(results), "runs": todo, "budget": budget, "tag": tag,
                                    "strict": opts.locked, "per_scenario": opts.per_scenario}))
        out.unlink(missing_ok=True)
        cmd = [str(NATIVE / "scripts" / "locked.sh"), sys.executable, str(HERE / "bench.py"), "_batch", str(spec)]
        if COOLDOWN is not None:
            cmd += ["--cooldown", str(COOLDOWN)]
        if NATIVE_BIN:
            cmd += ["--native-bin", str(NATIVE_BIN)]
        env = dict(os.environ, WAFT_LANE="build")
        if opts.ahead:
            env["WAFT_QUEUE_AHEAD"] = str(opts.ahead)
        subprocess.run(cmd, env=env)
        outcome = json.loads(out.read_text()) if out.exists() else []
        if not outcome:
            print(f"{tag}: the test lane was held when the build lane came free; waiting", flush=True)
        keep, keep_tries = [], []
        tried = {i: why for i, why in outcome}
        for i, r in enumerate(todo):
            if i in tried and tried[i] is None:
                continue
            n = tries[i] + (1 if i in tried else 0)
            if n >= opts.attempts:
                print(f"{tag}: gave up on {r[0]} {r[1]} rep{r[2]} after {n} tries", flush=True)
                given_up += 1
                continue
            keep.append(r)
            keep_tries.append(n)
        todo, tries = keep, keep_tries
        print(f"{tag}: {len(runs) - len(todo) - given_up} of {len(runs)} runs clean, {given_up} given up", flush=True)


def set_aside(results: Path, app: str, key: str, rep: int, tag: str) -> None:
    d = run_dir(results, app, key, rep)
    if d.exists():
        aside = WORK / "discarded" / tag / f"{key}-rep{rep}-{int(time.time())}" / app / d.parent.name
        aside.mkdir(parents=True, exist_ok=True)
        shutil.move(str(d), str(aside / d.name))


def test_lane_busy() -> bool:
    try:
        line = (NATIVE / "target" / ".test.lock.holder").read_text().strip()
        os.kill(int(line.split()[0]), 0)
        return True
    except (OSError, ValueError, IndexError):
        return False


def run_dir(results: Path, app: str, key: str, rep: int) -> Path:
    return results / app / scenario(key)[0].replace(":", "-") / f"rep{rep}"


def disturbed(results: Path, app: str, key: str, rep: int, strict: bool = True):
    """Why this run doesn't count, or None. `strict` (--locked): also when a compiler ran or the
    test lane was held during it."""
    meta = run_dir(results, app, key, rep) / "meta.json"
    if not meta.exists():
        return f"{app} {key} rep{rep}: no result"
    m = json.loads(meta.read_text())
    if m.get("status") != "ok":
        return f"{app} {key} rep{rep}: {m.get('status')}"
    if not strict:
        return None
    during = m.get("during", {})
    if during.get("builders_cpu_max", 0) >= BUILD_CPU_LIMIT:
        return f"{app} {key} rep{rep}: compilers at {during['builders_cpu_max']} % CPU"
    if during.get("test_lane_busy", 0):
        return f"{app} {key} rep{rep}: the test lane was held ({len(during.get('test_lane_holders', []))} commands)"
    # Another app in front: the native client then draws at most every 33 ms (an inactive
    # window), which lowers its CPU and slows its frames (frontmost.py).
    share = frontmost.activity_share(run_dir(results, app, key, rep))
    if share is not None and share < FRONT_SHARE:
        return f"{app} {key} rep{rep}: another app was in front for {100 * (1 - share):.0f} % of the activity"
    return None


FRONT_SHARE = 0.95  # --locked: the least part of the activity the client must be the frontmost app


BUILD_CPU_LIMIT = 20.0  # % of a core used by compilers and linkers (ps) at any 2 s sample


def batch(spec_path: str) -> None:
    """One job in the build lane: runs in order while the job stays under its budget (and, when
    strict, the test lane is free); the outcome of each run (None when clean) goes to
    <spec>.out.json. Strict jobs wait up to 90 s for a held test lane before giving the lane back."""
    spec = json.loads(Path(spec_path).read_text())
    results, budget, tag, strict = Path(spec["results"]), spec["budget"], spec["tag"], spec["strict"]
    out = Path(spec_path).with_suffix(".out.json")
    start, outcome = time.time(), []
    waited = 0
    while strict and test_lane_busy() and waited < 90:
        time.sleep(5)
        waited += 5
    planned = 0  # the runs' expected seconds so far, in case they ran shorter than expected
    for i, (app, key, rep) in enumerate(spec["runs"]):
        if strict and test_lane_busy():
            break
        if outcome and max(time.time() - start, planned) + scenario(key)[2] > budget:
            break  # (the first run always goes: --stretch 1 makes every run a job of its own)
        if outcome and spec.get("per_scenario") and key != spec["runs"][0][1]:
            break
        planned += scenario(key)[2]
        set_aside(results, app, key, rep, tag)
        subprocess.run([str(a) for a in run_args(app, key, rep, results)])
        why = disturbed(results, app, key, rep, strict)
        if why:
            set_aside(results, app, key, rep, tag)
        outcome.append([i, why])
        out.write_text(json.dumps(outcome))
        print(f"{tag}: {app} {key} rep{rep}: {why or 'clean'}", flush=True)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["setup", "run", "analyze", "_batch"])
    ap.add_argument("spec", nargs="?")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--first-rep", type=int, default=1)
    ap.add_argument("--apps", default="native,desktop")
    ap.add_argument("--scenarios")
    ap.add_argument("--locked", action="store_true")
    ap.add_argument("--stretch", type=int, default=540)
    ap.add_argument("--per-scenario", action="store_true", help="one scenario per build-lane job")
    ap.add_argument("--quiet", action="store_true", help="allow runs longer than a job (only on a quiet machine)")
    ap.add_argument("--tag")
    ap.add_argument("--cooldown", type=int)
    ap.add_argument("--attempts", type=int, default=12, help="tries per run before giving up on it")
    ap.add_argument("--native-bin", help="another native build (default <work>/bin/waftmail-native)")
    ap.add_argument("--ahead", type=int, default=0, help="WAFT_QUEUE_AHEAD for each job (prebuilt binaries only)")
    opts = ap.parse_args()
    global COOLDOWN, NATIVE_BIN
    COOLDOWN = opts.cooldown
    NATIVE_BIN = opts.native_bin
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
