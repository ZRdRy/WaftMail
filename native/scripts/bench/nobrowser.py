#!/usr/bin/env python3
"""Checks that the native client never brings up a web engine, with the desktop app as the
positive control (README.md, "No-browser check").

  nobrowser.py static              crates, linked libraries, symbols and strings of the binary
  nobrowser.py processes           every process each client was responsible for, in every run
                                   under <work>/results (the sampler's lists)
  nobrowser.py runtime             runs each client through `stability:3` and `background`, and the
                                   smallest AppKit app as a control; lists each one's processes, their
                                   web-engine heaps and libraries, its XPC services and its load trace
  nobrowser.py all

Writes <work>/nobrowser/report.md and the raw lists beside it. <work> is $WAFT_BENCH_WORK
(default $TMPDIR/waft-bench), as for bench.py.
"""
import csv
import json
import os
import re
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent.parent
WORK = Path(os.environ.get("WAFT_BENCH_WORK", Path(os.environ.get("TMPDIR", "/tmp")) / "waft-bench")).resolve()
OUT = WORK / "nobrowser"
BIN = WORK / "bin" / "waftmail-native"
DESKTOP_BIN = WORK / "desktop" / "target" / "release" / "WaftBench"

CRATES = re.compile(r"^(tauri|wry|tao|webkit2gtk|webview2|webview2-com|cef|cef-.*|chromium.*|javascriptcore.*|objc2-web-kit|webkit.*|.*webview.*)$")
LIBS = re.compile(r"WebKit|WebCore|JavaScriptCore|WebView|Chromium|libcef|Electron", re.I)
SYMBOLS = re.compile(r"WKWebView|WebView|WKWebsite|WKUserContent|JSContext|JSValue|JSGlobalContext|_JS[A-Z]\w+|cef_", re.I)
STRINGS = re.compile(r"WKWebView|WebView|JavaScriptCore|WebKit\.framework|com\.apple\.WebKit|JSContext|libcef|Chromium Embedded|WebView2")
BROWSER_PROCESSES = re.compile(r"WebKit|WebContent|Networking|WebProcess|GPUProcess|Chrom|cef|Helper \(Renderer\)|Electron", re.I)


def sh(cmd, **kw):
    return subprocess.run([str(c) for c in cmd], capture_output=True, text=True, **kw)


def static(lines: list) -> bool:
    ok = True
    lines.append("## Static\n")
    for pkg in ("waftmail-native", "waftmail-core"):
        tree = sh(["cargo", "tree", "--locked", "--offline", "-p", pkg, "-e", "normal,build", "--prefix", "none",
                   "--target", "aarch64-apple-darwin"], cwd=NATIVE)
        crates = sorted({l.split()[0] for l in tree.stdout.splitlines() if l.strip()})
        (OUT / f"tree-{pkg}.txt").write_text("\n".join(crates) + "\n")
        bad = [c for c in crates if CRATES.match(c)]
        web = [c for c in crates if "web" in c.lower() and c not in bad]
        ok &= tree.returncode == 0 and not bad and bool(crates)
        lines.append(f"- `cargo tree -p {pkg}` (normal and build dependencies, aarch64-apple-darwin): {len(crates)} distinct crate names; "
                     f"browser crates: {', '.join(bad) or 'none'}" + (f"; error: {tree.stderr.strip()[:200]}" if tree.returncode else "")
                     + (f". Crates with \"web\" in the name, none of them an engine: {', '.join(web)}" if web else ""))
    libs = sh(["otool", "-L", BIN]).stdout.splitlines()[1:]
    (OUT / "otool-L.txt").write_text("\n".join(libs) + "\n")
    bad = [l.strip().split(" (")[0] for l in libs if LIBS.search(l)]
    ok &= not bad
    lines.append(f"- `otool -L` of the binary: {len(libs)} libraries, none of them WebKit, WebCore or JavaScriptCore"
                 if not bad else f"- `otool -L`: links {', '.join(bad)}")
    undefined = sh(["nm", "-u", BIN]).stdout.splitlines()
    (OUT / "nm-u.txt").write_text("\n".join(undefined) + "\n")
    classes = sorted(l.split("_OBJC_CLASS_$_", 1)[1] for l in undefined if "_OBJC_CLASS_$_" in l)
    bad = [s for s in undefined if SYMBOLS.search(s)]
    ok &= not bad
    lines.append(f"- `nm -u`: {len(undefined)} imported symbols; web-engine symbols: {', '.join(bad[:10]) or 'none'}. "
                 f"Objective-C classes it uses: {', '.join(classes)}")
    found = sorted({m for l in sh(["strings", "-a", BIN]).stdout.splitlines() for m in STRINGS.findall(l)})
    ok &= not found
    lines.append(f"- `strings`: names of web-engine classes or frameworks (which a class looked up by name at run "
                 f"time would need): {', '.join(found) or 'none'}")
    lines.append("")
    return ok


def processes(lines: list) -> bool:
    ok = True
    lines.append("## Processes each client was responsible for, over every benchmark run\n")
    lines.append("From the sampler's list (the client's own pid, every process whose responsible pid is the "
                 "client, and its children), every 0.5–1 s for the whole of each run.\n")
    seen = defaultdict(lambda: defaultdict(set))  # app -> process name -> scenarios
    runs = defaultdict(int)
    for samples in sorted((WORK / "results").glob("*/*/*/rep*/samples.csv")):
        app, scenario = samples.parts[-4], samples.parts[-3]
        runs[app] += 1
        with open(samples) as f:
            for row in csv.DictReader(f):
                seen[app][row["name"]].add(scenario)
    lines.append("| Client | Runs | Process | Seen in scenarios | Web engine? |")
    lines.append("|---|---|---|---|---|")
    for app in ("native", "desktop"):
        for name, scen in sorted(seen[app].items()):
            browser = bool(BROWSER_PROCESSES.search(name))
            if app == "native" and browser:
                ok = False
            lines.append(f"| {app} | {runs[app]} | {name} | {len(scen)}: {', '.join(sorted(scen))} | {'yes' if browser else 'no'} |")
    lines.append("")
    (OUT / "processes.json").write_text(json.dumps({a: {n: sorted(s) for n, s in p.items()} for a, p in seen.items()}, indent=1))
    return ok


ENGINE_REGIONS = re.compile(r"^((?:WebKit Malloc|JS VM|JS JIT|JS Gigacage|JavaScriptCore|WebAssembly)[^\[\n]*?)\s{2,}", re.M)
WEBKIT_LIB = "/System/Library/Frameworks/WebKit.framework/Versions/A/WebKit"


def vm_of(pid: int):
    """(libraries in use, web-engine heap region types) from `vmmap -w`, or (None, None) if vmmap
    can't read the process. vmmap also names shared-cache libraries the process hasn't loaded
    (lines marked "unused"); those are left out. A WebKit view or a JavaScript context leaves
    regions of its own (WebKit Malloc, JS VM ...), so their absence says no engine was started."""
    out = sh(["vmmap", "-w", str(pid)], timeout=120).stdout
    images = set()
    for line in out.splitlines():
        if "unused" in line:
            continue
        m = re.search(r"\s(/(?:System|usr|Library|private|Users|Applications)\S*)\s*$", line)
        if m:
            images.add(m.group(1))
    if not images:
        return None, None
    regions = {re.sub(r"\s*\(.*$|_0x[0-9a-f]+$", "", m.group(1)).strip() for m in ENGINE_REGIONS.finditer(out)}
    return images, regions


def responsible(root: int) -> dict:
    """pid -> name for the root and the processes it is responsible for (the sampler's rule)."""
    out = sh([WORK / "tools" / "sampler", str(root), "0", "/dev/stdout"]).stdout
    procs = {}
    for row in csv.DictReader(out.splitlines()):
        procs[int(row["pid"])] = row["name"]
    return procs


def xpc_services(pid: int, start: float, end: float) -> list:
    """The XPC services a process opened connections to, from the unified log (no root needed)."""
    fmt = lambda t: time.strftime("%Y-%m-%d %H:%M:%S", time.localtime(t))
    out = sh(["/usr/bin/log", "show", "--style", "compact", "--start", fmt(start - 1), "--end", fmt(end + 2), "--predicate",
              f'processID == {pid} AND eventMessage CONTAINS "activating connection"'], timeout=600).stdout
    return sorted({m.group(1) for m in re.finditer(r"name=(\S+)", out)} - {"(anonymous)"})


def load_trace(stderr: Path, start_label: str = "during start-up, before the first frame") -> dict:
    """From DYLD_PRINT_LIBRARIES: when each web-engine library was first loaded (the last benchmark
    or control event before it) and, for WebKit, the first loaded library whose own links lead
    to it (dyld_info), with the links on the way."""
    loaded, last_event, first = [], start_label, {}
    for line in stderr.read_text(errors="replace").splitlines():
        if line.startswith("dyld[") and "> /" in line:
            path = line.split("> ", 1)[1].strip()
            loaded.append(path)
            if LIBS.search(path) and Path(path).name not in first:
                first[Path(path).name] = last_event
        elif line.startswith("[bench]"):
            last_event = "after " + line.split()[2]
        elif line.startswith("[control]"):
            last_event = "after " + line[len("[control] "):].split(" at=")[0]
    chain = None
    if WEBKIT_LIB in loaded:
        deps = {}

        def links(img):
            if img not in deps:
                out = sh(["dyld_info", "-dependents", img]).stdout
                deps[img] = re.findall(r"^\s+((?:weak-link|delay-init|upward|re-export|\s)*?)\s*(/\S+)\s*$", out, re.M)
                if not deps[img] and Path(img).is_file():
                    # dyld_info refuses some stripped binaries (the desktop app's); otool reads them.
                    out = sh(["otool", "-L", img]).stdout.splitlines()[1:]
                    deps[img] = [("weak-link" if ", weak)" in l else "", l.strip().split(" (")[0]) for l in out if l.strip().startswith("/")]
            return deps[img]

        for root in loaded[:loaded.index(WEBKIT_LIB)]:
            prev, queue = {root: None}, [root]
            while queue and WEBKIT_LIB not in prev:
                cur = queue.pop(0)
                for attr, d in links(cur):
                    if d not in prev:
                        prev[d] = (cur, attr.strip() or "linked")
                        queue.append(d)
            if WEBKIT_LIB in prev:
                chain, cur = [], WEBKIT_LIB
                while prev[cur]:
                    chain.append(f"{Path(cur).name} ({prev[cur][1]})")
                    cur = prev[cur][0]
                chain.append(f"{Path(cur).name} (library {loaded.index(cur) + 1} of {len(loaded)} loaded)")
                chain.reverse()
                break
    return {"libraries": len(loaded), "first_loaded_after": first, "webkit_chain": chain}


def descendant(root: int, name: str):
    """The first process under `root` (at any depth) whose program is called `name`."""
    rows = [l.split(None, 2) for l in sh(["ps", "-axo", "pid=,ppid=,comm="]).stdout.splitlines()]
    children = defaultdict(list)
    for pid, ppid, comm in (r for r in rows if len(r) == 3):
        children[int(ppid)].append((int(pid), Path(comm).name))
    todo = [root]
    while todo:
        for pid, comm in children.get(todo.pop(), []):
            if comm == name:
                return pid
            todo.append(pid)
    return None


def in_build_lane(cmd: list) -> list:
    """`cmd` as a job in the build lane of scripts/locked.sh, which everything that opens a
    window has to hold (it waits its turn there)."""
    return ["env", "WAFT_LANE=build", NATIVE / "scripts" / "locked.sh", *cmd]


def watch(proc, name: str, every: float):
    """Every `every` s while `proc` runs: the processes its client (the process called `name`
    under it; disclaim execs into the client, keeping the pid) is responsible for, and vmmap of each."""
    pid, seen, found = None, {}, time.time()
    while proc.poll() is None:
        if pid is None:
            pid = descendant(proc.pid, name)
            found = time.time() - 2
        if pid:
            for p, pname in responsible(pid).items():
                entry = seen.setdefault(p, {"name": pname, "snapshots": 0, "refused": 0, "images": set(), "regions": set()})
                try:
                    images, regions = vm_of(p)
                except subprocess.TimeoutExpired:
                    images, regions = None, None
                if images is None:
                    entry["refused"] += 1
                else:
                    entry["snapshots"] += 1
                    entry["images"] |= images
                    entry["regions"] |= regions
        time.sleep(every if pid else 0.5)
    return pid, seen, found


def table_rows(label: str, scenario: str, seen: dict, slug: str) -> list:
    rows = []
    for p in sorted(seen):
        e = seen[p]
        if not e["snapshots"]:
            rows.append(f"| {label} | {scenario} | {e['name']} | 0 ({e['refused']} refused) | not readable without root | not readable without root |")
            continue
        web = sorted({Path(i).name for i in e["images"] if LIBS.search(i)})
        (OUT / f"images-{slug}-{e['name']}-{p}.txt").write_text("\n".join(sorted(e["images"])) + "\n")
        rows.append(f"| {label} | {scenario} | {e['name']} | {e['snapshots']} | {', '.join(sorted(e['regions'])) or 'none'} | "
                    f"{', '.join(web) or 'none'} |")
    return rows


def runtime(lines: list) -> bool:
    ok = True
    rows, services, traces = [], [], []
    for app in ("native", "desktop"):
        for scenario, cooldown in (("stability:3", "10"), ("background", "10")):
            results = OUT / "runs"
            start = time.time()
            # Each run is a job of its own in the build lane (under 10 minutes each).
            run = subprocess.Popen(in_build_lane([sys.executable, HERE / "run.py", app, scenario, "1", "--out", results,
                                                  "--golden", WORK / "golden", "--work", WORK / "runs", "--tools", WORK / "tools",
                                                  "--native-bin", BIN, "--desktop-bin", DESKTOP_BIN, "--cooldown", cooldown,
                                                  "--print-libraries"]))
            name = "waftmail-native" if app == "native" else "WaftBench"
            pid, seen, start = watch(run, name, 20)
            slug = f"{app}-{scenario.replace(':', '-')}"
            rows += table_rows(app, scenario, seen, slug)
            for p, e in seen.items():
                if app == "native" and (BROWSER_PROCESSES.search(e["name"]) or e["regions"]):
                    ok = False
            if pid:
                names = xpc_services(pid, start, time.time())
                webkit = [n for n in names if n.startswith("com.apple.WebKit")]
                if app == "native" and webkit:
                    ok = False
                services.append(f"| {app} | {scenario} | {len(names)} | {', '.join(webkit) or 'none'} | "
                                f"{', '.join(n for n in names if 'Safari' in n) or 'none'} |")
                (OUT / f"xpc-{slug}.txt").write_text("\n".join(names) + "\n")
            stderr = results / app / scenario.replace(":", "-") / "rep1" / "stderr.log"
            if stderr.exists():
                t = load_trace(stderr)
                traces.append((app, scenario, t))
    # The control: the smallest AppKit app, with and without a focused text field.
    control = WORK / "tools" / "appkit-control"
    sh(["clang", "-fobjc-arc", "-O2", "-framework", "AppKit", "-o", control, HERE / "appkit-control.m"], check=True)
    for variant in ([], ["--text-field"]):
        label = "AppKit control" + (" + text field" if variant else "")
        log = OUT / f"control{'-text-field' if variant else ''}.log"
        start = time.time()
        with open(log, "w") as err:
            # DYLD_PRINT_LIBRARIES set by the last step: macOS drops DYLD_* on the way through the
            # lane's system programs (sh, lockf).
            proc = subprocess.Popen(in_build_lane(["/usr/bin/env", "DYLD_PRINT_LIBRARIES=1", WORK / "tools" / "disclaim",
                                                   control, *variant, "15"]), stderr=err)
            pid, seen, start = watch(proc, control.name, 5)
        rows += table_rows(label, "window shown 15 s", seen, label.replace(" ", "-").replace("+", "").lower())
        names = xpc_services(pid, start, time.time())
        services.append(f"| {label} | window shown 15 s | {len(names)} | "
                        f"{', '.join(n for n in names if n.startswith('com.apple.WebKit')) or 'none'} | "
                        f"{', '.join(n for n in names if 'Safari' in n) or 'none'} |")
        traces.append((label, "window shown 15 s", load_trace(log, "before the window was shown")))

    lines.append("## At run time\n")
    lines.append("Each client run through `stability:3` (start, reading, complex HTML, accounts, compose, settings, "
                 "translation against the loopback model, picture mails, scrolling) and `background` (minimised, "
                 "restored, closed to the background for 3 minutes, shown), and the smallest AppKit app (one window, "
                 "with and without a focused text field) as a control. Every 20 s (control: 5 s), each process the "
                 "client was responsible for at that moment, and `vmmap -w` of each: the web-engine heaps it holds "
                 "(a WebKit view or a JavaScript context creates `WebKit Malloc` and `JS VM` regions) and the "
                 "web-engine libraries it has loaded (vmmap's \"unused\" shared-cache entries left out).\n")
    lines.append("| Client | Scenario | Process | Snapshots | Web-engine heaps | Web-engine libraries loaded |")
    lines.append("|---|---|---|---|---|---|")
    lines += rows
    lines.append("")
    lines.append("XPC services the main process opened connections to (unified log, `activating connection`); a "
                 "WebKit view connects to `com.apple.WebKit.WebContent`, `.Networking` and `.GPU`.\n")
    lines.append("| Client | Scenario | Services | WebKit services | Safari services |")
    lines.append("|---|---|---|---|---|")
    lines += services
    lines.append("")
    lines.append("When the web-engine libraries were first loaded into the main process (`DYLD_PRINT_LIBRARIES`; "
                 "the last benchmark event before the load) and the first loaded library whose own links lead to "
                 "WebKit (`dyld_info -dependents`):\n")
    for label, scenario, t in traces:
        firsts = ", ".join(f"{k} ({v})" for k, v in sorted(t["first_loaded_after"].items())) or "none"
        chain = " → ".join(t["webkit_chain"]) if t["webkit_chain"] else "WebKit not loaded"
        lines.append(f"- {label}, {scenario}: {t['libraries']} libraries loaded. Web-engine ones: {firsts}. Chain: {chain}.")
    lines.append("")
    (OUT / "runtime.json").write_text(json.dumps({"traces": traces}, indent=1, default=list))
    return ok


def main() -> None:
    what = sys.argv[1] if len(sys.argv) > 1 else "all"
    OUT.mkdir(parents=True, exist_ok=True)
    lines = ["# No-browser check (generated by nobrowser.py)\n"]
    ok = True
    if what in ("static", "all"):
        ok &= static(lines)
    if what in ("processes", "all"):
        ok &= processes(lines)
    if what in ("runtime", "all"):
        ok &= runtime(lines)
    lines.append(f"Result: {'no web engine found in the native client' if ok else 'A WEB ENGINE WAS FOUND — see above'}\n")
    name = "report.md" if what == "all" else f"report-{what}.md"
    (OUT / name).write_text("\n".join(lines))
    print(OUT / name)
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
