"""Publish and replay exact libtest failures from the native ordinary test step."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys


# The selector has a sparse checkout. Keep an explicit list of ordinary
# integration tests, excluding window targets and harness=false binaries.
TESTS = {
    "waftmail-core": "archive_after_reply drafts link_warning mail_e2e network_proxy sample_roundtrip search "
                     "settings_dialog thread_changes ui_values webdav_e2e windows_package_upgrade",
    "waftmail-mail-html": "broken_images dark_equivalence device_pixels inline_backgrounds inline_images "
                          "reader_actions sanitize_equivalence webkit_boxes webkit_selection webkit_srcset wide_mail",
    "waftmail-mail-view": "",
    "waftmail-remote-images": "fetch",
    "waftmail-rich-text": "editing_ops text_menu tiptap_editing tiptap_import",
    "waftmail-native": "glyph_raster_bounds interface_font_features plain_text_fixtures system_font_cjk_display_sizes "
                       "system_font_cjk_punctuation system_font_cjk_symbols system_font_language text_wrap_webkit",
    "waftmail-keychain": "",
    "waftmail-dirs": "",
    "waftmail-mail-print": "pdf",
    "waftmail-avif": "decode",
}
TARGETS = {(p, "bin" if p == "waftmail-native" else "lib"): p.replace("-", "_") for p in TESTS}
TARGETS.update({(p, f"test:{t}"): t for p, names in TESTS.items() for t in names.split()})
CASE = re.compile(r"[A-Za-z_]\w*(?:::[A-Za-z_]\w*)*", re.ASCII)


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def validated(data):
    """Check the artifact again at both ends of the Actions matrix."""
    require(isinstance(data, list) and data, "No failed Rust targets")
    seen = set()
    for row in data:
        require(isinstance(row, dict) and set(row) == {"package", "target", "cases"}, "Bad Rust report")
        key = row["package"], row["target"]
        require(all(isinstance(s, str) for s in key) and key in TARGETS and key not in seen,
                "Unknown or duplicate Rust target")
        seen.add(key)
        names = row["cases"]
        require(isinstance(names, list) and names
                and all(isinstance(n, str) and CASE.fullmatch(n) for n in names)
                and len(names) == len(set(names)), "Missing, invalid or repeated Rust case")
    return data


def flags(package, target):
    if target == "lib":
        return ["--lib"]
    if target == "bin":
        return ["--bin", package]
    return ["--test", TARGETS[package, target]]


def parse(log, expected=None):
    """Bind each failed libtest section to its executable AND Cargo's rerun hint."""
    text = re.sub(r"\x1b\[[0-9;]*m", "", log).replace("\r", "")
    failures, hints = [], []
    sections = re.split(r"(?m)^[ \t]*(?:Running |Doc-tests )", text)[1:]
    require(sections and (not expected or len(sections) == 1), "Missing or extra Rust target")
    for section in sections:
        if not expected and not re.search(r"(?m)^test result: FAILED|^test .* \.\.\. FAILED$", section):
            continue
        header = section.partition("\n")[0].replace("\\", "/")
        executable = re.search(r"/(\w+)-[a-f0-9]+(?:\.exe)?\)$", header)
        keys = [key for key, stem in TARGETS.items() if executable and stem == executable[1]]
        require(len(keys) == 1, "Unknown or ambiguous Rust executable")
        package, target = keys[0]
        filename = {"lib": "src/lib.rs", "bin": "src/main.rs"}.get(target, f"tests/{executable[1]}.rs")
        origin = header.partition(" (")[0].removeprefix("unittests ")
        require(origin == filename or origin.endswith("/" + filename), "Wrong Rust test source")
        totals = re.findall(r"(?m)^running (\d+) tests?$", section)
        results = re.findall(r"(?m)^test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;", section)
        require(len(totals) == len(results) == 1, "Incomplete Rust test output")
        status, passed, failed, ignored = results[0]
        entries = re.findall(r"(?m)^test (\S+) \.\.\. (ok|FAILED|ignored)(?:, .*)?$", section)
        names = [name for name, _ in entries]
        require(int(totals[0]) == len(set(names)) == len(entries) > 0
                and [sum(value == kind for _, value in entries) for kind in ("ok", "FAILED", "ignored")]
                == [int(passed), int(failed), int(ignored)]
                and (status == "FAILED") == (int(failed) > 0), "Inconsistent Rust counts")
        if expected:
            require((package, target) == (expected["package"], expected["target"])
                    and sorted(names) == sorted(expected["cases"]) and not int(ignored),
                    "Rust retry did not execute the exact requested cases")
        if int(failed):
            cases = sorted(name for name, value in entries if value == "FAILED")
            failures.append(dict(package=package, target=target, cases=cases))
            hints.append(" ".join(["-p", package, *flags(package, target)]))

    # Cargo prints one rerun hint or a list after --no-fail-fast. A single
    # package invocation may omit -p. Never execute any string from a hint.
    single = re.findall(r"(?m)^error: test failed, to rerun pass `([^`\n]+)`$", text)
    several = re.findall(r"(?m)^error: (\d+) targets? failed:\n((?:[ \t]+`[^`\n]+`[ \t]*(?:\n|$))+)", text)
    require(len(several) <= 1, "Ambiguous Rust failure list")
    if several:
        count, lines = several[0]
        targets = re.findall(r"`([^`\n]+)`", lines)
        require(len(targets) == int(count) and (not single or sorted(single) == sorted(targets)),
                "Inconsistent Cargo rerun lists")
        single = targets
    if expected and single and single[0].startswith("--"):
        single = [f"-p {expected['package']} {s}" for s in single]
    require(sorted(single) == sorted(hints), "Cargo hints do not identify the failed Rust targets")
    return validated(failures) if failures or not expected else []


def retry(rows):
    remaining = []
    for row in validated(rows):
        package, target = row["package"], row["target"]
        command = ["cargo", "test", "--release", "--locked", "--no-fail-fast", "-p", package,
                   *flags(package, target), "--", "--exact", *row["cases"]]
        print(" ".join(command), flush=True)
        result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        failures = parse(result.stdout.decode("utf-8", errors="replace"), row)
        require(result.returncode == (101 if failures else 0), "Unexpected Cargo exit status")
        remaining.extend(failures)
        print(f"{package} {target}: {len(row['cases'])} executed, {sum(len(f['cases']) for f in failures)} failed")
    return remaining


if __name__ == "__main__":
    directory = Path(os.environ["RESULTS"])
    output = directory / "unit-failures.json"
    output.unlink(missing_ok=True)
    if sys.argv[1:] == ["report"]:
        rows = parse((directory / "unit.log").read_text(encoding="utf-8", errors="replace"))
    elif sys.argv[1:] == ["retry"]:
        rows = retry(json.loads(os.environ["FAILED_UNITS"]))
    else:
        raise SystemExit("Expected report or retry")
    if rows:
        output.write_text(json.dumps(rows) + "\n", encoding="utf-8")
        if sys.argv[1] == "retry":
            raise SystemExit("Native Rust cases still failing")
