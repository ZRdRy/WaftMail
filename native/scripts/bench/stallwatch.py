#!/usr/bin/env python3
"""Catches slow compose openings in the act and saves the client's stacks (README.md).

  stallwatch.py <out dir> [--scenario compose:300] [--native-bin PATH] [--threshold-ms 500]
                [--samples 12] [--seconds 2] [--cover 6,12,6p]

It opens windows, so it runs as one job in the build lane of scripts/locked.sh (it puts itself
there), and gives up on the scenario after --limit seconds (default 540) to keep the job under
about 10 minutes.

Runs the native client through `run.py` (an isolated copy of the sample mailbox, as for the
benchmark) and follows its driver's log. The driver presses ⌘N 500 ms after a compose window
has closed (300 ms after the last account in `stability`), and logs `compose-open` at the new
window's first frame. When no `compose-open` has come `--threshold-ms` after ⌘N, an opening is
stalling: `sample <pid> <seconds> -mayDie` records every thread's stack while it lasts. Each
capture is listed in <out dir>/stalls.json with the event that ended the wait and its time, and
the windows on screen as it started and ended (`windows.swift`, compiled to <work>/tools)
are saved beside it.
`spindump` would see the whole system, but it needs root.

`--cover` reproduces the stall on purpose. After the first `compose-open` it lays a plain
window from another app (`appkit-control.m`, launched through `disclaim`) over the client's
windows for each listed number of seconds, with 8 s between: `12` covers them whole, `12p`
only their left half (the client is in the background either way). stalls.json then lists each
cover and, for every opening that waited for one, how long after the cover went the frame came.
"""
import argparse
import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent.parent
WORK = Path(os.environ.get("WAFT_BENCH_WORK", Path(os.environ.get("TMPDIR", "/tmp")) / "waft-bench")).resolve()


def events(log: Path, seen: int):
    """New `[bench]` lines since the `seen`-th: (epoch ms, event, fields)."""
    if not log.exists():
        return [], seen
    lines = [l.split() for l in log.read_text(errors="replace").splitlines() if l.startswith("[bench]")]
    out = []
    for parts in lines[seen:]:
        if len(parts) >= 3:
            out.append((float(parts[1]), parts[2], dict(p.split("=", 1) for p in parts[3:] if "=" in p)))
    return out, len(lines)


def tools() -> Path:
    """Compiles the window lister and the cover window into <work>/tools, once."""
    out = WORK / "tools"
    out.mkdir(parents=True, exist_ok=True)
    built = {
        "windows": ["swiftc", "-O", "-o", out / "windows", HERE / "windows.swift"],
        "appkit-control": ["clang", "-fobjc-arc", "-O2", "-framework", "AppKit", "-o", out / "appkit-control", HERE / "appkit-control.m"],
        "disclaim": ["clang", "-O2", "-o", out / "disclaim", HERE / "disclaim.c"],
    }
    for name, cmd in built.items():
        source = Path(cmd[-1])
        if not (out / name).exists() or (out / name).stat().st_mtime < source.stat().st_mtime:
            subprocess.run(cmd, check=True, capture_output=True)
    return out


def client_frame(pid: int):
    """The bounds around the client's on-screen windows (x, y, width, height from the top left)."""
    rows = subprocess.run([WORK / "tools" / "windows"], capture_output=True, text=True).stdout.splitlines()[1:]
    boxes = []
    for row in rows:
        f = row.split(",")
        if int(f[1]) == pid and float(f[4]) > 0.5 and int(f[3]) == 0:
            x, y, w, h = map(int, f[5:9])
            boxes.append((x, y, x + w, y + h))
    if not boxes:
        return None
    x0, y0 = min(b[0] for b in boxes) - 30, min(b[1] for b in boxes) - 30
    x1, y1 = max(b[2] for b in boxes) + 30, max(b[3] for b in boxes) + 30
    return x0, y0, x1 - x0, y1 - y0


def cover(pid: int, plan: list, out: Path, covers: list) -> None:
    """Lays the control window over the client's for each planned stretch (see the docstring)."""
    for i, item in enumerate(plan):
        time.sleep(8)
        partial = item.endswith("p")
        seconds = float(item.rstrip("p"))
        frame = client_frame(pid)
        if frame is None:
            continue
        x, y, w, h = frame
        if partial:
            w //= 2
        entry = {"seconds": seconds, "partial": partial, "frame": [x, y, w, h], "start": time.time() * 1000}
        with open(out / f"cover-{i + 1:02d}.log", "w") as err:
            proc = subprocess.Popen([WORK / "tools" / "disclaim", WORK / "tools" / "appkit-control", "--frame",
                                     *map(str, (x, y, w, h)), str(seconds)], stderr=err)
            time.sleep(min(2, seconds / 2))
            (out / f"cover-{i + 1:02d}-windows.csv").write_text(
                subprocess.run([WORK / "tools" / "windows"], capture_output=True, text=True).stdout)
            proc.wait()
        entry["end"] = time.time() * 1000
        shown = [l for l in (out / f"cover-{i + 1:02d}.log").read_text().splitlines() if "window shown" in l]
        entry["shown"] = float(shown[0].rsplit("at=", 1)[1]) if shown else None
        covers.append(entry)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--scenario", default="compose:300")
    ap.add_argument("--native-bin", default=str(WORK / "bin" / "waftmail-native"))
    ap.add_argument("--threshold-ms", type=float, default=500)
    ap.add_argument("--samples", type=int, default=12, help="stop capturing after this many")
    ap.add_argument("--seconds", type=int, default=2)
    ap.add_argument("--limit", default="540")
    ap.add_argument("--attach", nargs=2, metavar=("PID", "LOG"),
                    help="watch a client a benchmark run already started, through its stderr.log")
    ap.add_argument("--cover", default="", help="cover the client's windows: seconds per cover, comma-separated; "
                    "a trailing p covers only the left half")
    args = ap.parse_args()
    if not args.attach and os.environ.get("WAFT_BUILD_LOCK_HELD") != "1":
        # Everything that opens a window holds the build lane; wait for it there.
        lane = NATIVE / "scripts" / "locked.sh"
        os.execve(str(lane), [str(lane), sys.executable, str(Path(__file__).resolve()), *sys.argv[1:]],
                  dict(os.environ, WAFT_LANE="build"))
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    tools()
    plan = [c for c in args.cover.split(",") if c]
    covers, coverer = [], None
    if args.attach:
        pid, log = int(args.attach[0]), Path(args.attach[1])

        class Attached:
            def poll(self):
                try:
                    os.kill(pid, 0)
                    return None
                except OSError:
                    return 0
        run = Attached()
    else:
        run = subprocess.Popen([sys.executable, HERE / "run.py", "native", args.scenario, "1", "--out", out / "run", "--golden",
                                WORK / "golden", "--work", out / "work", "--tools", WORK / "tools", "--native-bin", args.native_bin,
                                "--desktop-bin", "-", "--cooldown", "5", "--limit", args.limit])
        log = out / "run" / "native" / args.scenario.replace(":", "-") / "rep1" / "stderr.log"
        pid = None
    seen, armed, captures, opens = 0, None, [], []
    while run.poll() is None:
        if pid is None:
            found = subprocess.run(["pgrep", "-P", str(run.pid), "-x", "waftmail-native"], capture_output=True, text=True).stdout.split()
            pid = int(found[0]) if found else None
        new, seen = events(log, seen)
        for t, name, fields in new:
            for c in captures:
                if c["next_event"] is None and c["started"] < t:
                    c["next_event"] = {"event": name, "ms": float(fields["ms"]) if "ms" in fields else None, "logged": t}
            if name == "compose-close" or (name == "account" and fields.get("id") == "all"):
                # ⌘N follows 500 ms after a close (300 ms after the accounts round).
                armed = t + (500 if name == "compose-close" else 300)
            elif name == "compose-open":
                ms = float(fields.get("ms", "nan"))
                opens.append((t, ms))
                armed = None
                if plan and coverer is None and pid:
                    coverer = threading.Thread(target=cover, args=(pid, plan, out, covers), daemon=True)
                    coverer.start()
            elif armed is not None and name not in ("account",):
                armed = None  # something else came first (settings after the second compose)
        now = time.time() * 1000
        if pid and armed is not None and now - armed > args.threshold_ms and len(captures) < args.samples:
            n = len(captures) + 1
            path = out / f"stall-{n:02d}.txt"
            started = time.time() * 1000
            # The windows on screen, front to back, as the stall starts and after the sample:
            # GPUI draws no frame for a window macOS doesn't report as visible.
            windows = WORK / "tools" / "windows"
            if windows.exists():
                (out / f"stall-{n:02d}-windows-start.csv").write_text(subprocess.run([windows], capture_output=True, text=True).stdout)
            subprocess.run(["sample", str(pid), str(args.seconds), "1", "-mayDie", "-file", str(path)],
                           capture_output=True, timeout=args.seconds + 60)
            if windows.exists():
                (out / f"stall-{n:02d}-windows-end.csv").write_text(subprocess.run([windows], capture_output=True, text=True).stdout)
            captures.append({"file": path.name, "started": started, "ms_after_input_at_start": round(started - armed, 1),
                             "next_event": None})
            print(f"stall {n}: sampled {round(started - armed)} ms after ⌘N", flush=True)
            armed = None
        time.sleep(0.05)
    new, seen = events(log, seen)
    for t, name, fields in new:
        for c in captures:
            if c["next_event"] is None and c["started"] < t:
                c["next_event"] = {"event": name, "ms": float(fields["ms"]) if "ms" in fields else None, "logged": t}
        if name == "compose-open":
            opens.append((t, float(fields.get("ms", "nan"))))
    if coverer is not None:
        coverer.join(timeout=1)
    slow = [ms for _, ms in opens if ms > args.threshold_ms]
    for c in covers:
        # Openings whose wait overlapped this cover: when ⌘N came and how long after the cover the frame did.
        c["openings"] = [{"ms": ms, "input_after_shown_ms": round(t - ms - c["shown"], 1) if c["shown"] else None,
                          "frame_after_cover_ms": round(t - c["end"], 1)}
                         for t, ms in opens if t - ms < c["end"] and t > c["start"]]
    summary = {"scenario": args.scenario, "binary": args.native_bin, "openings": len(opens),
               f"over_{int(args.threshold_ms)}ms": len(slow), "slow_ms": slow, "captures": captures, "covers": covers}
    (out / "stalls.json").write_text(json.dumps(summary, indent=1))
    print(json.dumps({k: v for k, v in summary.items() if k != "captures"}), flush=True)


if __name__ == "__main__":
    main()
