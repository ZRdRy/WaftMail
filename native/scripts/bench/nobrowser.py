#!/usr/bin/env python3
"""Checks that the native client never brings up a web engine, with the desktop app as the
positive control (README.md, "No-browser check").

  nobrowser.py static              crates, linked libraries, symbols and strings of the binary
  nobrowser.py processes           every process each client was responsible for, in every run
                                   under <work>/results (the sampler's lists)
  nobrowser.py runtime             runs each client through `stability:3` and `background` and
                                   lists the libraries loaded into each of its processes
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


def images_of(pid: int):
    """The files mapped into the process (its libraries among them), or None if vmmap can't read it."""
    out = sh(["vmmap", "-w", str(pid)], timeout=120).stdout
    found = {m.group(1) for m in re.finditer(r"\s(/(?:System|usr|Library|private|Users|Applications)\S*)\s*$", out, re.M)}
    return found or None


def responsible(root: int) -> dict:
    """pid -> name for the root and the processes it is responsible for (the sampler's rule)."""
    out = sh([WORK / "tools" / "sampler", str(root), "0", "/dev/stdout"]).stdout
    procs = {}
    for row in csv.DictReader(out.splitlines()):
        procs[int(row["pid"])] = row["name"]
    return procs


def runtime(lines: list) -> bool:
    ok = True
    lines.append("## Libraries loaded at run time\n")
    lines.append("Each client run through `stability:3` (start, reading, complex HTML, accounts, compose, "
                 "settings, translation against the loopback model, picture mails, scrolling) and `background` "
                 "(minimised, restored, closed to the background for 3 minutes, shown); every 20 s, "
                 "`vmmap -w` of each process the client was responsible for at that moment.\n")
    lines.append("| Client | Scenario | Process | Snapshots | Web-engine libraries loaded |")
    lines.append("|---|---|---|---|---|")
    for app in ("native", "desktop"):
        for scenario, cooldown in (("stability:3", "10"), ("background", "10")):
            results = OUT / "runs"
            run = subprocess.Popen([sys.executable, HERE / "run.py", app, scenario, "1", "--out", results, "--golden", WORK / "golden",
                                    "--work", WORK / "runs", "--tools", WORK / "tools", "--native-bin", BIN,
                                    "--desktop-bin", DESKTOP_BIN, "--cooldown", cooldown])
            name = "waftmail-native" if app == "native" else "WaftBench"
            pid = None
            loaded = defaultdict(set)
            snaps = defaultdict(int)
            unreadable = defaultdict(int)
            names = {}
            while run.poll() is None:
                if pid is None:
                    # The client is run.py's child (disclaim execs into it, keeping the pid).
                    found = sh(["pgrep", "-P", str(run.pid), "-x", name]).stdout.split()
                    pid = int(found[0]) if found else None
                if pid:
                    for p, pname in responsible(pid).items():
                        names[p] = pname
                        try:
                            imgs = images_of(p)
                        except subprocess.TimeoutExpired:
                            imgs = None
                        loaded[p] |= imgs or set()
                        snaps[p] += 1 if imgs is not None else 0
                        unreadable[p] += 1 if imgs is None else 0
                time.sleep(20 if pid else 1)
            for p in sorted(names):
                imgs = loaded.get(p, set())
                if not snaps[p]:
                    lines.append(f"| {app} | {scenario} | {names[p]} | 0 ({unreadable[p]} refused) | not readable without root |")
                    continue
                web = sorted({Path(i).name for i in imgs if LIBS.search(i)})
                (OUT / f"images-{app}-{scenario.replace(':', '-')}-{names[p]}-{p}.txt").write_text("\n".join(sorted(imgs)) + "\n")
                if app == "native" and names[p] == "waftmail-native" and web:
                    ok = False
                lines.append(f"| {app} | {scenario} | {names[p]} | {snaps[p]} | {', '.join(web) or 'none'} |")
    lines.append("")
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
