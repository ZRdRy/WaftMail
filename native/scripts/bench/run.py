#!/usr/bin/env python3
"""Runs one benchmark scenario once in one client and records everything about it.

  run.py <native|desktop> <scenario> <rep> --out RESULTS --golden GOLDEN --work WORK
         [--native-bin PATH] [--desktop-bin PATH] [--cooldown S] [--idle S] [--interval MS]

One run at a time, nothing else of the benchmark beside it; bench.py runs them in order. Both
clients open windows, so a run must hold the build lane of scripts/locked.sh, which is the
lane for everything that opens a window (`WAFT_LANE=build scripts/locked.sh run.py …`; bench.py
and stallwatch.py do this themselves). run.py refuses to start without it.

What it does:
1. A fresh copy of the golden data directory (seed.py) for this run; for the desktop copy its
   WebKit state (~/Library/WebKit/WaftBench, ~/Library/Caches/WaftBench,
   ~/Library/HTTPStorages/WaftBench: a bare binary's WebKit data is named after it) removed.
2. For translate and stability, the loopback stand-in model (scripts/mock-llm-translate.py).
3. The client launched through `disclaim` (so it is its own responsible process and WebKit's
   XPC services are attributed to it), with the scenario, the plan and the model's URL.
4. `sampler` on its pid every --interval ms (every process it is responsible for).
5. Waits for the driver's `done` line, then the cool-down (--cooldown seconds; `idle` waits
   --idle seconds after the first list frame instead). `footprint` (all processes the client is
   responsible for, by category) when the activity ends and at the end of the cool-down;
   `vmmap --summary` of the main process at the end (and `leaks` with --leaks).
6. SIGTERM, then a summary of the machine state, data-directory sizes and the files.
7. Which app was frontmost during the run, from WindowServer's log (frontmost.py).
Everything goes to RESULTS/<app>/<scenario>/rep<rep>/.
"""
import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import frontmost  # noqa: E402

NATIVE = HERE.parent.parent
WEBKIT_DIRS = [Path.home() / "Library" / d / "WaftBench" for d in ("WebKit", "Caches", "HTTPStorages")]
NO_PROXY = {"NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}


def now_ms() -> float:
    return time.time() * 1000.0


def dir_size(path: Path) -> int:
    total = 0
    if path.exists():
        for p in path.rglob("*"):
            try:
                if p.is_file():
                    total += p.stat().st_size
            except OSError:
                pass
    return total


def machine_state() -> dict:
    load = os.getloadavg()
    top = subprocess.run(["ps", "-Ao", "pcpu=,rss=,comm="], capture_output=True, text=True).stdout.splitlines()
    rows = []
    for line in top:
        parts = line.strip().split(None, 2)
        if len(parts) == 3:
            try:
                rows.append((float(parts[0]), int(parts[1]), parts[2].rsplit("/", 1)[-1]))
            except ValueError:
                pass
    rows.sort(reverse=True)
    builders = sum(1 for _, _, n in rows if n in BUILDERS)
    vm = subprocess.run(["vm_stat"], capture_output=True, text=True).stdout
    free = re.search(r"Pages free:\s+(\d+)", vm)
    return {
        "time": time.strftime("%Y-%m-%d %H:%M:%S"),
        "load": [round(x, 2) for x in load],
        "top_cpu": [{"pcpu": c, "rss_kb": r, "name": n} for c, r, n in rows[:8]],
        "free_pages": int(free.group(1)) if free else None,
        "cpu_percent_total": round(sum(c for c, _, _ in rows), 1),
        "build_processes": builders,
        "waft_processes": sorted({n for _, _, n in rows if "waft" in n.lower()}),
    }


BUILDERS = ("cargo", "rustc", "ld", "ld64", "clang", "cc", "swift-frontend", "cargo-clippy", "clippy-driver", "rust-analyzer")


TEST_LANE_HOLDER = NATIVE / "target" / ".test.lock.holder"


def test_lane_holder():
    """What holds the build lock's test lane (scripts/locked.sh), if anything: `cargo test` runs
    there beside the build lane, so holding the build lock doesn't keep the machine quiet."""
    try:
        line = TEST_LANE_HOLDER.read_text().strip()
        os.kill(int(line.split()[0]), 0)
        return line
    except (OSError, ValueError, IndexError):
        return None


class LoadWatch(threading.Thread):
    """Every 2 s during the run: the load average, the compilers and linkers running (the
    repository's type checks run outside the build lock, so a locked run can still meet them),
    and whether the test lane is held."""

    def __init__(self):
        super().__init__(daemon=True)
        self.stop = threading.Event()
        self.samples = []
        self.test_lane = []

    def run(self):
        while not self.stop.wait(2.0):
            ps = subprocess.run(["ps", "-Ao", "pcpu=,comm="], capture_output=True, text=True).stdout.splitlines()
            count, cpu = 0, 0.0
            for line in ps:
                parts = line.strip().split(None, 1)
                if len(parts) == 2 and parts[1].rsplit("/", 1)[-1] in BUILDERS:
                    count += 1
                    try:
                        cpu += float(parts[0])
                    except ValueError:
                        pass
            holder = test_lane_holder()
            if holder and holder not in self.test_lane:
                self.test_lane.append(holder)
            self.samples.append((round(time.time() * 1000), os.getloadavg()[0], count, cpu, 1 if holder else 0))

    def summary(self) -> dict:
        s = self.samples
        if not s:
            return {}
        return {"samples": len(s), "load_max": max(x[1] for x in s), "load_mean": round(sum(x[1] for x in s) / len(s), 2),
                "builders_max": max(x[2] for x in s), "builders_seen": sum(1 for x in s if x[2] > 0),
                "builders_cpu_max": round(max(x[3] for x in s), 1),
                "test_lane_busy": sum(x[4] for x in s), "test_lane_holders": [h[:200] for h in self.test_lane],
                # [epoch ms, load, compilers' CPU %, test lane held], to line stalls up with the load
                "timeline": [[x[0], round(x[1], 1), round(x[3]), x[4]] for x in s]}


def footprint(pid: int, out: Path) -> None:
    # -t: the processes it is responsible for (WebKit's), grouped with it.
    subprocess.run(["footprint", "-t", "-p", str(pid), "-j", str(out)], capture_output=True, timeout=120)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("app", choices=["native", "desktop"])
    ap.add_argument("scenario")
    ap.add_argument("rep", type=int)
    ap.add_argument("--out", required=True)
    ap.add_argument("--golden", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--native-bin")
    ap.add_argument("--desktop-bin")
    ap.add_argument("--tools", required=True, help="directory with sampler and disclaim")
    ap.add_argument("--cooldown", type=float, default=120)
    ap.add_argument("--idle", type=float, default=300)
    ap.add_argument("--interval", type=int, default=500)
    ap.add_argument("--limit", type=float, default=840, help="give up on the scenario after this many seconds")
    ap.add_argument("--size", default="1280x820", help="native window size (the desktop app's default window is 1280x820)")
    ap.add_argument("--leaks", action="store_true", help="run `leaks` on the main process after the cool-down")
    ap.add_argument("--print-libraries", action="store_true",
                    help="dyld prints every library the client loads, as it loads it, to stderr.log (DYLD_PRINT_LIBRARIES)")
    args = ap.parse_args()
    if os.environ.get("WAFT_BUILD_LOCK_HELD") != "1" or os.environ.get("WAFT_LANE") != "build":
        raise SystemExit("run.py opens a window: run it in the build lane (WAFT_LANE=build scripts/locked.sh …)")

    name = args.scenario.replace(":", "-")
    out = Path(args.out) / args.app / name / f"rep{args.rep}"
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    work = Path(args.work) / f"{args.app}-{name}-rep{args.rep}"
    if "app.waftmail" in str(work) or "app.waftmail" in str(args.golden):
        raise SystemExit("refusing a path under the installed app's data")
    if work.exists():
        shutil.rmtree(work)
    data = work / "data"
    shutil.copytree(Path(args.golden) / "data", data)
    plan = Path(args.golden) / "plan.json"
    tools = Path(args.tools)

    if args.app == "desktop":
        for d in WEBKIT_DIRS:
            shutil.rmtree(d, ignore_errors=True)

    mock = None
    env = dict(os.environ, **NO_PROXY, WAFT_BENCH_PLAN=str(plan))
    env.pop("WAFT_BUILD_LOCK_HELD", None)
    if args.print_libraries:
        env["DYLD_PRINT_LIBRARIES"] = "1"  # set here: macOS drops DYLD_* on the way through /usr/bin/python3
    if args.scenario.startswith(("translate", "stability")):
        mock = subprocess.Popen([sys.executable, str(NATIVE / "scripts" / "mock-llm-translate.py"), str(out / "mock-requests.log")],
                                stdout=subprocess.PIPE, text=True)
        port = mock.stdout.readline().strip()
        env["WAFT_BENCH_MOCK_LLM"] = f"http://127.0.0.1:{port}/v1"

    if args.app == "native":
        cmd = [str(tools / "disclaim"), args.native_bin, "--data-dir", str(data), "--size", args.size, "--demo", f"bench:{args.scenario}"]
    else:
        env.update(WAFT_BENCH_DATA_DIR=str(data), WAFT_BENCH=args.scenario)
        cmd = [str(tools / "disclaim"), args.desktop_bin]

    meta = {"locked": os.environ.get("WAFT_BUILD_LOCK_HELD") == "1", "app": args.app, "scenario": args.scenario, "rep": args.rep, "cmd": [Path(c).name for c in cmd],
            "before": machine_state(), "data_bytes_before": dir_size(data)}
    stderr = open(out / "stderr.log", "w")
    stdout = open(out / "stdout.log", "w")
    watch = LoadWatch()
    watch.start()
    meta["t_spawn"] = now_ms()
    proc = subprocess.Popen(cmd, env=env, stdout=stdout, stderr=stderr, cwd=str(work))
    sampler = subprocess.Popen([str(tools / "sampler"), str(proc.pid), str(args.interval), str(out / "samples.csv")])
    meta["pid"] = proc.pid

    def events():
        try:
            text = (out / "stderr.log").read_text(errors="replace")
        except FileNotFoundError:
            return []
        return [l for l in text.splitlines() if l.startswith("[bench] ")]

    def wait_for(pred, limit):
        end = time.time() + limit
        while time.time() < end:
            if proc.poll() is not None:
                return False
            if pred(events()):
                return True
            time.sleep(0.25)
        return False

    status = "ok"
    first = wait_for(lambda ev: any(" first-list-frame" in e for e in ev), 120)
    if not first:
        status = "no-first-frame"
    elif args.scenario == "idle":
        t_first = float(next(e for e in events() if " first-list-frame" in e).split()[1])
        while now_ms() < t_first + args.idle * 1000 and proc.poll() is None:
            time.sleep(0.5)
        footprint(proc.pid, out / "footprint-end-activity.json")
    else:
        finished = wait_for(lambda ev: any(e.split()[2] in ("done", "error") for e in ev if len(e.split()) > 2), args.limit)
        if not finished:
            status = "timeout"
        if any(len(e.split()) > 2 and e.split()[2] == "error" for e in events()):
            status = "driver-error"
        meta["t_activity_end"] = now_ms()
        footprint(proc.pid, out / "footprint-end-activity.json")
        cool_end = time.time() + args.cooldown
        while time.time() < cool_end and proc.poll() is None:
            time.sleep(0.5)
    meta["t_end"] = now_ms()
    if proc.poll() is None:
        footprint(proc.pid, out / "footprint-end.json")
        vm = subprocess.run(["vmmap", "--summary", str(proc.pid)], capture_output=True, text=True, timeout=120)
        (out / "vmmap-main.txt").write_text(vm.stdout + vm.stderr)
        if args.leaks:
            # Unreachable malloc blocks in the main process (no stack logging, so no backtraces).
            lk = subprocess.run(["leaks", str(proc.pid)], capture_output=True, text=True, timeout=600)
            (out / "leaks-main.txt").write_text("\n".join((lk.stdout + lk.stderr).splitlines()[:600]) + "\n")
    watch.stop.set()
    meta["during"] = watch.summary()
    meta["after"] = machine_state()
    meta["exit_code_before_kill"] = proc.poll()
    if proc.poll() is None:
        proc.send_signal(signal.SIGTERM)
        try:
            proc.wait(10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
    try:
        sampler.wait(10)
    except subprocess.TimeoutExpired:
        sampler.terminate()
    if mock:
        mock.terminate()
    meta["status"] = status
    meta["data_bytes_after"] = dir_size(data)
    meta["data_files_after"] = {p.name: p.stat().st_size for p in data.iterdir() if p.is_file()}
    if args.app == "desktop":
        meta["webkit_bytes_after"] = {str(d.parent.name): dir_size(d) for d in WEBKIT_DIRS}
    # No WebKit/browser process may outlive the client.
    time.sleep(1)
    (out / "meta.json").write_text(json.dumps(meta, indent=1))
    shutil.rmtree(work, ignore_errors=True)
    try:
        frontmost.record(out)
    except (OSError, subprocess.SubprocessError, ValueError) as e:
        print(f"frontmost: {e}", file=sys.stderr)
    print(f"{args.app} {args.scenario} rep{args.rep}: {status}")


if __name__ == "__main__":
    main()
