#!/usr/bin/env python3
"""Turns run.py's raw files into numbers, tables and charts.

  analyze.py <results dir> <chart dir>

<results dir> holds one subdirectory per series of runs (e.g. `unlocked`, `locked`, `quiet`),
each <app>/<scenario>/rep<N>/ as run.py writes them. Writes <results dir>/summary.json (every
run's numbers), tables.md (median and range per scenario, old vs new) into both directories,
and PNG charts into <chart dir>/<series>/.

Definitions (all from the sampler's per-process phys_footprint, summed over every process the
app is responsible for at each sample):
- startup: the driver's `first-list-frame` time minus the launcher's spawn time.
- after start: median total in the 3 s between the first list frame and the scenario start.
- peak: highest total sample of the run.
- steady: median total over the last 20 % (at least 10 s) of the activity.
- fall-back: median total over the last 30 s of the cool-down.
- trend: least-squares slope of the total over the activity, MB per minute.
- CPU / GPU / disk / energy: the sum over processes of each counter's growth in the window.
- latencies: the driver's `ms=` for each event, counted only if the client was the frontmost
  app from the input to the frame (frontmost.json, from WindowServer's log; frontmost.py fills
  it in for older runs); the others are counted as dropped. `restore` and `show` are exempt:
  their input is what brings the client to the front.
"""
import csv
import json
import math
import re
import statistics
import sys
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import frontmost  # noqa: E402

MB = 1024 * 1024
# Latencies whose input brings the client to the front: not filtered by the frontmost app.
TO_FRONT = ("restore", "show")


def kind_of(name: str, app: str) -> str:
    if name in ("waftmail-native", "WaftBench", "disclaim"):
        return "main"
    if "WebKit.WebContent" in name:
        return "WebContent"
    if "WebKit.GPU" in name:
        return "WebKit GPU"
    if "WebKit.Networking" in name:
        return "WebKit Networking"
    if "SafariPlatformSupport" in name:
        return "SafariPlatformSupport.Helper"
    return "other"


def parse_events(path: Path):
    events = []
    for line in path.read_text(errors="replace").splitlines():
        if not line.startswith("[bench] "):
            continue
        parts = line.split()
        if len(parts) < 3:
            continue
        fields = {}
        for p in parts[3:]:
            if "=" in p:
                k, v = p.split("=", 1)
                fields[k] = v
        try:
            events.append((float(parts[1]), parts[2], fields))
        except ValueError:
            pass
    return events


def load_samples(path: Path, app: str):
    ticks = defaultdict(dict)  # t -> pid -> row
    with open(path) as f:
        for row in csv.DictReader(f):
            try:
                t = float(row["t_ms"])
            except (ValueError, KeyError):
                continue
            ticks[t][int(row["pid"])] = {
                "name": row["name"],
                "kind": kind_of(row["name"], app),
                "fp": int(row["footprint"]),
                "max": int(row["max_footprint"]),
                "cpu": int(row["user_ns"]) + int(row["sys_ns"]),
                "dr": int(row["disk_read"]),
                "dw": int(row["disk_written"]),
                "nj": int(row["energy_nj"]),
                "gpu": int(row["gpu_ns"]),
            }
    return sorted(ticks.items())


def median(xs):
    xs = [x for x in xs if x is not None and not (isinstance(x, float) and math.isnan(x))]
    return statistics.median(xs) if xs else None


def window(ticks, a, b):
    return [(t, procs) for t, procs in ticks if a <= t <= b]


def total(procs, kind=None):
    return sum(p["fp"] for p in procs.values() if kind is None or p["kind"] == kind) / MB


def counter_delta(ticks, key, a, b):
    """Sum over processes of the counter's growth between a and b."""
    first, last = {}, {}
    for t, procs in ticks:
        if t < a or t > b:
            continue
        for pid, p in procs.items():
            first.setdefault(pid, p[key])
            last[pid] = p[key]
    return sum(max(0, last[pid] - first[pid]) for pid in last)


def counter_at(ticks, key, at):
    """Sum over processes alive at the first sample at or after `at` of the counter's value."""
    for t, procs in ticks:
        if t >= at:
            return sum(p[key] for p in procs.values())
    return None


def slope(points):
    if len(points) < 3:
        return None
    n = len(points)
    mx = sum(x for x, _ in points) / n
    my = sum(y for _, y in points) / n
    den = sum((x - mx) ** 2 for x, _ in points)
    if den == 0:
        return None
    return sum((x - mx) * (y - my) for x, y in points) / den


def run_metrics(d: Path, tag: str):
    meta = json.loads((d / "meta.json").read_text())
    app = meta["app"]
    events = parse_events(d / "stderr.log")
    ticks = load_samples(d / "samples.csv", app) if (d / "samples.csv").exists() else []
    ev = lambda name: [e for e in events if e[1] == name]
    r = {
        "tag": tag, "app": app, "scenario": meta["scenario"], "rep": meta["rep"], "status": meta["status"],
        "locked": meta.get("locked", False),
        "load_before": meta["before"]["load"][0], "load_after": meta["after"]["load"][0],
        "builds_before": meta["before"].get("build_processes"), "builds_after": meta["after"].get("build_processes"),
        "dir": str(d),
    }
    during = meta.get("during") or {}
    if during:
        r["during_text"] = f"{during['load_max']:.1f}, {during['builders_cpu_max']:.0f}" + (
            f", test lane held in {during['test_lane_busy']}/{during['samples']} samples" if "test_lane_busy" in during else "")
        r["load_max_during"] = during["load_max"]
        r["builders_cpu_max"] = during["builders_cpu_max"]
    if not ticks or not ev("first-list-frame"):
        return r
    t_spawn = meta["t_spawn"]
    t_first = ev("first-list-frame")[0][0]
    t_start = ev("scenario-start")[0][0] if ev("scenario-start") else t_first + 3000
    done = ev("done")
    t_end = meta["t_end"]
    if meta["scenario"] == "idle":
        t_done = t_end
    else:
        t_done = done[0][0] if done else meta.get("t_activity_end", t_end)
    r["startup_ms"] = t_first - t_spawn
    totals = [(t, total(p)) for t, p in ticks]
    r["after_start"] = median([v for t, v in totals if t_first <= t <= t_start])
    r["peak"] = max(v for _, v in totals)
    act = [(t, v) for t, v in totals if t_start <= t <= t_done]
    if act:
        r["active_median"] = median([v for _, v in act])
        span = t_done - t_start
        tail_from = t_done - max(10000, 0.2 * span)
        r["steady"] = median([v for t, v in act if t >= tail_from])
        r["end_activity"] = act[-1][1]
        # A slope over a few seconds of activity says nothing about growth; only report it
        # for activities of at least a minute.
        if span >= 60000:
            r["trend_mb_per_min"] = slope([((t - t_start) / 60000, v) for t, v in act])
        if span >= 600000:
            # Long runs: the first and last five minutes, and the trend once warmed up.
            r["first5"] = median([v for t, v in act if t <= t_start + 300000])
            r["last5"] = median([v for t, v in act if t >= t_done - 300000])
            r["trend_second_half"] = slope([((t - t_start) / 60000, v) for t, v in act if t >= t_start + span / 2])
            mains = [(t, total(p, "main")) for t, p in ticks if t_start <= t <= t_done]
            r["main_first5"] = median([v for t, v in mains if t <= t_start + 300000])
            r["main_last5"] = median([v for t, v in mains if t >= t_done - 300000])
            r["main_trend_second_half"] = slope([((t - t_start) / 60000, v) for t, v in mains if t >= t_start + span / 2])
        r["activity_s"] = span / 1000
    if meta["scenario"] != "idle":
        cool = [v for t, v in totals if t >= t_end - 30000 and t > t_done]
        r["fallback"] = median(cool)
    else:
        r["fallback"] = None
    if meta["scenario"] == "background" and all(ev(x) for x in ("minimize", "restore", "hide", "show")):
        # Memory and CPU in each phase: just after start, minimised, restored, closed to the background
        # (before and after the 120 s release), shown again.
        tm, tr, th, ts = ev("minimize")[0][0], ev("restore")[0][0], ev("hide")[0][0], ev("show")[0][0]
        phases = {"after start (3 s)": (t_first, tm), "minimised": (tm + 5000, tr), "restored": (tr + 5000, th),
                  "hidden, first 2 min": (th + 5000, th + 115000), "hidden, after 2 min": (th + 125000, ts),
                  "shown again": (ts + 5000, t_done)}
        r["phases"] = {}
        for name, (a, b) in phases.items():
            if b - a < 3000:
                continue
            r["phases"][name] = {"mb": median([v for t, v in totals if a <= t <= b]),
                                 "cpu_pct": 100 * counter_delta(ticks, "cpu", a, b) / 1e9 / ((b - a) / 1000)}
    # Per-process kind at the steady window.
    kinds = defaultdict(list)
    tail = [(t, p) for t, p in ticks if t_start <= t <= t_done]
    tail = tail[int(len(tail) * 0.8):] if tail else []
    for t, procs in tail:
        per = defaultdict(float)
        for p in procs.values():
            per[p["kind"]] += p["fp"] / MB
        for k in ("main", "WebContent", "WebKit GPU", "WebKit Networking", "SafariPlatformSupport.Helper", "other"):
            kinds[k].append(per.get(k, 0.0))
    r["steady_by_kind"] = {k: median(v) for k, v in kinds.items()}
    r["processes"] = sorted({p["name"] for _, procs in ticks for p in procs.values()})
    r["max_processes"] = max(len(p) for _, p in ticks)
    # Marks (read-100 …): median total over the 5 s before each.
    for t, name, f in ev("mark"):
        label = f.get("label", "")
        if label.startswith("read-"):
            r[f"mem_{label}"] = median([v for tt, v in totals if t - 5000 <= tt <= t])
    # Reading: memory against mails read, from the 200th on (past the caches' warm-up).
    opens = [t for t, name, f in events if name == "open" and f.get("kind") == "read"]
    if len(opens) >= 300:
        def near(t, kind=None):
            vals = [total(p, kind) for tt, p in ticks if abs(tt - t) <= 600]
            return median(vals)
        pts = [(n / 100, near(t)) for n, t in enumerate(opens, 1) if n >= 200]
        r["read_slope_per_100"] = slope([(x, y) for x, y in pts if y is not None])
        pts = [(n / 100, near(t, "main")) for n, t in enumerate(opens, 1) if n >= 200]
        r["read_slope_per_100_main"] = slope([(x, y) for x, y in pts if y is not None])
    # CPU, GPU, disk, energy.
    act_s = max(0.001, (t_done - t_start) / 1000)
    r["cpu_s_activity"] = counter_delta(ticks, "cpu", t_start, t_done) / 1e9
    r["cpu_pct_activity"] = 100 * r["cpu_s_activity"] / act_s
    r["gpu_ms_activity"] = counter_delta(ticks, "gpu", t_start, t_done) / 1e6
    r["gpu_pct_activity"] = 100 * r["gpu_ms_activity"] / 1000 / act_s
    r["energy_j_activity"] = counter_delta(ticks, "nj", t_start, t_done) / 1e9
    r["cpu_s_startup"] = (counter_at(ticks, "cpu", t_first + 3000) or 0) / 1e9
    # Disk: each process's counters from its start (all of them start with or after the client),
    # as last seen, summed: the whole run.
    last = {}
    for _, procs in ticks:
        for pid, p in procs.items():
            last[pid] = p
    r["disk_read_mb"] = sum(p["dr"] for p in last.values()) / MB
    r["disk_written_mb"] = sum(p["dw"] for p in last.values()) / MB
    if meta["scenario"] == "idle":
        # Idle CPU after the first minute (start-up work done).
        a, b = t_first + 60000, t_end
        r["idle_cpu_pct"] = 100 * counter_delta(ticks, "cpu", a, b) / 1e9 / max(0.001, (b - a) / 1000)
        r["idle_gpu_pct"] = 100 * counter_delta(ticks, "gpu", a, b) / 1e9 / max(0.001, (b - a) / 1000)
        r["idle_settled"] = median([v for t, v in totals if t_first + 10000 <= t <= t_first + 60000])
        r["idle_cpu_pct_first_min"] = 100 * counter_delta(ticks, "cpu", t_first, t_first + 60000) / 1e9 / 60
    if meta["scenario"] != "idle":
        cool_a = t_done + 5000
        if t_end - cool_a > 20000:
            r["cooldown_cpu_pct"] = 100 * counter_delta(ticks, "cpu", cool_a, t_end) / 1e9 / ((t_end - cool_a) / 1000)
    r["data_growth_mb"] = (meta.get("data_bytes_after", 0) - meta.get("data_bytes_before", 0)) / MB
    if "webkit_bytes_after" in meta:
        r["webkit_dirs_mb"] = sum(meta["webkit_bytes_after"].values()) / MB
    # Latencies, while the client was in front (see the docstring).
    fm = None
    if (d / "frontmost.json").exists():
        fm = json.loads((d / "frontmost.json").read_text())
        if not fm.get("log_lines"):
            fm = None
    r["frontmost_known"] = fm is not None
    share = frontmost.activity_share(d)
    if share is not None:
        r["front_pct"] = 100 * share
    if fm is not None and ev("first-list-frame"):
        r["startup_in_front"] = frontmost.frontmost_at(fm, ev("first-list-frame")[0][0]) == fm["client"]
    lat, dropped = defaultdict(list), defaultdict(int)
    for t, name, f in events:
        if "ms" in f:
            try:
                ms = float(f["ms"])
            except ValueError:
                continue
            key = name
            if name == "open":
                key = f"open-{f.get('kind', '')}"
            elif name == "translate":
                key = f"translate-{f.get('dir', '')}"
                if f.get("status") == "failed":
                    key += "-failed"
            if fm is not None and name not in TO_FRONT and not frontmost.client_in_front(fm, t - ms, t):
                dropped[key] += 1
                continue
            lat[key].append(ms)
    r["latency"] = dict(lat)
    r["latency_dropped"] = dict(dropped)
    sc = ev("scroll")
    if sc:
        # As the latencies: only scrolls during which the client was in front (GPUI draws an
        # inactive window at most every 33 ms).
        kept = [(t, f) for t, _, f in sc
                if fm is None or frontmost.client_in_front(fm, t - float(f.get("seconds", 0)) * 1000, t)]
        r["scroll"] = [{k: float(v) for k, v in f.items()} for _, f in kept]
        r["scroll_dropped"] = len(sc) - len(kept)
    # Footprint tool, end of activity and end of cool-down: total and top categories.
    for which in ("footprint-end-activity", "footprint-end"):
        p = d / f"{which}.json"
        if p.exists():
            try:
                fp = json.loads(p.read_text())
            except json.JSONDecodeError:
                continue
            cats = defaultdict(lambda: [0, 0])
            # Each process's own memory, plus the shared memory footprint charges to one of them
            # (IOSurfaces between the app and WebKit's processes): together the total.
            charged = [proc.get("categories", {}) for proc in fp.get("processes", [])]
            charged += [e.get("categories", {}) for e in fp.get("shared", []) if "specific_to_pid" in e]
            for categories in charged:
                for name, c in categories.items():
                    cats[name][0] += c.get("dirty", 0) + c.get("swapped", 0)
                    cats[name][1] += c.get("reclaimable", 0)
            r[which] = {
                "total_mb": fp.get("total footprint", 0) / MB,
                "processes": {f"{p['name']}[{p['pid']}]": p["footprint"] / MB for p in fp.get("processes", [])},
                "categories": {k: {"dirty_mb": v[0] / MB, "reclaimable_mb": v[1] / MB} for k, v in sorted(cats.items(), key=lambda kv: -kv[1][0])},
            }
    lk = d / "leaks-main.txt"
    if lk.exists():
        m = re.search(r"(\d+) leaks? for (\d+) total leaked bytes", lk.read_text(errors="replace"))
        r["leaks"] = {"count": int(m.group(1)), "bytes": int(m.group(2))} if m else {"error": lk.read_text(errors="replace")[:300]}
    vm = d / "vmmap-main.txt"
    if vm.exists():
        m = re.search(r"^TOTAL\s+(\S+)\s+(\S+)\s+(\S+)\s+(\S+)\s+(\d+)\s+(\S+)\s+(\S+)\s+(\d+)%", vm.read_text(), re.M)
        if m:
            r["malloc_main"] = {"resident": m.group(2), "allocated": m.group(6), "frag": m.group(7), "frag_pct": int(m.group(8))}
    return r


def to_mb(text: str):
    m = re.match(r"([\d.]+)([KMG]?)", text)
    if not m:
        return None
    v = float(m.group(1))
    return v / 1024 if m.group(2) == "K" else v * 1024 if m.group(2) == "G" else v


def stats(xs):
    xs = sorted(x for x in xs if x is not None)
    if not xs:
        return None
    return {"median": statistics.median(xs), "min": xs[0], "max": xs[-1], "n": len(xs)}


def pct(xs, q):
    xs = sorted(xs)
    if not xs:
        return None
    return xs[min(len(xs) - 1, int(round((len(xs) - 1) * q)))]


def fmt(s, digits=0, unit=""):
    if not s:
        return "–"
    f = f"{{:.{digits}f}}"
    if s["n"] == 1:
        return f.format(s["median"]) + unit
    return f"{f.format(s['median'])}{unit} ({f.format(s['min'])}–{f.format(s['max'])})"


SCENARIO_ORDER = ["idle", "read:1000", "complex:20", "images", "accounts:10", "compose:20", "settings:30", "translate:20", "scroll:10", "background", "stability:30"]
LAT_KEYS = ["open-read", "open-complex", "open-simple", "open-image", "images", "translate-on", "translate-off", "account",
            "compose-open", "compose-close", "settings-open", "settings-close", "restore", "show"]


def tables(runs, tag):
    out = [f"## {tag}\n"]
    by = defaultdict(list)
    for r in runs:
        by[(r["scenario"], r["app"])].append(r)
    scen = [s for s in SCENARIO_ORDER if any(k[0] == s for k in by)] + sorted({k[0] for k in by} - set(SCENARIO_ORDER))
    out.append("### Memory (MB, all processes; median (min–max) over repetitions)\n")
    out.append("| Scenario | App | n | ok | After start | Peak | Steady | Fall-back | Trend MB/min |")
    out.append("|---|---|---|---|---|---|---|---|---|")
    for s in scen:
        for app in ("desktop", "native"):
            rs = by.get((s, app), [])
            if not rs:
                continue
            g = lambda k: stats([r.get(k) for r in rs])
            ok = sum(1 for r in rs if r["status"] == "ok")
            out.append(f"| {s} | {app} | {len(rs)} | {ok} | {fmt(g('after_start'))} | {fmt(g('peak'))} | {fmt(g('steady'))} | {fmt(g('fallback'))} | {fmt(g('trend_mb_per_min'), 1)} |")
    out.append("\n### Steady state by process (MB, median over repetitions)\n")
    out.append("| Scenario | App | main | WebContent | WebKit GPU | WebKit Networking | SafariPlatformSupport.Helper | other |")
    out.append("|---|---|---|---|---|---|---|---|")
    for s in scen:
        for app in ("desktop", "native"):
            rs = by.get((s, app), [])
            if not rs:
                continue
            cells = []
            for k in ("main", "WebContent", "WebKit GPU", "WebKit Networking", "SafariPlatformSupport.Helper", "other"):
                cells.append(fmt(stats([r.get("steady_by_kind", {}).get(k) for r in rs])))
            out.append(f"| {s} | {app} | " + " | ".join(cells) + " |")
    out.append("\n### CPU, GPU, energy during the activity; disk over the whole run (median (min–max))\n")
    out.append("*In front*: the part of the activity during which the client was the frontmost app. "
               "Behind another app, the native client draws at most every 33 ms, which lowers its CPU and GPU.\n")
    out.append("| Scenario | App | Activity s | In front % | CPU s | CPU % of a core | GPU % | Energy J | Disk read MB | Disk written MB | Data dir growth MB | WebKit dirs MB | Start-up CPU s |")
    out.append("|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for s in scen:
        for app in ("desktop", "native"):
            rs = by.get((s, app), [])
            if not rs:
                continue
            g = lambda k: stats([r.get(k) for r in rs])
            out.append(f"| {s} | {app} | {fmt(g('activity_s'))} | {fmt(g('front_pct'))} | {fmt(g('cpu_s_activity'), 1)} | {fmt(g('cpu_pct_activity'), 1)} | {fmt(g('gpu_pct_activity'), 2)} | {fmt(g('energy_j_activity'), 0)} | {fmt(g('disk_read_mb'), 1)} | {fmt(g('disk_written_mb'), 1)} | {fmt(g('data_growth_mb'), 2)} | {fmt(g('webkit_dirs_mb'), 2)} | {fmt(g('cpu_s_startup'), 2)} |")
    idle = [(app, by.get(("idle", app), [])) for app in ("desktop", "native")]
    if any(rs for _, rs in idle):
        out.append("\n### Idle (after the first minute of the 5-minute idle run)\n")
        out.append("| App | n | CPU % of a core | GPU % | CPU % in the first minute |")
        out.append("|---|---|---|---|---|")
        for app, rs in idle:
            g = lambda k: stats([r.get(k) for r in rs])
            out.append(f"| {app} | {len(rs)} | {fmt(g('idle_cpu_pct'), 2)} | {fmt(g('idle_gpu_pct'), 3)} | {fmt(g('idle_cpu_pct_first_min'), 2)} |")
    out.append("\n### Start-up (spawn → first frame with the list), every run of this series\n")
    out.append("| App | runs | median ms | p90 ms | min ms | max ms | client in front at its first frame |")
    out.append("|---|---|---|---|---|---|---|")
    for app in ("desktop", "native"):
        xs = [r["startup_ms"] for r in runs if r["app"] == app and "startup_ms" in r]
        front = [r["startup_in_front"] for r in runs if r["app"] == app and "startup_in_front" in r]
        if xs:
            out.append(f"| {app} | {len(xs)} | {statistics.median(xs):.0f} | {pct(xs, 0.9):.0f} | {min(xs):.0f} | {max(xs):.0f} | "
                       f"{sum(front)} of {len(front)} known |")
    out.append("\n### Latencies (ms): pooled over repetitions — median / p95 / max (n), and the range of per-run medians\n")
    out.append("Only events during which the client was the frontmost app (WindowServer's log); \"dropped\" counts "
               "the others, when another app was in front (`restore` and `show` bring the client to the front "
               "themselves and are all kept).\n")
    out.append("| Event | Scenario | App | median | p95 | max | n | dropped | per-run medians |")
    out.append("|---|---|---|---|---|---|---|---|---|")
    for s in scen:
        for key in LAT_KEYS:
            for app in ("desktop", "native"):
                rs = by.get((s, app), [])
                pooled = [x for r in rs for x in r.get("latency", {}).get(key, [])]
                if not pooled:
                    continue
                meds = [statistics.median(r["latency"][key]) for r in rs if r.get("latency", {}).get(key)]
                gone = sum(r.get("latency_dropped", {}).get(key, 0) for r in rs)
                out.append(f"| {key} | {s} | {app} | {statistics.median(pooled):.1f} | {pct(pooled, 0.95):.1f} | {max(pooled):.1f} | {len(pooled)} | {gone} | {min(meds):.1f}–{max(meds):.1f} |")
    sc = [(app, [x for r in by.get(("scroll:10", app), []) for x in r.get("scroll", [])]) for app in ("desktop", "native")]
    if any(x for _, x in sc):
        out.append("\n### Scrolling (2000 px/s for 10 s; frame-to-frame intervals)\n")
        out.append("Only scrolls during which the client was the frontmost app; \"dropped\" counts the others.\n")
        out.append("| App | runs | dropped | frames/s | p50 ms | p95 ms | p99 ms | max ms | > 2× median | > 50 ms |")
        out.append("|---|---|---|---|---|---|---|---|---|---|")
        for app, xs in sc:
            gone = sum(r.get("scroll_dropped", 0) for r in by.get(("scroll:10", app), []))
            if not xs:
                out.append(f"| {app} | 0 | {gone} | – | – | – | – | – | – | – |")
                continue
            g = lambda k: stats([x[k] for x in xs])
            fps = stats([x["frames"] / x["seconds"] for x in xs if x.get("seconds")])
            out.append(f"| {app} | {len(xs)} | {gone} | {fmt(fps)} | {fmt(g('p50'), 1)} | {fmt(g('p95'), 1)} | {fmt(g('p99'), 1)} | {fmt(g('max'), 1)} | {fmt(g('over2x'))} | {fmt(g('stalls50'))} |")
    rd = [(app, by.get(("read:1000", app), [])) for app in ("desktop", "native")]
    if any(rs for _, rs in rd):
        out.append("\n### Reading 100 / 500 / 1000 mails in a row: total memory (MB) over the 5 s before each mark\n")
        out.append("| App | after start | 100 read | 500 read | 1000 read | 2 min after the last | MB per 100 mails from the 200th: all | main process |")
        out.append("|---|---|---|---|---|---|---|---|")
        for app, rs in rd:
            g = lambda k: stats([r.get(k) for r in rs])
            out.append(f"| {app} | {fmt(g('after_start'))} | {fmt(g('mem_read-100'))} | {fmt(g('mem_read-500'))} | {fmt(g('mem_read-1000'))} | {fmt(g('fallback'))} | {fmt(g('read_slope_per_100'), 1)} | {fmt(g('read_slope_per_100_main'), 1)} |")
    long = [(s, app, by[(s, app)]) for s in scen for app in ("desktop", "native") if any("first5" in r for r in by.get((s, app), []))]
    if long:
        out.append("\n### Long runs: first and last five minutes of the activity, and the trend over its second half\n")
        out.append("| Scenario | App | n | All processes: first 5 min | last 5 min | trend MB/min | Main process: first 5 min | last 5 min | trend MB/min |")
        out.append("|---|---|---|---|---|---|---|---|---|")
        for s, app, rs in long:
            g = lambda k: stats([r.get(k) for r in rs])
            out.append(f"| {s} | {app} | {len(rs)} | {fmt(g('first5'))} | {fmt(g('last5'))} | {fmt(g('trend_second_half'), 2)} | {fmt(g('main_first5'))} | {fmt(g('main_last5'))} | {fmt(g('main_trend_second_half'), 2)} |")
    bg = [(app, by.get(("background", app), [])) for app in ("desktop", "native")]
    if any(rs for _, rs in bg):
        names = ["after start (3 s)", "minimised", "restored", "hidden, first 2 min", "hidden, after 2 min", "shown again"]
        out.append("\n### Minimised and closed to the background: memory (MB) and CPU (% of a core) per phase\n")
        out.append("| App | " + " | ".join(names) + " |")
        out.append("|---|" + "---|" * len(names))
        for app, rs in bg:
            cells = []
            for n in names:
                mb = stats([r.get("phases", {}).get(n, {}).get("mb") for r in rs])
                cpu = stats([r.get("phases", {}).get(n, {}).get("cpu_pct") for r in rs])
                cells.append(f"{fmt(mb)} MB, {fmt(cpu, 2)} %")
            out.append(f"| {app} | " + " | ".join(cells) + " |")
    lk = [r for r in runs if "leaks" in r]
    if lk:
        out.append("\n### `leaks` on the main process after the cool-down\n")
        out.append("| Scenario | App | rep | Leaked blocks | Leaked bytes |")
        out.append("|---|---|---|---|---|")
        for r in lk:
            l = r["leaks"]
            out.append(f"| {r['scenario']} | {r['app']} | {r['rep']} | {l.get('count', l.get('error', '?'))} | {l.get('bytes', '–')} |")
    out.append(targets(by))
    out.append(reductions(by, scen))
    out.append("\n### Machine state per run (1-min load average before → after; build processes seen)\n")
    out.append("| Scenario | App | rep | status | locked | load | builds | during the run: load max, compilers' CPU max (%), test lane |")
    out.append("|---|---|---|---|---|---|---|---|")
    for s in scen:
        for app in ("desktop", "native"):
            for r in sorted(by.get((s, app), []), key=lambda r: r["rep"]):
                out.append(f"| {s} | {app} | {r['rep']} | {r['status']} | {'yes' if r['locked'] else 'no'} | {r['load_before']:.1f} → {r['load_after']:.1f} | {r['builds_before']} → {r['builds_after']} | {r.get('during_text', '–')} |")
    return "\n".join(out) + "\n"


def reductions(by, scen) -> str:
    """How much less memory the native client used than the desktop app, per scenario (medians)."""
    rows = []
    for sc in scen:
        n, d = by.get((sc, "native"), []), by.get((sc, "desktop"), [])
        if not n or not d:
            continue
        cells = []
        for key in ("peak", "steady", "fallback"):
            nm, dm = median([r.get(key) for r in n]), median([r.get(key) for r in d])
            cells.append(f"{nm:.0f} vs {dm:.0f}: {100 * (1 - nm / dm):.0f} %" if nm and dm else "–")
        rows.append(f"| {sc} | " + " | ".join(cells) + " |")
    if not rows:
        return ""
    head = ["\n### Native vs desktop memory, per scenario (MB, native vs desktop medians: how much lower the native client is)\n",
            "| Scenario | Peak | Steady | Fall-back |", "|---|---|---|---|"]
    return "\n".join(head + rows) + "\n"


def targets(by) -> str:
    """The native client against the targets, and old against new, from this series' runs."""
    rows = []

    def get(scenario, app, key):
        return stats([r.get(key) for r in by.get((scenario, app), [])])

    def line(what, target, scenario, key, lo, hi, how):
        n, d = get(scenario, "native", key), get(scenario, "desktop", key)
        if not n:
            return
        verdict = "within" if lo <= n["median"] <= hi else ("below" if n["median"] < lo else "above")
        ratio = f"{100 * (1 - n['median'] / d['median']):.0f} % lower" if d and d["median"] else "–"
        rows.append(f"| {what} | {target} | {how} | {fmt(n)} | {verdict} | {fmt(d)} | {ratio} |")

    line("idle after cold start", "40–70 MB", "idle", "after_start", 40, 70, "idle: the 3 s after the first list frame (start-up drawing included)")
    line("idle after cold start", "40–70 MB", "idle", "idle_settled", 40, 70, "idle: 10–60 s after the first list frame")
    line("idle after cold start", "40–70 MB", "idle", "steady", 40, 70, "idle: the last minute of 5")
    line("browsing the list", "50–90 MB", "scroll:10", "steady", 50, 90, "scroll: the last 20 % of 10 s of scrolling")
    line("browsing the list", "50–90 MB", "scroll:10", "fallback", 50, 90, "scroll: 30 s after it stopped")
    line("reading normal mail", "60–100 MB", "read:1000", "mem_read-100", 60, 100, "read: the 5 s before the 100th mail")
    line("reading complex HTML", "90–150 MB", "complex:20", "steady", 90, 150, "complex: the last 20 % of the activity")
    line("reading complex HTML", "90–150 MB", "complex:20", "fallback", 90, 150, "complex: 90 s after the last")
    line("steady state after continuous reading", "70–120 MB", "read:1000", "steady", 70, 120, "read: the last 20 % of 1000 mails")
    line("steady state after continuous reading", "70–120 MB", "read:1000", "fallback", 70, 120, "read: 2 min after the last mail")
    n, d = get("idle", "native", "idle_cpu_pct"), get("idle", "desktop", "idle_cpu_pct")
    if n:
        rows.append(f"| idle CPU | < 0.5 % | idle: minutes 1–5 (or 1–3), % of one core | {fmt(n, 3)} | {'within' if n['median'] < 0.5 else 'above'} | {fmt(d, 3)} | – |")
    if not rows:
        return ""
    head = ["\n### The native client against the targets (memory: all its processes; MB)\n",
            "| Target | Range | Measured as | Native | | Desktop | Native vs desktop |",
            "|---|---|---|---|---|---|---|"]
    return "\n".join(head + rows) + "\n"


# ---------------------------------------------------------------------------- charts

NEW, OLD = "#257de0", "#f47230"  # native (new), desktop (old)
INK, INK2, GRID = "#191919", "#666666", "#e6e6e6"
KIND_COLORS = {"main": "#257de0", "WebContent": "#f47230", "WebKit GPU": "#00b894", "WebKit Networking": "#f2a600", "SafariPlatformSupport.Helper": "#ee7fac", "other": "#008a17"}


CATEGORY_GROUPS = {  # footprint's categories, grouped; colours in the palette's fixed order
    "malloc heap": "#257de0",
    "WebKit heap": "#f47230",
    "GPU and window surfaces": "#00b894",
    "JavaScript": "#f2a600",
    "code, data, page tables": "#ee7fac",
    "other": "#008a17",
}


def category_group(name: str) -> str:
    if name.startswith("WebKit Malloc") or name.startswith("WebKit "):
        return "WebKit heap"
    if name.startswith("Malloc") or name.startswith("SQLite"):
        return "malloc heap"
    if "graphics" in name or name.startswith(("IOSurface", "IOAccelerator", "IOKit", "CoreAnimation", "CG ")):
        return "GPU and window surfaces"
    if name.startswith(("JS ", "JavaScript", "WebAssembly", "Gigacage")):
        return "JavaScript"
    if name.startswith(("__", "page table", "dyld", "unused dyld", "Kernel")):
        return "code, data, page tables"
    return "other"


def style(ax, title, xlabel, ylabel):
    ax.set_title(title, loc="left", fontsize=12, color=INK, pad=10)
    ax.set_xlabel(xlabel, color=INK2, fontsize=10)
    ax.set_ylabel(ylabel, color=INK2, fontsize=10)
    ax.grid(axis="y", color=GRID, linewidth=0.8)
    ax.set_axisbelow(True)
    for side in ("top", "right"):
        ax.spines[side].set_visible(False)
    for side in ("left", "bottom"):
        ax.spines[side].set_color("#bbbbbb")
    ax.tick_params(colors=INK2, labelsize=9)


def series(d: Path, app: str):
    ticks = load_samples(d / "samples.csv", app)
    events = parse_events(d / "stderr.log")
    start = next((e[0] for e in events if e[1] == "scenario-start"), None)
    done = next((e[0] for e in events if e[1] == "done"), None)
    if start is None:
        return None
    return [((t - start) / 1000, total(p)) for t, p in ticks], (done - start) / 1000 if done else None, events, start


def charts(root: Path, tag: str, out: Path, runs):
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    out.mkdir(parents=True, exist_ok=True)
    plt.rcParams.update({"font.family": ["Helvetica", "Arial", "DejaVu Sans"], "figure.dpi": 110})
    base = root / tag
    scen_dirs = defaultdict(dict)
    for app in ("desktop", "native"):
        for d in sorted((base / app).glob("*")) if (base / app).exists() else []:
            # Finished runs only (run.py writes meta.json last).
            reps = sorted(r for r in d.glob("rep*") if (r / "meta.json").exists())
            if reps:
                scen_dirs[d.name][app] = reps
    made = []
    for scen, apps in scen_dirs.items():
        fig, ax = plt.subplots(figsize=(8, 4.2))
        style(ax, f"Memory over time — {scen}", "seconds since the scenario started", "MB (all processes)")
        ends = []
        for app, color, label in (("desktop", OLD, "desktop (Tauri + WebKit)"), ("native", NEW, "native (GPUI)")):
            for i, d in enumerate(apps.get(app, [])):
                s = series(d, app)
                if not s:
                    continue
                pts, done, _, _ = s
                ax.plot([x for x, _ in pts], [y for _, y in pts], color=color, linewidth=1.6 if i == 0 else 1.0,
                        alpha=1.0 if i == 0 else 0.45, label=label if i == 0 else None)
                if done:
                    ends.append(done)
        if ends:
            ax.axvline(statistics.median(ends), color=INK2, linestyle=(0, (4, 3)), linewidth=1)
            ax.text(statistics.median(ends), ax.get_ylim()[1] * 0.97, " activity ends (median)", color=INK2, fontsize=8, va="top")
        ax.set_ylim(bottom=0)
        ax.legend(frameon=False, fontsize=9, loc="upper left")
        fig.tight_layout()
        name = f"memory-{scen}.png"
        fig.savefig(out / name, facecolor="white")
        plt.close(fig)
        made.append(name)

    # Reading: memory against mails read.
    if "read-1000" in scen_dirs:
        fig, ax = plt.subplots(figsize=(8, 4.2))
        style(ax, "Memory while reading 1000 mails in a row", "mails read", "MB (all processes)")
        for app, color, label in (("desktop", OLD, "desktop"), ("native", NEW, "native")):
            for i, d in enumerate(scen_dirs["read-1000"].get(app, [])):
                s = series(d, app)
                if not s:
                    continue
                pts, _, events, start = s
                opens = [(e[0] - start) / 1000 for e in events if e[1] == "open"]
                xs, ys = [], []
                for n, t in enumerate(opens, 1):
                    near = [y for x, y in pts if abs(x - t) <= 0.6]
                    if near:
                        xs.append(n)
                        ys.append(statistics.median(near))
                ax.plot(xs, ys, color=color, linewidth=1.6 if i == 0 else 1.0, alpha=1.0 if i == 0 else 0.45, label=label if i == 0 else None)
        ax.set_ylim(bottom=0)
        ax.legend(frameon=False, fontsize=9, loc="upper left")
        fig.tight_layout()
        fig.savefig(out / "read-memory-vs-mails.png", facecolor="white")
        plt.close(fig)
        made.append("read-memory-vs-mails.png")

    # Steady memory per scenario, by process kind, old and new side by side.
    by = defaultdict(list)
    for r in runs:
        by[(r["scenario"], r["app"])].append(r)
    scen = [s for s in SCENARIO_ORDER if (s, "native") in by or (s, "desktop") in by]
    if scen:
        fig, ax = plt.subplots(figsize=(11.5, 4.8))
        style(ax, "Steady-state memory by process (median of repetitions)", "", "MB")
        kinds = ["main", "WebContent", "WebKit GPU", "WebKit Networking", "SafariPlatformSupport.Helper", "other"]
        width = 0.38
        used = set()
        for i, s in enumerate(scen):
            for j, app in enumerate(("desktop", "native")):
                rs = by.get((s, app), [])
                if not rs:
                    continue
                bottom = 0
                x = i + (j - 0.5) * (width + 0.04)
                for k in kinds:
                    v = median([r.get("steady_by_kind", {}).get(k) for r in rs]) or 0
                    if v <= 0.05:
                        continue
                    ax.bar(x, v, width, bottom=bottom, color=KIND_COLORS[k], edgecolor="white", linewidth=1, label=k if k not in used else None)
                    used.add(k)
                    bottom += v
                ax.text(x, bottom + 4, "D" if app == "desktop" else "N", ha="center", fontsize=7, color=INK2)
        ax.set_xticks(range(len(scen)))
        ax.set_xticklabels(scen, rotation=20, ha="right", fontsize=8)
        ax.legend(frameon=False, fontsize=8, loc="upper left", bbox_to_anchor=(1.01, 1.0))
        ax.text(1.0, -0.28, "D = desktop (Tauri + WebKit), N = native (GPUI)", transform=ax.transAxes, ha="right", fontsize=8, color=INK2)
        fig.tight_layout()
        fig.savefig(out / "steady-by-process.png", facecolor="white")
        plt.close(fig)
        made.append("steady-by-process.png")

    # Open latency while reading: cumulative distribution.
    lat = {app: sorted(x for r in by.get(("read:1000", app), []) for x in r.get("latency", {}).get("open-read", [])) for app in ("desktop", "native")}
    if any(lat.values()):
        fig, ax = plt.subplots(figsize=(8, 4.2))
        style(ax, "Mail-open latency while reading (J → frame that shows the body)", "ms", "share of opens")
        for app, color in (("desktop", OLD), ("native", NEW)):
            xs = lat[app]
            if xs:
                ax.plot(xs, [(i + 1) / len(xs) for i in range(len(xs))], color=color, linewidth=1.8, label=f"{app} (n={len(xs)})")
        ax.set_xscale("log")
        ax.legend(frameon=False, fontsize=9, loc="lower right")
        fig.tight_layout()
        fig.savefig(out / "open-latency-cdf.png", facecolor="white")
        plt.close(fig)
        made.append("open-latency-cdf.png")

    # Start-up times, every run.
    st = {app: [r["startup_ms"] for r in runs if r["app"] == app and "startup_ms" in r] for app in ("desktop", "native")}
    if any(st.values()):
        fig, ax = plt.subplots(figsize=(8, 2.8))
        style(ax, "Start-up: spawn → first frame with the mail list (every run)", "ms", "")
        for y, (app, color) in enumerate((("native", NEW), ("desktop", OLD))):
            xs = st[app]
            ax.scatter(xs, [y + (i % 7 - 3) * 0.03 for i in range(len(xs))], s=18, color=color, edgecolor="white", linewidth=0.6, zorder=3)
            if xs:
                ax.text(statistics.median(xs), y + 0.28, f"median {statistics.median(xs):.0f} ms", color=INK, fontsize=8, ha="center")
        ax.set_yticks([0, 1])
        ax.set_yticklabels(["native", "desktop"])
        ax.set_ylim(-0.5, 1.6)
        ax.grid(axis="x", color=GRID, linewidth=0.8)
        fig.tight_layout()
        fig.savefig(out / "startup.png", facecolor="white")
        plt.close(fig)
        made.append("startup.png")

    # What the memory is, by footprint category, when the activity ends and after the cool-down.
    picks = [sc for sc in ("idle", "read:1000", "complex:20", "images", "compose:20", "stability:30") if (sc, "native") in by]
    if picks:
        fig, ax = plt.subplots(figsize=(11.5, 4.8))
        style(ax, "Memory by kind at the end of the activity (A) and after the cool-down (C), median of repetitions", "", "MB (all processes)")
        x, labels, used = 0, [], set()
        for sc in picks:
            for app in ("desktop", "native"):
                rs = by.get((sc, app), [])
                for which, tag in (("footprint-end-activity", "A"), ("footprint-end", "C")):
                    if sc == "idle" and which == "footprint-end":
                        continue
                    groups = defaultdict(list)
                    for r in rs:
                        g = defaultdict(float)
                        for name, c in r.get(which, {}).get("categories", {}).items():
                            g[category_group(name)] += c["dirty_mb"]
                        for k in CATEGORY_GROUPS:
                            groups[k].append(g.get(k, 0.0))
                    bottom = 0
                    for k in CATEGORY_GROUPS:
                        v = median(groups[k]) or 0
                        if v <= 0.05:
                            continue
                        ax.bar(x, v, 0.8, bottom=bottom, color=CATEGORY_GROUPS[k], edgecolor="white", linewidth=1, label=k if k not in used else None)
                        used.add(k)
                        bottom += v
                    ax.text(x, bottom + 5, ("D" if app == "desktop" else "N") + tag, ha="center", fontsize=7, color=INK2)
                    x += 1
            labels.append((x, sc))
            x += 0.8
        prev = 0
        ticks = []
        for end, sc in labels:
            ticks.append(((prev + end - 1) / 2, sc))
            prev = end + 0.8
        ax.set_xticks([t for t, _ in ticks])
        ax.set_xticklabels([sc for _, sc in ticks], fontsize=8)
        ax.legend(frameon=False, fontsize=8, loc="upper left", bbox_to_anchor=(1.01, 1.0))
        ax.text(1.0, -0.16, "D = desktop, N = native; A = end of activity, C = end of cool-down. Dirty + swapped memory; reclaimable (purgeable) memory is not counted.",
                transform=ax.transAxes, ha="right", fontsize=8, color=INK2)
        fig.tight_layout()
        fig.savefig(out / "memory-by-kind.png", facecolor="white")
        plt.close(fig)
        made.append("memory-by-kind.png")
    return made


def main():
    root = Path(sys.argv[1])
    chart_dir = Path(sys.argv[2])
    everything = []
    text = ["# Benchmark tables (generated by analyze.py)\n"]
    for tagdir in sorted(p for p in root.iterdir() if p.is_dir()):
        runs = []
        for meta in sorted(tagdir.glob("*/*/rep*/meta.json")):
            if not (meta.parent / "frontmost.json").exists():
                try:  # runs from before run.py recorded it: WindowServer's log still has it for days
                    frontmost.record(meta.parent)
                except Exception as e:
                    print(f"frontmost: {meta.parent}: {e}", file=sys.stderr)
            try:
                runs.append(run_metrics(meta.parent, tagdir.name))
            except Exception as e:  # a broken run is reported, not hidden
                runs.append({"tag": tagdir.name, "dir": str(meta.parent), "status": f"analysis failed: {e}", "app": "?", "scenario": "?", "rep": 0,
                             "locked": False, "load_before": 0, "load_after": 0, "builds_before": None, "builds_after": None})
        if not runs:
            continue
        everything += runs
        text.append(tables([r for r in runs if r["app"] != "?"], tagdir.name))
        bad = [r for r in runs if r["status"] != "ok"]
        if bad:
            text.append("Runs not ok: " + ", ".join(f"{r['app']} {r['scenario']} rep{r['rep']} ({r['status']})" for r in bad) + "\n")
        made = charts(root, tagdir.name, chart_dir / tagdir.name, [r for r in runs if r["app"] != "?"])
        text.append("Charts: " + ", ".join(made) + "\n")
    (root / "summary.json").write_text(json.dumps(everything, indent=1, default=str))
    (root / "tables.md").write_text("\n".join(text))
    chart_dir.mkdir(parents=True, exist_ok=True)
    (chart_dir / "tables.md").write_text("\n".join(text))
    print(chart_dir / "tables.md")


if __name__ == "__main__":
    main()
