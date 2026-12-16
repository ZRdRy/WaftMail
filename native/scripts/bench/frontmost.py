#!/usr/bin/env python3
"""Which app was frontmost during a run, from WindowServer's log (README.md).

  frontmost.py <results dir>...     writes frontmost.json into every run directory without one

The clients' drivers send their keys inside the app, so a driver keeps going while another app
is in front. A window opened then goes behind that app's window, and macOS reports it covered.
The native client draws no frame for a covered window until it is uncovered (GPUI stops its
display link), so the latency includes however long the other app stayed in front. Both
clients get the same rule: analyze.py counts a latency only if the client was frontmost from
its input to its frame.

WindowServer logs "Process now frontmost" with the pid on every change, and the unified log
is readable without root (`log show`). Each frontmost.json holds:
- the client's pid;
- the changes in the run, starting with the app in front 30 s before it (epoch ms, pid or
  null when the log hides it);
- names for the pids that started in that time.
"""
import datetime
import json
import re
import subprocess
import sys
from pathlib import Path

FRONT = re.compile(r"Process now frontmost: (?:\(<private>:(\d+)\)|(.*))$")
CREATED = re.compile(r"Process creation: \S+ \((.*?)\) connectionID: \S+ pid: (\d+)")


def stamp(ms: float, up: bool = False) -> str:
    t = datetime.datetime.fromtimestamp(ms / 1000)
    if up:
        t += datetime.timedelta(seconds=1)
    return t.strftime("%Y-%m-%d %H:%M:%S")


def changes(start_ms: float, end_ms: float):
    """(changes, names) between the two times: [[epoch ms, pid or None]], {pid: name}."""
    out = subprocess.run(
        ["/usr/bin/log", "show", "--start", stamp(start_ms), "--end", stamp(end_ms, up=True), "--style", "compact",
         "--predicate", 'process == "WindowServer" AND (eventMessage CONTAINS "Process now frontmost" '
                        'OR eventMessage CONTAINS "Process creation")'],
        capture_output=True, text=True, timeout=600).stdout
    found, names = [], {}
    for line in out.splitlines():
        m = re.match(r"(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d+)", line)
        if not m:
            continue
        t = datetime.datetime.strptime(m.group(1)[:23], "%Y-%m-%d %H:%M:%S.%f").timestamp() * 1000
        f = FRONT.search(line)
        if f:
            found.append([round(t, 1), int(f.group(1)) if f.group(1) else None])
            continue
        c = CREATED.search(line)
        if c:
            names[int(c.group(2))] = c.group(1)
    return found, names


def record(run: Path) -> dict:
    meta = json.loads((run / "meta.json").read_text())
    found, names = changes(meta["t_spawn"] - 30000, meta["t_end"] + 2000)
    # Keep the last change before the client started, as the starting state.
    before = [c for c in found if c[0] < meta["t_spawn"]]
    kept = before[-1:] + [c for c in found if c[0] >= meta["t_spawn"]]
    data = {"client": meta["pid"], "changes": kept, "names": {str(k): v for k, v in names.items()},
            "log_lines": len(found)}
    (run / "frontmost.json").write_text(json.dumps(data))
    return data


def frontmost_at(data: dict, t: float):
    pid = None
    for at, p in data["changes"]:
        if at > t:
            break
        pid = p
    return pid


def client_in_front(data: dict, a: float, b: float) -> bool:
    """Whether the client was frontmost from `a` to `b` (epoch ms)."""
    if frontmost_at(data, a) != data["client"]:
        return False
    return all(p == data["client"] for at, p in data["changes"] if a < at <= b)


def share_in_front(data: dict, a: float, b: float) -> float:
    """The part of `a`..`b` (epoch ms) during which the client was frontmost, 0 to 1."""
    if b <= a:
        return 1.0
    current, since, front = frontmost_at(data, a), a, 0.0
    for at, pid in data["changes"]:
        if at <= a:
            continue
        if at >= b:
            break
        if current == data["client"]:
            front += at - since
        current, since = pid, at
    if current == data["client"]:
        front += b - since
    return front / (b - a)


def activity_share(run: Path):
    """The part of a run's activity (scenario start to done; for `idle`, first frame to the
    end) during which the client was frontmost, or None when it isn't known."""
    try:
        data = json.loads((run / "frontmost.json").read_text())
        meta = json.loads((run / "meta.json").read_text())
    except (OSError, ValueError):
        return None
    if not data.get("log_lines"):
        return None
    events = {}
    for line in (run / "stderr.log").read_text(errors="replace").splitlines():
        parts = line.split()
        if len(parts) > 2 and parts[0] == "[bench]":
            events.setdefault(parts[2], float(parts[1]))
    if meta.get("scenario") == "idle":
        a, b = events.get("first-list-frame"), meta.get("t_end")
    else:
        a, b = events.get("scenario-start"), events.get("done")
    if a is None or b is None:
        return None
    return share_in_front(data, a, b)


def main() -> None:
    for root in sys.argv[1:]:
        for meta in sorted(Path(root).rglob("meta.json")):
            run = meta.parent
            if (run / "frontmost.json").exists():
                continue
            data = record(run)
            print(f"{run.relative_to(root)}: {len(data['changes'])} changes", flush=True)


if __name__ == "__main__":
    main()
