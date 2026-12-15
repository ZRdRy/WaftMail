"""Reject legacy application builds in desktop packaging workflows."""
import json
from pathlib import Path
import re
import sys
import tomllib

root = Path(__file__).resolve().parents[2]
workflows = root / ".github/workflows"
version = json.loads((root / "package.json").read_text())["version"]
if sys.argv[1:] and sys.argv[1:] != ["v" + version]:
    raise SystemExit(f"The release tag must be v{version}")
if json.loads((root / "src-tauri/tauri.conf.json").read_text())["version"] != version:
    raise SystemExit("Updater version differs from desktop version")
for crate, manifest, lock in (
    ("waftmail-native", "native/apps/waftmail/Cargo.toml", "native/Cargo.lock"),
    ("waftmail", "src-tauri/Cargo.toml", "src-tauri/Cargo.lock"),
):
    package = tomllib.loads((root / manifest).read_text())["package"]
    dependencies = tomllib.loads((root / lock).read_text())["package"]
    if (package["name"] != crate or package["version"] != version or
            [p["version"] for p in dependencies if p["name"] == crate] != [version]):
        raise SystemExit(f"{manifest} and {lock} must both have {crate} {version}")
for workflow in workflows.glob("*.y*ml"):
    source = "\n".join(line for line in workflow.read_text().splitlines() if not line.lstrip().startswith("#"))
    if re.search(r"\btauri(?:\.js)?\s+(?:build|bundle)\b|tauri-apps/tauri-action@|src-tauri/target/\S*bundle/", source):
        raise SystemExit(f"{workflow.name} still builds or collects a legacy desktop application")
    if workflow.stem in ("macos-package", "release"):
        if ("scripts/package/package.sh" not in source or "--flavour production" not in source
                or "--inspect-only" in source or "check-upgrade-acceptance.py" not in source):
            raise SystemExit(f"{workflow.name} needs the GPUI production builder and upgrade gate")
print(f"Desktop {version}: GPUI packaging and version consistency verified")
