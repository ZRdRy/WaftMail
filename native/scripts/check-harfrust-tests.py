#!/usr/bin/env python3
"""Checks a `cargo test -p harfrust --no-fail-fast` log from upstream's suite run against the
vendored source (see test-vendor.sh).

WaftMail's HarfRust patches change two things the upstream expectations encode:

* an adjacent kerning pair's whole value goes on the first glyph's advance, as in CoreText,
  where HarfBuzz splits it and moves the second glyph back by its half;
* U+0020 and U+00A0 carry a space marker in their Unicode properties.

So a shaping test may fail only if, glyph for glyph, both outputs have the same glyphs, clusters,
flags and drawn positions and the same total advance: the kern only sits on a different glyph.
Unit tests that check the changed behaviour directly are listed below with the reason. Anything
else fails the check.
"""
import re
import sys

CHANGED_ON_PURPOSE = {
    "aat::tests::kerx_cache_initializes_without_legacy_kern_cache":
        "expects HarfBuzz's split of an adjacent kerning pair",
    "buffer::tests::ascii_props_match_the_unicode_backend":
        "U+0020 now carries the space marker",
    "kern_tables_with_too_many_subtables_are_ignored":
        "counts kerning passes by the second glyph's offset, which adjacent pairs no longer move",
}

GLYPH = re.compile(r"(.+?)=(\d+)(?:@(-?\d+),(-?\d+))?(?:\+(-?\d+)(?:,(-?\d+))?)?(#\d+)?$")


def parse(text):
    glyphs = []
    for entry in text.strip("[]").split("|"):
        m = GLYPH.match(entry)
        if not m:
            return None
        name, cluster, dx, dy, ax, ay, flags = m.groups()
        glyphs.append((name, int(cluster), int(dx or 0), int(dy or 0), int(ax or 0), int(ay or 0), flags))
    return glyphs


def drawn(glyphs):
    x = y = 0
    placed = []
    for name, cluster, dx, dy, ax, ay, flags in glyphs:
        placed.append((name, cluster, x + dx, y + dy, flags))
        x += ax
        y += ay
    return placed, (x, y)


def main(path):
    log = open(path, encoding="utf-8", errors="replace").read()
    results = re.findall(r"^test result: \w+\. (\d+) passed; (\d+) failed", log, re.M)
    if not results or "error: could not compile" in log:
        print("harfrust: the tests didn't run")
        print("\n".join(log.splitlines()[-20:]))
        return 1
    passed = sum(int(p) for p, _ in results)
    failed = sum(int(f) for _, f in results)

    outputs = dict(re.findall(r"^---- (\S+) stdout ----\n(.*?)(?=^---- |^failures:)", log, re.M | re.S))
    # Each test binary ends with its own list of failed tests.
    failures = [name for block in re.findall(r"^failures:\n((?:    \S+\n)+)", log, re.M)
                for name in block.split()]

    moved_kern, on_purpose, wrong = [], [], []
    for name in failures:
        if name in CHANGED_ON_PURPOSE:
            on_purpose.append(name)
            continue
        m = re.search(r'left: "(.*)"\n\s*right: "(.*)"', outputs.get(name, ""))
        ours, expected = (parse(m.group(1)), parse(m.group(2))) if m else (None, None)
        if ours and expected and len(ours) == len(expected) and drawn(ours) == drawn(expected):
            moved_kern.append(name)
        else:
            wrong.append(name)

    print(f"harfrust: {passed} passed; {len(moved_kern)} differ only in which glyph carries an "
          f"adjacent kerning pair's value (same drawing); {len(on_purpose)} unit tests check "
          f"the changed behaviour")
    for name in on_purpose:
        print(f"  {name}: {CHANGED_ON_PURPOSE[name]}")
    if len(failures) != failed:
        print(f"  {failed} failed but {len(failures)} were listed")
        return 1
    for name in wrong:
        print(f"  FAILED {name}")
        print("    " + outputs.get(name, "(no output)").strip().replace("\n", "\n    ")[:2000])
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
