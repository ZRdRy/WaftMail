"""Publish Cargo's failed dynamic WebKit target names, never the reader output."""
import json
import os
from pathlib import Path
import re
import sys


TARGETS = frozenset({"reader_actions", "webkit_selection", "wide_mail"})
HINT = re.compile(r"error: test failed, to rerun pass `-p waftmail-mail-html --test (\w+)`")


def validated(data):
    if not isinstance(data, dict) or set(data) != {"failed"}:
        raise SystemExit("Invalid reader report")
    failed = data["failed"]
    if (not isinstance(failed, list) or not failed
            or not all(isinstance(name, str) and name in TARGETS for name in failed)
            or len(set(failed)) != len(failed)):
        raise SystemExit("No unambiguous failed reader targets")
    return sorted(failed)


def extract(lines, code):
    # A failed build, recording, timeout or pipe is not a failing Rust test.
    if code != 101:
        return []
    found = []
    for line in lines:
        line = re.sub(r"\x1b\[[0-9;]*m", "", line).strip()
        if not line.startswith("error: test failed, to rerun pass "):
            continue
        match = HINT.fullmatch(line)
        if not match or match[1] not in TARGETS or match[1] in found:
            return []
        found.append(match[1])
    return sorted(found)


if __name__ == "__main__":
    directory = Path(os.environ["RESULTS"])
    with (directory / "reader.log").open(errors="replace") as stream:
        failed = extract(stream, int(sys.argv[1]))
    (directory / "reader-failures.json").write_text(json.dumps({"failed": failed}) + "\n")
    print("Dynamic reader failures:", ", ".join(failed) or "no exact target identified")
