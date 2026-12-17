"""Select Mac regressions from verified workflow results, never from shell arguments in a commit."""
import io
import json
import os
from pathlib import Path
import re
import subprocess
from urllib.parse import urlencode
import zipfile


MACS = {
    "macOS (Apple silicon)": ("macos-26", "aarch64-apple-darwin"),
    "macOS (Intel)": ("macos-26-intel", "x86_64-apple-darwin"),
}
WINDOW = "Window tests"
FIXED = "Require both WebKit layout comparisons for GPUI acceptance"
READER = "Verify selection, quoted history and fitted mail with this Mac's WebKit"
CHECKS = {WINDOW: "windows", FIXED: "fixed", "Fixed WebKit boxes": "fixed", READER: "reader"}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def fetch(path):
    return subprocess.check_output(["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/{path}"])


def report(run, artifact, filename):
    items = json.loads(fetch(f"runs/{run}/artifacts?name={artifact}"))["artifacts"]
    require(len(items) == 1 and not items[0]["expired"], f"Missing report {artifact}")
    with zipfile.ZipFile(io.BytesIO(fetch(f"artifacts/{int(items[0]['id'])}/zip"))) as archive:
        require(archive.getinfo(filename).file_size < 1024 * 1024, "Unexpected report size")
        return json.loads(archive.read(filename))


def window_args(data):
    tests = {}
    for line in Path(__file__).with_name("window-tests.txt").read_text().splitlines():
        if line.strip() and not line.lstrip().startswith("#"):
            target, case = line.split()
            tests[case] = target
    cases = sorted(set(data["failed"]))
    require(cases and len(cases) == data["counts"]["failed"] and set(cases) <= tests.keys(),
            "Missing or unregistered window failures")
    return cases, sorted({tests[name] for name in cases})


def reader_targets(job):
    # Cargo runs three independent binaries in one step. Take only its explicit
    # rerun hints, never execute commands from a log or put the log in an artifact.
    require(job["status"] == "completed", "Reader job log is not available yet")
    # Cargo emits ANSI sequences. Keep gh's output in a pipe, never a terminal.
    path = f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/jobs/{int(job['id'])}/logs"
    raw = subprocess.check_output(["gh", "api", "--allow-escape-sequences", path]).decode("utf-8", errors="replace")
    log = re.sub(r"\x1b\[[0-9;]*m", "", raw)
    failed = set(re.findall(
        r"test failed, to rerun pass `-p waftmail-mail-html --test (reader_actions|webkit_selection|wide_mail)`",
        log))
    require(failed, "No failed reader test binary identified. Inspect the recording or build failure.")
    return sorted(failed)


def inspection_source(message, packages, matrix):
    """Replay a failed Mac installer check on its exact archived pair of files."""
    if "GPUI-Inspect:" not in message:
        return
    match = re.search(r"^GPUI-Inspect: ([0-9]+) ([0-9a-f]{40})$", message, re.M)
    require(match and message.count("GPUI-Inspect:") == 1 and not matrix and len(packages) == 1,
            "Pin one inspection run and revision")
    row = packages[0]
    require(row.get("fresh") and row["name"] in MACS, "Expected one installed Mac check")
    run, revision = match.groups()
    source = json.loads(fetch(f"runs/{run}"))
    require(source["head_repository"]["full_name"] == os.environ["GITHUB_REPOSITORY"]
            and source["head_branch"] == os.environ["GITHUB_REF_NAME"]
            and source["event"] == "push" and source["path"] == ".github/workflows/native.yml"
            and source["head_sha"] == revision and source["run_number"] < int(os.environ["GITHUB_RUN_NUMBER"]),
            "Unexpected inspection package source")
    jobs = json.loads(fetch(f"runs/{run}/jobs?per_page=100"))["jobs"]
    job = next((j for j in jobs if j["name"] == f"GPUI installer ({row['name']})"), None)
    require(job and any(s["name"] == "Check a fresh install of the GPUI inspection build"
                        and s["conclusion"] == "failure" for s in job["steps"]),
            "No failed fresh install on the requested architecture")
    artifact = f"waftmail-native-package-production-{row['target']}"
    files = json.loads(fetch(f"runs/{run}/artifacts?name={artifact}"))["artifacts"]
    require(len(files) == 1 and not files[0]["expired"], "Missing inspection package")
    row.update(inspect_run=run, inspect_revision=revision)


def outstanding(message):
    """First coverage of specific unverified upgrade, shell and rendering paths.

    These have no failed Cargo target to look up (e.g. Intel skipped the picker).
    Derive every runner and test from this allowlist, never run a commit's text.
    """
    require(os.environ["GITHUB_REF_NAME"] == "codex/gpui-acceptance-20261214"
            and "GPUI-Retry:" not in message and message.count("GPUI-Gaps:") == 1,
            "Unexpected or mixed acceptance request")
    trailer = re.fullmatch(r"GPUI-Gaps: ([a-z-]+(?: [a-z-]+)*)", message.rstrip().splitlines()[-1])
    require(trailer, "Expected GPUI-Gaps on the last line")
    pending = set(trailer[1].split())
    if pending == {"candidate-policy"}:
        require("GPUI-Inspect:" not in message, "Signing policy cannot reuse inspection builds")
        with open(os.environ["GITHUB_OUTPUT"], "a") as out:
            print("policy=true", file=out)
        print("Check candidate signing policy and the published update signatures without release secrets.")
        return
    platforms = {
        "apple": ("macOS (Apple silicon)", *MACS["macOS (Apple silicon)"], {"upgrade", "pre", "fonts"}),
        "intel": ("macOS (Intel)", *MACS["macOS (Intel)"], {"upgrade", "share", "fonts"}),
        "windows": ("Windows (x64)", "windows-2025", "x86_64-pc-windows-msvc", {"upgrade", "explorer"}),
        "linux": ("Linux (x64)", "ubuntu-24.04", "x86_64-unknown-linux-gnu", {"upgrade", "first-run"}),
    }
    matrix, packages = [], []
    for key, (name, runner, target, checks) in platforms.items():
        fresh = f"{key}-installed" in pending
        if fresh or f"{key}-package" in pending:
            pending.remove(f"{key}-installed" if fresh else f"{key}-package")
            package = dict(name=name, runner=runner, target=target)
            if fresh:
                package.update(fresh=True)
            if key == "apple":
                package.update(arch="arm64")
            elif key == "intel":
                package.update(arch="x86_64", jobs=2, timeout=300)
            elif key == "linux":
                package.update(runner="ubuntu-22.04")
            packages.append(package)
        selected = sorted(check for check in checks if f"{key}-{check}" in pending)
        if selected:
            pending.difference_update(f"{key}-{check}" for check in selected)
            matrix.append(dict(name=name, runner=runner, target=target, gaps=selected))
    require((matrix or packages) and not pending, "Unknown or empty acceptance set")
    inspection_source(message, packages, matrix)
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        if matrix:
            print("matrix=" + json.dumps({"include": matrix}), file=out)
        if packages:
            print("packages=" + json.dumps({"include": packages}), file=out)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print("Only outstanding acceptance checks. No full matrix or release.", file=out)
        for row in packages:
            scope = "fresh production identity (inspection only)" if row.get("fresh") else "test install + production inspection"
            if "inspect_run" in row:
                scope += f" using run {row['inspect_run']} at {row['inspect_revision']}"
            print(f"- {row['name']}: GPUI {scope}", file=out)
        for row in matrix:
            print(f"- {row['name']}: {', '.join(row['gaps'])}", file=out)


def required_pr_run():
    """A push to an open PR also runs native.yml through main's required CI.

    Only deduplicate the implicit branch retry for this exact commit. Explicit
    retry and gap requests always select their own checks as before.
    """
    branch = os.environ["GITHUB_REF_NAME"]
    sha = os.environ["GITHUB_SHA"]
    query = urlencode({"event": "pull_request", "branch": branch, "head_sha": sha})
    runs = json.loads(fetch(f"workflows/ci.yml/runs?{query}"))["workflow_runs"]
    for run in runs:
        if (run["path"] == ".github/workflows/ci.yml" and run["event"] == "pull_request"
                and run["head_sha"] == sha and run["head_branch"] == branch
                and (run.get("head_repository") or {}).get("full_name") == os.environ["GITHUB_REPOSITORY"]
                and run["conclusion"] not in ("cancelled", "skipped")
                and any(pr["base"]["ref"] == "main" and pr["head"]["sha"] == sha
                        for pr in run["pull_requests"])):
            return int(run["id"])
    return None


def main_window_jobs(source, jobs, requested):
    """Retry failed Mac windows from the main push directly underneath this fix."""
    # The checkout is shallow. Read the actual parent from the commit header,
    # not a trailer supplied by the author or a run number from another workflow.
    head = os.environ["GITHUB_SHA"]
    header = subprocess.check_output(["git", "cat-file", "commit", head]).split(b"\n\n", 1)[0]
    parents = re.findall(rb"^parent ([0-9a-f]{40})$", header, re.M)
    require(os.environ["GITHUB_REF_NAME"] == "codex/gpui-acceptance-20261214"
            and requested == {"windows"} and source["event"] == "push"
            and source["head_branch"] == "main" and source["path"] == ".github/workflows/ci.yml"
            and source["head_repository"]["full_name"] == os.environ["GITHUB_REPOSITORY"]
            and parents == [source["head_sha"].encode()], "Expected an immediate fix of the main push")
    selected = []
    for job in jobs:
        # Aggregates (including verify) and other platforms are not window tests.
        name = job["name"].removeprefix("GPUI / ")
        if name not in MACS or job["name"] != f"GPUI / {name}":
            continue
        if not any(s["name"] == WINDOW and s["conclusion"] == "failure" for s in job["steps"]):
            continue
        require(job["head_sha"] == source["head_sha"] and job["run_id"] == source["id"]
                and job["run_attempt"] == source["run_attempt"], "Unexpected window job")
        selected.append(dict(job, name=name))
    require(selected, "No failed Mac window step in the main push")
    return selected


def plan():
    # A trailer pins late failures to the original run even when another fix is already in CI.
    message = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())["head_commit"]["message"]
    if "GPUI-Gaps:" in message:
        return outstanding(message)
    match = re.search(r"^GPUI-Retry: ([0-9]+)((?: (?:windows|fixed|reader))*)$", message, re.M)
    if match:
        run = int(match[1])
        requested = set(match[2].split())
        source = json.loads(fetch(f"runs/{run}"))
    else:
        require("GPUI-Retry:" not in message, "Invalid GPUI-Retry trailer")
        pr_run = required_pr_run()
        if pr_run is not None:
            with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
                print(f"Required PR CI run {pr_run} owns the full native matrix for this commit. "
                      "See its verify job for the result. This selector ran no tests.", file=out)
            return
        query = urlencode({"branch": os.environ["GITHUB_REF_NAME"], "per_page": 20})
        runs = json.loads(fetch(f"workflows/native.yml/runs?{query}"))["workflow_runs"]
        previous = [r for r in runs if r["run_number"] < int(os.environ["GITHUB_RUN_NUMBER"])]
        require(previous, "No previous Native client run for this branch")
        source = max(previous, key=lambda r: r["run_number"])
        run, requested = source["id"], set()
    main_retry = match and source["path"] == ".github/workflows/ci.yml"
    if not main_retry:
        require(source["head_branch"] == os.environ["GITHUB_REF_NAME"]
                and source["head_repository"]["full_name"] == os.environ["GITHUB_REPOSITORY"]
                and source["path"] == ".github/workflows/native.yml"
                and source["head_sha"] != os.environ["GITHUB_SHA"]
                and source["run_number"] < int(os.environ["GITHUB_RUN_NUMBER"]), "Invalid source run")
    jobs = json.loads(fetch(f"runs/{run}/jobs?per_page=100"))
    require(jobs["total_count"] == len(jobs["jobs"]), "Incomplete job list")
    candidates = main_window_jobs(source, jobs["jobs"], requested) if main_retry else jobs["jobs"]
    matrix, selected = [], set()
    for job in candidates:
        failed = {s["name"] for s in job.get("steps", []) if s["conclusion"] == "failure"}
        if not failed and job["conclusion"] not in ("failure", "timed_out"):
            continue
        name = job["name"].removeprefix("Failed checks · ")
        require(name in MACS and failed and failed <= CHECKS.keys(),
                f"Unmapped failure in {name}: {sorted(failed)}. Inspect it before retrying.")
        runner, target = MACS[name]
        checks = {CHECKS[s] for s in failed}
        todo = checks & requested if requested else checks
        print(f"{name}: failed {sorted(checks)}, selected {sorted(todo)}, still open {sorted(checks - todo)}")
        if not todo:
            continue
        cases, targets = [], []
        if "windows" in todo:
            cases, targets = window_args(report(run, f"window-report-{target}", "window-report.json"))
        if "fixed" in todo:
            boxes = report(run, f"webkit-boxes-{target}", "boxes-fixed.json")
            require(any(boxes.values()), "Fixed reference did not fail")
            if FIXED in failed:
                live = report(run, f"webkit-boxes-{target}", "boxes-live.json")
                require(live and not any(live.values()), "Live comparison needs its own investigation")
        readers = reader_targets(job) if "reader" in todo else []
        matrix.append(dict(name=name, runner=runner, target=target, windows=bool(cases), cases=cases, targets=targets,
                           fixed="fixed" in todo, reader=bool(readers), reader_targets=readers))
        selected.update(todo)
    require(matrix and requested <= selected, "No matching prior failures. Refusing an empty or unverified retry.")
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        print("matrix=" + json.dumps({"include": matrix}), file=out)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print(f"Partial verification of run {run}. Other results belong to {source['head_sha'][:10]}.", file=out)
        for row in matrix:
            suites = (["fixed"] if row["fixed"] else []) + row["reader_targets"]
            print(f"- {row['name']}: {', '.join(row['cases'] + suites)}", file=out)


if __name__ == "__main__":
    plan()
