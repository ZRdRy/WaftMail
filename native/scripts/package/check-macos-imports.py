#!/usr/bin/env python3
"""Fails if a macOS binary needs a symbol newer than the macOS it says it runs on.

usage: check-macos-imports.py BINARY

The binary's own minimum (`minos`) is the macOS it is built for. Every function, constant and
Objective-C class it imports from a system framework without a weak reference must exist there:
a missing one stops the app at launch (data and classes) or the first time it is called
(functions). Each is named in a scratch Objective-C file compiled against the SDK for that
minimum with -Wunguarded-availability, so the SDK's own availability annotations decide.

Weak imports are skipped (they are null on an older macOS, and the code checks first: Clang's
`@available` in the .m files, or a framework linked weak in apps/waftmail/build.rs). Selectors
sent at run time aren't imports and aren't checked here.
"""
import os
import re
import subprocess
import sys
import tempfile

if len(sys.argv) != 2:
    sys.exit(__doc__.strip().splitlines()[2])
binary = sys.argv[1]

build = subprocess.check_output(["vtool", "-show-build", binary], text=True)
minos = re.search(r"^\s*minos (\S+)", build, re.M)
if not minos:
    version_min = subprocess.check_output(["otool", "-l", binary], text=True)
    minos = re.search(r"cmd LC_VERSION_MIN_MACOSX\s+cmdsize \d+\s+version (\S+)", version_min)
if not minos:
    sys.exit(f"{binary}: no minimum macOS version")
minos = minos.group(1)
arch = subprocess.check_output(["lipo", "-archs", binary], text=True).split()
if len(arch) != 1:
    sys.exit(f"{binary}: expected one architecture, found {arch}")
arch = arch[0]

sdk = subprocess.check_output(["xcrun", "--sdk", "macosx", "--show-sdk-path"], text=True).strip()
frameworks_dir = os.path.join(sdk, "System/Library/Frameworks")

strong = {}
for line in subprocess.check_output(["nm", "-m", "-u", binary], text=True).splitlines():
    m = re.match(r"\s*\(undefined\) (weak )?external (\S+) \(from (\S+)\)", line)
    if m and not m.group(1):
        strong.setdefault(m.group(3), []).append(m.group(2))

frameworks = sorted(lib for lib in strong if os.path.isdir(os.path.join(frameworks_dir, lib + ".framework")))
source = ["#import <Foundation/Foundation.h>"]
for framework in frameworks:
    if os.path.exists(os.path.join(frameworks_dir, framework + ".framework/Headers", framework + ".h")):
        source.append(f"#import <{framework}/{framework}.h>")
source.append("void probe(void) {")
checked = 0
for framework in frameworks:
    for symbol in strong[framework]:
        if symbol.startswith("_OBJC_CLASS_$_"):
            source.append(f"  (void)[{symbol[len('_OBJC_CLASS_$_'):]} class]; // {framework}")
        elif symbol.startswith("_") and not symbol.startswith("_OBJC_") and not symbol.startswith("__"):
            source.append(f"  (void)&{symbol[1:]}; // {framework}")
        else:
            continue
        checked += 1
source.append("}")

with tempfile.TemporaryDirectory() as scratch:
    probe = os.path.join(scratch, "imports.m")
    with open(probe, "w") as f:
        f.write("\n".join(source) + "\n")
    result = subprocess.run(
        ["xcrun", "clang", "-fsyntax-only", "-fobjc-arc", "-isysroot", sdk,
         "-target", f"{arch}-apple-macos{minos}", "-Wunguarded-availability",
         "-Wunguarded-availability-new", "-Wno-deprecated-declarations", "-ferror-limit=0", probe],
        capture_output=True, text=True)

newer = []
for m in re.finditer(r"imports\.m:(\d+):\d+: warning: (.*only available on macOS.*?) \[", result.stderr):
    newer.append(f"{m.group(2)} ({source[int(m.group(1)) - 1].split('//')[-1].strip()})")
if newer:
    print(f"FAIL: {binary} is built for macOS {minos} ({arch}) but needs, without a weak reference:")
    for item in newer:
        print(f"  {item}")
    sys.exit(1)
print(f"ok: {binary}: none of its {checked} strong framework imports is newer than macOS {minos} ({arch})")
