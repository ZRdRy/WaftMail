#!/usr/bin/env python3
"""Turns run.py's raw files into numbers, tables and charts.

  analyze.py <results dir> <chart dir>

<results dir> holds one subdirectory per series of runs (e.g. `unlocked`, `locked`, `quiet`),
each <app>/<scenario>/rep<N>/ as run.py writes them. Writes <results dir>/summary.json (every
run's numbers), <results dir>/tables.md (median and range per scenario, old vs new) and PNG
charts into <chart dir>.

Definitions (all from the sampler's per-process phys_footprint, summed over every process the
app is responsible for at each sample):
- startup: the driver's `first-list-frame` time minus the launcher's spawn time.
- after start: median total in the 3 s between the first list frame and the scenario start.
- peak: highest total sample of the run.
- steady: median total over the last 20 % (at least 10 s) of the activity.
- fall-back: median total over the last 30 s of the cool-down.
- trend: least-squares slope of the total over the activity, MB per minute.
- CPU / GPU / disk / energy: the sum over processes of each counter's growth in the window.
"""
import csv
import json
import math
import re
import statistics
import sys
from collections import defaultdict
from pathlib import Path

MB = 1024 * 1024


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
        return "AutoFill helper"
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
        r["activity_s"] = span / 1000
    if meta["scenario"] != "idle":
        cool = [v for t, v in totals if t >= t_end - 30000 and t > t_done]
        r["fallback"] = median(cool)
    else:
        r["fallback"] = None
    # Per-process kind at the steady window.
    kinds = defaultdict(list)
    tail = [(t, p) for t, p in ticks if t_start <= t <= t_done]
    tail = tail[int(len(tail) * 0.8):] if tail else []
    for t, procs in tail:
        per = defaultdict(float)
        for p in procs.values():
            per[p["kind"]] += p["fp"] / MB
        for k in ("main", "WebContent", "WebKit GPU", "WebKit Networking", "AutoFill helper", "other"):
            kinds[k].append(per.get(k, 0.0))
    r["steady_by_kind"] = {k: median(v) for k, v in kinds.items()}
    r["processes"] = sorted({p["name"] for _, procs in ticks for p in procs.values()})
    r["max_processes"] = max(len(p) for _, p in ticks)
    # Marks (read-100 …): median total over the 5 s before each.
    for t, name, f in ev("mark"):
        label = f.get("label", "")
        if label.startswith("read-"):
            r[f"mem_{label}"] = median([v for tt, v in totals if t - 5000 <= tt <= t])
    # CPU, GPU, disk, energy.
    act_s = max(0.001, (t_done - t_start) / 1000)
    r["cpu_s_activity"] = counter_delta(ticks, "cpu", t_start, t_done) / 1e9
    r["cpu_pct_activity"] = 100 * r["cpu_s_activity"] / act_s
    r["gpu_ms_activity"] = counter_delta(ticks, "gpu", t_start, t_done) / 1e6
    r["gpu_pct_activity"] = 100 * r["gpu_ms_activity"] / 1000 / act_s
    r["energy_j_activity"] = counter_delta(ticks, "nj", t_start, t_done) / 1e9
    r["cpu_s_startup"] = (counter_at(ticks, "cpu", t_first + 3000) or 0) / 1e9
    r["disk_read_mb"] = counter_delta(ticks, "dr", 0, float("inf")) / MB
    r["disk_written_mb"] = counter_delta(ticks, "dw", 0, float("inf")) / MB
    if meta["scenario"] == "idle":
        # Idle CPU after the first minute (start-up work done).
        a, b = t_first + 60000, t_end
        r["idle_cpu_pct"] = 100 * counter_delta(ticks, "cpu", a, b) / 1e9 / max(0.001, (b - a) / 1000)
        r["idle_gpu_pct"] = 100 * counter_delta(ticks, "gpu", a, b) / 1e9 / max(0.001, (b - a) / 1000)
        r["idle_cpu_pct_first_min"] = 100 * counter_delta(ticks, "cpu", t_first, t_first + 60000) / 1e9 / 60
    if meta["scenario"] != "idle":
        cool_a = t_done + 5000
        if t_end - cool_a > 20000:
            r["cooldown_cpu_pct"] = 100 * counter_delta(ticks, "cpu", cool_a, t_end) / 1e9 / ((t_end - cool_a) / 1000)
    r["data_growth_mb"] = (meta.get("data_bytes_after", 0) - meta.get("data_bytes_before", 0)) / MB
    if "webkit_bytes_after" in meta:
        r["webkit_dirs_mb"] = sum(meta["webkit_bytes_after"].values()) / MB
    # Latencies.
    lat = defaultdict(list)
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
            lat[key].append(ms)
    r["latency"] = dict(lat)
    sc = ev("scroll")
    if sc:
        r["scroll"] = [{k: float(v) for k, v in f.items()} for _, _, f in sc]
    # Footprint tool, end of activity and end of cool-down: total and top categories.
    for which in ("footprint-end-activity", "footprint-end"):
        p = d / f"{which}.json"
        if p.exists():
            try:
                fp = json.loads(p.read_text())
            except json.JSONDecodeError:
                continue
            cats = defaultdict(lambda: [0, 0])
            for proc in fp.get("processes", []):
                for name, c in proc.get("categories", {}).items():
                    cats[name][0] += c.get("dirty", 0) + c.get("swapped", 0)
                    cats[name][1] += c.get("reclaimable", 0)
            r[which] = {
                "total_mb": fp.get("total footprint", 0) / MB,
                "processes": {f"{p['name']}[{p['pid']}]": p["footprint"] / MB for p in fp.get("processes", [])},
                "categories": {k: {"dirty_mb": v[0] / MB, "reclaimable_mb": v[1] / MB} for k, v in sorted(cats.items(), key=lambda kv: -kv[1][0])[:14]},
            }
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
    out.append("| Scenario | App | main | WebContent | WebKit GPU | WebKit Networking | AutoFill helper | other |")
    out.append("|---|---|---|---|---|---|---|---|")
    for s in scen:
        for app in ("desktop", "native"):
            rs = by.get((s, app), [])
            if not rs:
                continue
            cells = []
            for k in ("main", "WebContent", "WebKit GPU", "WebKit Networking", "AutoFill helper", "other"):
                cells.append(fmt(stats([r.get("steady_by_kind", {}).get(k) for r in rs])))
            out.append(f"| {s} | {app} | " + " | ".join(cells) + " |")
    out.append("\n### CPU, GPU, disk, energy during the activity (median (min–max))\n")
    out.append("| Scenario | App | Activity s | CPU s | CPU % of a core | GPU % | Energy J | Disk read MB | Disk written MB | Data dir growth MB | Start-up CPU s |")
    out.append("|---|---|---|---|---|---|---|---|---|---|---|")
    for s in scen:
        for app in ("desktop", "native"):
            rs = by.get((s, app), [])
            if not rs:
                continue
            g = lambda k: stats([r.get(k) for r in rs])
            out.append(f"| {s} | {app} | {fmt(g('activity_s'))} | {fmt(g('cpu_s_activity'), 1)} | {fmt(g('cpu_pct_activity'), 1)} | {fmt(g('gpu_pct_activity'), 2)} | {fmt(g('energy_j_activity'), 0)} | {fmt(g('disk_read_mb'), 1)} | {fmt(g('disk_written_mb'), 1)} | {fmt(g('data_growth_mb'), 2)} | {fmt(g('cpu_s_startup'), 2)} |")
    idle = [(app, by.get(("idle", app), [])) for app in ("desktop", "native")]
    if any(rs for _, rs in idle):
        out.append("\n### Idle (after the first minute of the 5-minute idle run)\n")
        out.append("| App | n | CPU % of a core | GPU % | CPU % in the first minute |")
        out.append("|---|---|---|---|---|")
        for app, rs in idle:
            g = lambda k: stats([r.get(k) for r in rs])
            out.append(f"| {app} | {len(rs)} | {fmt(g('idle_cpu_pct'), 2)} | {fmt(g('idle_gpu_pct'), 3)} | {fmt(g('idle_cpu_pct_first_min'), 2)} |")
    out.append("\n### Start-up (spawn → first frame with the list), every run of this series\n")
    out.append("| App | runs | median ms | p90 ms | min ms | max ms |")
    out.append("|---|---|---|---|---|---|")
    for app in ("desktop", "native"):
        xs = [r["startup_ms"] for r in runs if r["app"] == app and "startup_ms" in r]
        if xs:
            out.append(f"| {app} | {len(xs)} | {statistics.median(xs):.0f} | {pct(xs, 0.9):.0f} | {min(xs):.0f} | {max(xs):.0f} |")
    out.append("\n### Latencies (ms): pooled over repetitions — median / p95 / max (n), and the range of per-run medians\n")
    out.append("| Event | Scenario | App | median | p95 | max | n | per-run medians |")
    out.append("|---|---|---|---|---|---|---|---|")
    for s in scen:
        for key in LAT_KEYS:
            for app in ("desktop", "native"):
                rs = by.get((s, app), [])
                pooled = [x for r in rs for x in r.get("latency", {}).get(key, [])]
                if not pooled:
                    continue
                meds = [statistics.median(r["latency"][key]) for r in rs if r.get("latency", {}).get(key)]
                out.append(f"| {key} | {s} | {app} | {statistics.median(pooled):.1f} | {pct(pooled, 0.95):.1f} | {max(pooled):.1f} | {len(pooled)} | {min(meds):.1f}–{max(meds):.1f} |")
    sc = [(app, [x for r in by.get(("scroll:10", app), []) for x in r.get("scroll", [])]) for app in ("desktop", "native")]
    if any(x for _, x in sc):
        out.append("\n### Scrolling (2000 px/s for 10 s; frame-to-frame intervals)\n")
        out.append("| App | runs | frames/s | p50 ms | p95 ms | p99 ms | max ms | > 2× median | > 50 ms |")
        out.append("|---|---|---|---|---|---|---|---|---|")
        for app, xs in sc:
            if not xs:
                continue
            g = lambda k: stats([x[k] for x in xs])
            fps = stats([x["frames"] / x["seconds"] for x in xs if x.get("seconds")])
            out.append(f"| {app} | {len(xs)} | {fmt(fps)} | {fmt(g('p50'), 1)} | {fmt(g('p95'), 1)} | {fmt(g('p99'), 1)} | {fmt(g('max'), 1)} | {fmt(g('over2x'))} | {fmt(g('stalls50'))} |")
    rd = [(app, by.get(("read:1000", app), [])) for app in ("desktop", "native")]
    if any(rs for _, rs in rd):
        out.append("\n### Reading 100 / 500 / 1000 mails in a row: total memory (MB) over the 5 s before each mark\n")
        out.append("| App | after start | 100 read | 500 read | 1000 read | 2 min after the last |")
        out.append("|---|---|---|---|---|---|")
        for app, rs in rd:
            g = lambda k: stats([r.get(k) for r in rs])
            out.append(f"| {app} | {fmt(g('after_start'))} | {fmt(g('mem_read-100'))} | {fmt(g('mem_read-500'))} | {fmt(g('mem_read-1000'))} | {fmt(g('fallback'))} |")
    out.append("\n### Machine state per run (1-min load average before → after; build processes seen)\n")
    out.append("| Scenario | App | rep | status | locked | load | builds |")
    out.append("|---|---|---|---|---|---|---|")
    for s in scen:
        for app in ("desktop", "native"):
            for r in sorted(by.get((s, app), []), key=lambda r: r["rep"]):
                out.append(f"| {s} | {app} | {r['rep']} | {r['status']} | {'yes' if r['locked'] else 'no'} | {r['load_before']:.1f} → {r['load_after']:.1f} | {r['builds_before']} → {r['builds_after']} |")
    return "\n".join(out) + "\n"


# ---------------------------------------------------------------------------- charts

NEW, OLD = "#257de0", "#f47230"  # native (new), desktop (old)
INK, INK2, GRID = "#191919", "#666666", "#e6e6e6"
KIND_COLORS = {"main": "#257de0", "WebContent": "#f47230", "WebKit GPU": "#00b894", "WebKit Networking": "#f2a600", "AutoFill helper": "#ee7fac", "other": "#008a17"}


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
            scen_dirs[d.name][app] = sorted(d.glob("rep*"))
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
        kinds = ["main", "WebContent", "WebKit GPU", "WebKit Networking", "AutoFill helper", "other"]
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
    return made


def main():
    root = Path(sys.argv[1])
    chart_dir = Path(sys.argv[2])
    everything = []
    text = ["# Benchmark tables (generated by analyze.py)\n"]
    for tagdir in sorted(p for p in root.iterdir() if p.is_dir()):
        runs = []
        for meta in sorted(tagdir.glob("*/*/rep*/meta.json")):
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
    print(root / "tables.md")


if __name__ == "__main__":
    main()
