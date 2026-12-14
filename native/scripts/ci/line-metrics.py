#!/usr/bin/env python3
"""Measure the same local reader documents with system WebKit and GPUI on macOS.

After building waftmail-reader-snapshot, from native/:
    python3 scripts/ci/line-metrics.py --out target/line-metrics.json

Use --check to require parity. Rendering failures and incomplete samples always fail.
The committed WebKit fixtures are read only, even on a different OS version.
"""

import argparse
import json
import math
import platform
import plistlib
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WIDTH = "716"
TOLERANCE = 0.05  # CSS px per measured box, including the three-line cells


def matrix():
    # The fractional sizes distinguish rounding font size before multiplication
    # from rounding the resulting line height. Include the real 14.5px × 1.7 case.
    cases, html = [], [
        '<!doctype html><html><head><meta charset="utf-8"><style>'
        'body{margin:0;font-family:Helvetica}table{border-spacing:0}td{padding:0}'
        '</style></head><body>'
    ]
    for size in (11, 12.5, 14, 14.25, 14.5, 14.75, 16, 16.965):
        for factor in (1.2, 1.5, 1.7):
            values = {
                "unitless": str(factor),
                "fixed": f"{size * factor:.6f}px",
                "percent": f"{factor * 100:.0f}%",
            }
            for kind, value in values.items():
                cases.append(dict(size=size, factor=factor, kind=kind, css=value))
                # Without padding or borders the td height measures the accumulated
                # line advances. Use inherited styles as in anonymous-tables.html.
                style = f'font-size:{size}px;line-height:{value}'
                html.append(f'<div style="{style}">cell</div>')
                html.append(f'<table style="{style}"><tbody><tr><td>cell<br>cell<br>cell</td></tr></tbody></table>')
    return cases, "".join(html) + "</body></html>"


def heights(folder, slug, renderer, tag, expected):
    # The headless renderer may log a Metal failure after writing layout boxes
    # and still exit successfully. Require both outputs in this fresh directory.
    png = folder / f"{slug}.light.{renderer}.png"
    if not png.is_file() or png.stat().st_size == 0:
        raise ValueError(f"missing snapshot: {png}")
    path = png.with_suffix(".boxes.json")
    boxes = json.loads(path.read_text(encoding="utf-8"))
    result = [b[4] for b in boxes if b[0] == tag]
    if len(result) != expected or not all(math.isfinite(v) and v > 0 for v in result):
        raise ValueError(f"{path}: expected {expected} positive <{tag}> heights, got {result}")
    return result


def measure(directory, reader, webkit, scale, cases):
    source = directory / "source"
    out = directory / f"{scale}x"
    out.mkdir()
    for page in sorted(source.glob("*.light.html")):
        # Force even 1x, otherwise WKWebView uses the host screen's scale.
        subprocess.run([webkit, page, out / f"{page.stem}.webkit.png", WIDTH, str(scale), "--hidpi"],
                       check=True, timeout=90, stdout=subprocess.DEVNULL)
    subprocess.run([reader, source, out, "--width", WIDTH, "--frame-only", "--scale", str(scale)],
                   check=True, timeout=120, stdout=subprocess.DEVNULL)
    rows = []
    for slug, tag, samples in [
        ("metrics", "div", cases),
        ("metrics", "td", cases),
        ("anonymous-tables", "body", [dict(size=14.5, factor=1.7, kind="fixture", css="1.7")]),
    ]:
        wk = heights(out, slug, "webkit", tag, len(samples))
        gpui = heights(out, slug, "native", tag, len(samples))
        for sample, a, b in zip(samples, wk, gpui):
            rows.append(dict(sample, tag=tag, scale=scale, webkit=a, gpui=b, delta=b - a))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT / "target/line-metrics.json")
    parser.add_argument("--reader", type=Path, default=ROOT / "target/release/waftmail-reader-snapshot")
    parser.add_argument("--check", action="store_true", help="fail on any mismatch over 0.05 CSS px")
    args = parser.parse_args()
    if platform.system() != "Darwin" or not args.reader.is_file():
        parser.error("requires macOS and a built waftmail-reader-snapshot (--reader PATH)")
    cases, html = matrix()
    rows = []
    with tempfile.TemporaryDirectory(prefix="waft-line-") as tmp:
        work = Path(tmp)
        source = work / "source"
        source.mkdir()
        (source / "metrics.light.html").write_text(html, encoding="utf-8")
        fixture = ROOT / "crates/mail-html/tests/webkit-boxes/anonymous-tables.html"
        (source / "anonymous-tables.light.html").write_bytes(fixture.read_bytes())
        swift = ROOT / "scripts/webkit-snapshot.swift"
        webkit = ROOT / "target/webkit-snapshot"
        if not webkit.exists() or webkit.stat().st_mtime < swift.stat().st_mtime:
            webkit = work / "webkit-snapshot"
            subprocess.run(["swiftc", "-O", swift, "-o", webkit], check=True, timeout=120)
        for scale in (1, 2):
            rows.extend(measure(work, args.reader.resolve(), webkit, scale, cases))

    info = Path("/System/Library/Frameworks/WebKit.framework/Resources/Info.plist")
    version = plistlib.loads(info.read_bytes()).get("CFBundleVersion") if info.is_file() else None
    failed = [r for r in rows if abs(r["delta"]) > TOLERANCE]
    report = dict(macos=platform.mac_ver()[0], architecture=platform.machine(), webkitBuild=version,
                  tolerance=TOLERANCE, mismatches=len(failed), measurements=rows)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8")
    print(f"macOS {report['macos']} {report['architecture']} WebKit {version}")
    for row in rows:
        if row["size"] == 14.5 and row["factor"] == 1.7:
            print("{scale}x 14.5px/{css} <{tag}> {kind} WebKit={webkit:.6f} GPUI={gpui:.6f} Δ={delta:+.6f}".format(**row))
    print(f"{len(failed)}/{len(rows)} boxes differ by more than {TOLERANCE} CSS px. Report in {args.out}")
    return int(args.check and bool(failed))


if __name__ == "__main__":
    raise SystemExit(main())
