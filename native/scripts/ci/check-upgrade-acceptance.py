#!/usr/bin/env python3
"""Require recorded, version-specific takeover evidence before releasing GPUI.

Run from any directory. This checks the acceptance ledger, not GitHub or a user's
mailbox. Synthetic launches and package smoke tests cannot qualify an upgrade.
"""
import csv
import json
import re
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[3]
LEDGER = ROOT / "docs/native-rewrite/perf/gpui-upgrade-acceptance.csv"
BACKENDS = {
    ("macOS-arm64", "app_updater"): "keychain",
    ("macOS-x64", "app_updater"): "keychain",
    ("Windows-x64", "nsis_updater"): "dpapi",
    ("Linux-x64", "deb"): "secret-service",
    ("Linux-x64", "appimage"): "secret-service",
}
CHECKS = (
    "released_tauri_to_signed_gpui",
    "old_credentials_reused",
    "post_upgrade_sync_and_auth",
    "local_data_and_drafts",
    "recovery_and_rollback",
    "release_gate",
)


def version(value):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", value):
        raise ValueError("expected a stable major.minor.patch version")
    return tuple(map(int, value.split(".")))


def candidate():
    manifest = (ROOT / "native/apps/waftmail/Cargo.toml").read_text(encoding="utf-8")
    package = re.search(r"(?ms)^\[package\]\s*\n(.*?)(?=^\[|\Z)", manifest)
    if not package:
        raise ValueError("missing native app package")
    versions = re.findall(r'^version\s*=\s*"([^"]+)"\s*$', package[1], re.M)
    desktop = json.loads((ROOT / "src-tauri/tauri.conf.json").read_text(encoding="utf-8"))
    if len(versions) != 1 or versions[0] != desktop.get("version"):
        raise ValueError("native and desktop versions must agree")
    return version(versions[0])


def check(source, target):
    rows = csv.DictReader(source, strict=True)
    fields = rows.fieldnames or []
    required = {"platform", "upgrade_path", "tauri_version", "gpui_version",
                "credential_backend_in_upgrade", "upgrade_run", "synthetic_takeover_run", *CHECKS}
    if not required.issubset(fields) or len(fields) != len(set(fields)):
        raise ValueError("missing or duplicate upgrade ledger columns")
    seen = set()
    errors = []
    for row in rows:
        if None in row or None in row.values():
            raise ValueError(f"malformed upgrade ledger row {rows.line_num}")
        path = (row["platform"], row["upgrade_path"])
        if path not in BACKENDS or path in seen:
            raise ValueError(f"unknown or duplicate upgrade path at row {rows.line_num}")
        seen.add(path)
        missing = [name for name in CHECKS if row[name] != "passed"]
        if row["credential_backend_in_upgrade"] != BACKENDS[path]:
            missing.append("credential_backend_in_upgrade")
        run = row["upgrade_run"]
        if not re.fullmatch(r"[1-9][0-9]*", run) or run == row["synthetic_takeover_run"]:
            missing.append("upgrade_run")
        try:
            valid = version(row["tauri_version"]) < target == version(row["gpui_version"])
        except ValueError:
            valid = False
        if not valid:
            missing.append("tauri_version/gpui_version")
        if missing:
            errors.append(f"{'/'.join(path)}: {', '.join(missing)}")
    errors.extend(f"{'/'.join(path)}: no record" for path in sorted(BACKENDS.keys() - seen))
    return errors


def main():
    try:
        with LEDGER.open(encoding="utf-8", newline="") as source:
            errors = check(source, candidate())
    except (OSError, ValueError, csv.Error) as exc:
        print(f"GPUI release blocked: {exc}", file=sys.stderr)
        return 2
    for error in errors:
        print(f"GPUI release blocked: {error}", file=sys.stderr)
    if errors:
        return 1
    print(f"GPUI upgrade ledger complete for {len(BACKENDS)} delivery paths")
    return 0


if __name__ == "__main__":
    sys.exit(main())
