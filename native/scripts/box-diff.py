#!/usr/bin/env python3
"""Compares two element-box dumps (WebKit vs native) element by element.

Usage: box-diff.py <webkit.boxes.json> <native.boxes.json> [--limit N] [--all] [--steps]

Skips what only differs in how the two engines report boxes rather than in layout:
elements with no box in either engine (display: contents, empty, table rows and row
groups, which Blitz lays out without boxes of their own), and the heights of inline
elements (WebKit reports the font's content area, Blitz the line box). Prints the first
elements whose position or size still differ by more than 1px, so a difference can be
traced to the element that causes it.

With --steps, prints only the elements where the vertical offset between the two engines
changes (by more than 1px) from the offset of the previous block element, i.e. where each
new difference is introduced rather than every element it shifts.
"""
import json, sys

INLINE = {'a','abbr','b','bdi','bdo','br','cite','code','data','dfn','em','font','i','kbd',
          'mark','q','s','samp','small','span','strike','strong','sub','sup','time','tt','u','var','wbr','del','ins','label','nobr'}
SKIP = {'tbody','thead','tfoot','tr','colgroup','col','head','style','meta','title','link','script','template','br','wbr'}

def main():
    argv = sys.argv[1:]
    limit = 25
    if '--limit' in argv:
        limit = int(argv[argv.index('--limit') + 1]); del argv[argv.index('--limit'):argv.index('--limit') + 2]
    show_all = '--all' in argv
    steps = '--steps' in argv
    paths = [a for a in argv if not a.startswith('--')]
    a, b = json.load(open(paths[0])), json.load(open(paths[1]))
    if len(a) != len(b):
        print(f"element counts differ: webkit {len(a)} native {len(b)}")
    shown = 0
    last_dy = 0.0
    for i, (x, y) in enumerate(zip(a, b)):
        if x[0] != y[0]:
            print(f"#{i} tag mismatch webkit <{x[0]}> native <{y[0]}>; stopping"); break
        tag = x[0]
        if tag in SKIP or (x[3] == 0 and x[4] == 0) or (y[3] == 0 and y[4] == 0):
            continue
        d = [y[k] - x[k] for k in range(1, 5)]
        if tag in INLINE:
            d[1] = d[3] = 0  # top and height: content area vs line box
        if steps:
            if tag in INLINE:
                continue
            if abs(d[1] - last_dy) > 1.0:
                print(f"#{i:4} <{tag}> dy {round(last_dy,1)} -> {round(d[1],1)}  webkit {[round(v,1) for v in x[1:]]} native {[round(v,1) for v in y[1:]]}")
                shown += 1
                if shown >= limit and not show_all: break
            last_dy = d[1]
            continue
        if any(abs(v) > 1.0 for v in d):
            print(f"#{i:4} <{tag}> webkit {[round(v,1) for v in x[1:]]} native {[round(v,1) for v in y[1:]]} delta {[round(v,1) for v in d]}")
            shown += 1
            if shown >= limit and not show_all: break
    if shown == 0:
        print("all boxes within 1px")

main()
