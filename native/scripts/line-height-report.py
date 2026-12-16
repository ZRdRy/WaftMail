#!/usr/bin/env python3
"""Reports `line-height: normal` heights per font family and size, WebKit vs native."""
import json, re, sys
d = sys.argv[1]
a = json.load(open(f'{d}/lh.light.webkit.boxes.json')); b = json.load(open(f'{d}/lh.light.native.boxes.json'))
labels = re.findall(r"font-family:([^;]*);font-size:([\d.]+)px", open(f'{d}/lh.light.html').read())
bad = {}
for i, (x, y) in enumerate(zip(a[1:], b[1:])):
    f, s = labels[i]
    bad.setdefault(f, []).append((s, x[4], y[4]))
for f, rows in bad.items():
    ok = all(abs(w - n) < 0.5 for _, w, n in rows)
    print(f"{'OK ' if ok else 'BAD'} {f:22} " + ' '.join(f"{s}:{w:g}/{n:g}" for s, w, n in rows))
