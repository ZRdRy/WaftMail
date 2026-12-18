"""Select exact regressions from verified workflow results. No shell commands from commits."""
from datetime import datetime, timedelta
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
from urllib.parse import urlencode
import zipfile

import failed_units
import mail_ui
import reader_report

ACCEPTANCE = "codex/gpui-acceptance-20261214"
PR_RETRY = "GPUI-PR-Retry:"
MACS = {
    "macOS (Apple silicon)": ("macos-26", "aarch64-apple-darwin"),
    "macOS (Intel)": ("macos-26-intel", "x86_64-apple-darwin"),
}
PLATFORMS = {
    **MACS,
    "Windows (x64)": ("windows-2025", "x86_64-pc-windows-msvc"),
    "Linux (x64)": ("ubuntu-24.04", "x86_64-unknown-linux-gnu"),
}
PLATFORM_KEYS = {"macOS (Apple silicon)": "apple", "macOS (Intel)": "intel",
                 "Windows (x64)": "windows", "Linux (x64)": "linux"}
WINDOW = "Window tests"
UNIT = "Test the mail core, reader, editor and app"
FIXED = "Require both WebKit layout comparisons for GPUI acceptance"
READER = "Verify selection, quoted history and fitted mail with this Mac's WebKit"
MAIL_UI_STEP = "Verify mail certificate diagnostics, reply quoting, address entry and AI drafts"
MAIL_UI_PATHS = (".github/scripts/run-ui-test.mjs", "tests/browser/engines.mjs")
CHECKS = {WINDOW: "windows", UNIT: "unit", FIXED: "fixed", "Fixed WebKit boxes": "fixed", READER: "reader"}
TEST_PACKAGE = {"Build and bundle the test flavour", "Install, start and uninstall the test flavour"}
PRODUCTION_PACKAGE = "Build, bundle and inspect the production flavour"
SELECTOR_FILES = {
    ".github/workflows/native.yml", "native/scripts/ci/failed-checks.py",
    "native/scripts/ci/test_failed_checks.py", "native/scripts/ci/failed_units.py",
    "native/scripts/ci/test_failed_units.py", "native/scripts/ci/mail_ui.py",
    "docs/native-rewrite/09-gpui-acceptance.md",
}
# Only used to suppress implicit retries on a push. These changes cannot
# serve as an intervening selector deployment for a main regression.
CI_FILES = SELECTOR_FILES | {
    ".github/workflows/ci.yml", "native/scripts/ci/test_failed_window_evidence.py",
    "native/scripts/ci/test_failed_pr.py", "native/scripts/ci/reader_report.py",
    "native/scripts/ci/test_failed_reader.py", "native/scripts/ci/summary.py",
    "native/scripts/ci/test-lists.sh",
    "native/scripts/ci/window-report.py", "native/scripts/ci/test_failed_workflow.py",
}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def fetch(path):
    return subprocess.check_output(["gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/{path}"])


def report(run, artifact, filename, job):
    items = json.loads(fetch(f"runs/{run}/artifacts?name={artifact}"))["artifacts"]
    require(len(items) == 1 and items[0]["name"] == artifact and not items[0]["expired"],
            f"Missing report {artifact}")
    origin = items[0]["workflow_run"]
    require(origin["id"] == run and origin["head_sha"] == job["head_sha"]
            and items[0]["created_at"] >= job["started_at"], "Stale or unrelated report")
    content = fetch(f"artifacts/{int(items[0]['id'])}/zip")
    require(items[0].get("digest") == "sha256:" + hashlib.sha256(content).hexdigest(),
            f"Unverified artifact {artifact}")
    with zipfile.ZipFile(io.BytesIO(content)) as archive:
        require(archive.namelist().count(filename) == 1, "Missing or duplicate report")
        require(archive.getinfo(filename).file_size < 1024 * 1024, "Unexpected report size")
        return json.loads(archive.read(filename))


def window_args(data, name):
    tests = {}
    for line in Path(__file__).with_name("window-tests.txt").read_text().splitlines():
        if line.strip() and not line.lstrip().startswith("#"):
            target, case = line.split()
            require(case not in tests and re.fullmatch(r"\w+", target) and re.fullmatch(r"\w+", case),
                    "Invalid window registry")
            tests[case] = target
    cases = sorted(set(data["failed"]))
    require(cases and len(cases) == len(data["failed"]) == data["counts"]["failed"]
            and set(cases) <= tests.keys() and not set(cases).intersection(data["passed"] + data["ignored"]),
            "Missing or unregistered window failures")
    require(name != "macOS (Intel)" or "share_picker_opens_and_dismisses" not in cases,
            "The system picker is paused on the hosted Intel runner")
    return cases, sorted({tests[case] for case in cases})


def reader_targets(job):
    # Cargo runs three independent binaries in one step. Take only its explicit
    # rerun hints, never execute commands from a log or put the log in an artifact.
    require(job["status"] == "completed", "Reader job log is not available yet")
    # Cargo emits ANSI sequences. Keep gh's output in a pipe, never a terminal.
    path = f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/jobs/{int(job['id'])}/logs"
    raw = subprocess.check_output(["gh", "api", "--allow-escape-sequences", path]).decode("utf-8", errors="replace")
    log = re.sub(r"\x1b\[[0-9;]*m", "", raw)
    # The ordinary test step also runs these binaries. Only accept Cargo's
    # diagnostics from the dynamic WebKit step, including its targeted form.
    groups = re.split(r"(?m)^[0-9T:.Z-]+ ##\[group\]Run ", log)
    steps = [part for part in groups[1:] if part.startswith((
        "bash scripts/ci/check-reader-actions.sh", 'read -ra targets <<< "$READER_TARGETS"'))]
    require(len(steps) == 1, "Could not isolate the WebKit reader step")
    log = steps[0]
    failed = set(re.findall(
        r"test failed, to rerun pass `-p waftmail-mail-html --test (reader_actions|webkit_selection|wide_mail)`",
        log))
    require(failed, "No failed reader test binary identified. Inspect the recording or build failure.")
    return sorted(failed)


def package_row(name):
    runner, target = PLATFORMS[name]
    row = dict(name=name, runner=runner, target=target)
    if name == "macOS (Apple silicon)":
        row.update(arch="arm64")
    elif name == "macOS (Intel)":
        row.update(arch="x86_64", jobs=2, timeout=300)
    elif name == "Linux (x64)":
        row.update(runner="ubuntu-22.04")
    return row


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
            package = package_row(name)
            if fresh:
                package.update(fresh=True)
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

    A required run for the same commit owns the checks. Do not race it
    with another copy of the selected cases.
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


def read_commit(sha):
    require(re.fullmatch(r"[0-9a-f]{40}", sha), "Expected a full commit ID")
    raw = subprocess.check_output(["git", "cat-file", "commit", sha])
    header, _, message = raw.partition(b"\n\n")
    parents = re.findall(rb"^parent ([0-9a-f]{40})$", header, re.M)
    tree = re.search(rb"^tree ([0-9a-f]{40})$", header, re.M)
    require(tree, "Missing commit tree")
    return tree[1], [parent.decode() for parent in parents], message.decode(errors="replace")


def commit_info(sha):
    return read_commit(sha)[:2]


def changed_paths(parent, head):
    files = subprocess.check_output(["git", "diff", "--name-only", "--no-renames", "-z", parent, head])
    return set(files.decode().rstrip("\0").split("\0"))


def selector_only(head, allowed=SELECTOR_FILES):
    """A change confined to the selector runs its own CI tests, never an unrelated old case."""
    _, parents = commit_info(head)
    if len(parents) != 1:
        return False
    paths = changed_paths(parents[0], head)
    return bool(paths and paths <= allowed)


def check_main_parent(source, requested):
    require(os.environ["GITHUB_REF_NAME"] == "codex/gpui-acceptance-20261214"
            and requested and all(item.partition("@")[0] != "fixed" for item in requested)
            and source["event"] == "push" and source["head_branch"] == "main",
            "Expected an explicit regression of a main push")
    # A CI-only change may have installed this selector on the acceptance
    # branch. Never cross a merge or an intervening product change.
    tree, parents = commit_info(os.environ["GITHUB_SHA"])
    require(len(parents) == 1, "Expected one parent for the fix")
    parent_tree, base = commit_info(parents[0])
    if requested == {"mail-ui@apple"}:
        require(tree != parent_tree and parents == [source["head_sha"]],
                "Expected a mail UI fix directly on the verified main revision")
        # Compare blob IDs without fetching file contents into the sparse checkout.
        changes = subprocess.check_output([
            "git", "diff", "--raw", "--no-abbrev", "--no-renames", "--diff-filter=M",
            parents[0], os.environ["GITHUB_SHA"], "--", *MAIL_UI_PATHS,
        ])
        require(any(old != new for _, _, old, new, _, _ in map(bytes.split, changes.splitlines())),
                "Expected a change to the mail UI runner or browser engine")
        return
    require(tree != parent_tree and (parents == [source["head_sha"]] or
            (base == [source["head_sha"]] and selector_only(parents[0]))),
            "Expected a changed fix directly on the verified main revision")


def select_mail_ui(source, jobs):
    """Only the platform job can establish a Chromium timeout, never a GPUI job."""
    matches = [job for job in jobs if job["name"] == "macOS (Apple silicon)"]
    require(len(matches) == 1, "Expected one Apple silicon platform job")
    job = matches[0]
    require(job["head_sha"] == source["head_sha"] and job["run_id"] == source["id"]
            and job["run_attempt"] == source["run_attempt"], "Unexpected mail UI job or attempt")
    steps = [step for step in job.get("steps", []) if step["name"] == MAIL_UI_STEP]
    require(len(steps) == 1, "Expected one mail UI step")
    step = steps[0]
    require(all(item.get("status") == "completed" and item.get("conclusion") in ("cancelled", "timed_out")
                for item in (job, step)), "Expected the cancelled mail UI step and platform job")
    try:
        started, finished, step_start, step_end = (
            datetime.strptime(item[key], "%Y-%m-%dT%H:%M:%SZ")
            for item in (job, step) for key in ("started_at", "completed_at")
        )
    except (KeyError, TypeError, ValueError):
        raise SystemExit("Missing or invalid mail UI timestamps") from None
    # Exclude superseded runs. The step must occupy most of the 55-minute
    # platform budget and end with the job, apart from runner cleanup.
    require(started <= step_start and finished - started >= timedelta(minutes=55)
            and step_end - step_start >= timedelta(minutes=50)
            and timedelta() <= finished - step_end <= timedelta(minutes=1),
            "No evidence of a mail UI step exhausting the platform timeout")
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        print("mail_ui_apple=true", file=out)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print(f"Run {source['id']}, job {job['id']}: Apple silicon Chromium mail interactions only. "
              "Skipped steps and other jobs remain unverified.", file=out)


def recheck_mail_tap(source, jobs):
    """A count-only correction can reuse the direct parent's complete browser evidence."""
    head = os.environ["GITHUB_SHA"]
    require(source["event"] == "push" and source["path"] == ".github/workflows/native.yml"
            and source["head_branch"] == "codex/gpui-acceptance-20261214"
            and source["status"] == "completed" and source["conclusion"] == "failure"
            and commit_info(head)[1] == [source["head_sha"]] and selector_only(head),
            "Expected a CI-only correction directly on the failed mail check")
    bad = [j for j in jobs if j["conclusion"] not in ("success", "skipped")]
    require(len(bad) == 1 and bad[0]["name"] == "Failed checks · Chromium mail interactions (Apple silicon)",
            "Expected only one failed Chromium job")
    job = bad[0]
    require(job["run_id"] == source["id"] and job["run_attempt"] == source["run_attempt"]
            and job["head_sha"] == source["head_sha"] and job["conclusion"] == "failure"
            and [(s["name"], s["conclusion"]) for s in job["steps"]
                 if s["conclusion"] not in ("success", "skipped")] == [(MAIL_UI_STEP, "failure")],
            "Unexpected Chromium failure or attempt")
    path = f"repos/{os.environ['GITHUB_REPOSITORY']}/actions/jobs/{int(job['id'])}/logs"
    # GitHub-hosted selector only. Do not emit or publish the job log.
    log = Path("native/target/rc050") / f"main050-{int(job['id'])}.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    with log.open("xb") as out:
        subprocess.run(["gh", "api", "--allow-escape-sequences", path], stdout=out, check=True)
    result = mail_ui.recheck(log.read_text(errors="replace"))
    summary = f"Run {source['id']}, job {job['id']}. Rechecked existing TAP only. {result}"
    print(summary)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print(summary, file=out)


def request(message):
    if "GPUI-Retry:" not in message:
        return None, set()
    match = re.fullmatch(
        r"GPUI-Retry: ([1-9][0-9]*)( mail-(?:ui|tap)@apple|"
        r"(?: (?:windows|unit|reader|fixed|package)(?:@(?:apple|intel|windows|linux))?)*)",
        message.rstrip().splitlines()[-1])
    require(match and message.count("GPUI-Retry:") == 1 and "GPUI-Inspect:" not in message,
            "Expected a single GPUI-Retry trailer on the last line")
    items = match[2].split()
    require(len(items) == len(set(items)) and not any(
        "@" in item and item.split("@")[0] in items for item in items), "Duplicate or overlapping requests")
    return int(match[1]), set(items)


def can_have_failures(item):
    """A new push may cancel an in-flight PR run after the failed step."""
    return ((item["status"] == "completed" and item["conclusion"] in ("failure", "cancelled", "timed_out"))
            or (item["status"] == "in_progress" and item["conclusion"] is None))


def pr_request(message):
    match = re.fullmatch(
        r"GPUI-PR-Retry: ([1-9][0-9]*)((?: (?:windows|unit|reader|package)@(?:apple|intel|windows|linux))+)",
        message.rstrip("\r\n").split("\n")[-1])
    require(match and message.count(PR_RETRY) == 1 and not any(
        tag in message for tag in ("GPUI-Retry:", "GPUI-Gaps:", "GPUI-Inspect:")),
        "Expected only GPUI-PR-Retry with explicit suite@platform entries on the last line")
    items = match[2].split()
    require(len(items) == len(set(items)), "Duplicate PR retry")
    return int(match[1]), set(items)


def pr_source(pr, run, revision, before_number):
    repo = os.environ["GITHUB_REPOSITORY"]
    source = json.loads(fetch(f"runs/{run}"))
    require(source["id"] == run and source["run_number"] < before_number
            and source["path"] == ".github/workflows/ci.yml" and source["event"] == "pull_request"
            and source["repository"]["full_name"] == repo
            and (source.get("head_repository") or {}).get("full_name") == repo
            and source["repository"].get("id") == source["head_repository"].get("id") == pr["head"]["repo"]["id"]
            and pr["head"]["repo"]["id"] == pr["base"]["repo"]["id"]
            and source["head_branch"] == ACCEPTANCE and source["head_sha"] == revision and can_have_failures(source),
            "Expected prior PR CI for the fix's direct parent")
    matches = [old for old in source["pull_requests"] if old["number"] == pr["number"]]
    require(len(matches) == 1, "Expected the same PR")
    old = matches[0]
    # Actions can return the live PR head here after synchronize. Only the
    # run's own head_sha above can identify the failed commit and its reports.
    require(old["head"]["sha"] in (revision, pr["head"]["sha"]), "Unrelated linked PR head")
    require(old["base"]["sha"] == pr["base"]["sha"], "PR base revision changed")
    require(all(old[key]["ref"] == pr[key]["ref"] and old[key]["repo"]["id"] == pr[key]["repo"]["id"]
                for key in ("head", "base")), "PR branches or repositories changed")
    return source


PR_SELECTOR = "PR fix / Identify previously failed checks"


def run_jobs(run):
    listing = json.loads(fetch(f"runs/{run}/jobs?per_page=100"))
    require(listing["total_count"] == len(listing["jobs"]), "Incomplete job list")
    return listing["jobs"]


def verified_tree(run):
    commit = run.get("head_commit") or {}
    tree = commit.get("tree_id") or ""
    require(commit.get("id") == run["head_sha"] and re.fullmatch(r"[0-9a-f]{40}", tree),
            "Missing source commit or tree")
    return tree.encode()


def interrupted_request(pr, blocked, jobs, items):
    """A selector repair may resume one unstarted request, without crossing a product edit."""
    fix = blocked["head_sha"]
    paths = changed_paths(fix, pr["head"]["sha"])
    script = "native/scripts/ci/failed-checks.py"
    require(script in paths and paths <= {script, "native/scripts/ci/test_failed_pr.py"},
            "Expected only a retry selector fix and its tests")
    require(blocked["status"] == "completed" and blocked["conclusion"] == "failure"
            and all(j["head_sha"] == fix and j["run_id"] == blocked["id"]
                    and j["run_attempt"] == blocked["run_attempt"] and j["status"] == "completed" for j in jobs),
            "Incomplete or unrelated selector attempt")
    ran = [j for j in jobs if j["conclusion"] != "skipped"]
    require(len(ran) == 3 and all(j["conclusion"] == "failure" for j in ran)
            and {j["name"] for j in ran} == {PR_SELECTOR, "PR fix / Confirm requested coverage", "verify"},
            "The failed run must have stopped before any product job")
    steps = next(j["steps"] for j in ran if j["name"] == PR_SELECTOR)
    require([s["name"] for s in steps if s["conclusion"] == "failure"] == [f"Run python3 {script}"]
            and all(s["status"] == "completed" for s in steps)
            and [s["conclusion"] for s in steps if s["name"] == "Check retry selection on synthetic failures"] == ["success"],
            "Expected a selector failure after successful self-checks")
    tree, parents, message = read_commit(fix)
    run, original = pr_request(message)
    require(len(parents) == 1 and tree == verified_tree(blocked) and original == items,
            "Product fix revision or requested checks changed")
    source = pr_source(pr, run, parents[0], blocked["run_number"])
    # The parent object can be outside checkout's shallow boundary. The raw
    # fix commit still names its parent and Actions supplies the parent's tree.
    require(verified_tree(source) != tree, "No product fix on the failed revision")
    print(f"Verified interrupted selection in run {blocked['id']}. Reading failed checks from run {run}.")
    return source


def select_pr(event):
    """Read only the actual PR head, never GitHub's generated merge message."""
    if os.environ["GITHUB_EVENT_NAME"] != "pull_request" or event["action"] != "synchronize":
        return False
    pr = event["pull_request"]
    head, base = pr["head"], pr["base"]
    repo = os.environ["GITHUB_REPOSITORY"]
    if (head["ref"] != ACCEPTANCE or base["ref"] != "main"
            or any((side.get("repo") or {}).get("full_name") != repo for side in (head, base))):
        return False
    tree, parents, message = read_commit(head["sha"])
    if PR_RETRY not in message:
        return False
    run, items = pr_request(message)
    require(len(parents) == 1 and event.get("before") == parents[0] and event.get("after") == head["sha"]
            and tree != commit_info(parents[0])[0], "Expected one changed fix in this PR update")
    source = pr_source(pr, run, parents[0], int(os.environ["GITHUB_RUN_NUMBER"]))
    jobs = run_jobs(run)
    if any(j["name"] == PR_SELECTOR and j["conclusion"] == "failure" for j in jobs):
        source = interrupted_request(pr, source, jobs, items)
        jobs = run_jobs(source["id"])
    select_failures(source, items, pr_probe=True, jobs=jobs)
    return True


def launch_check(run):
    """Compare an actual main binary with a direct fix, without inventing a failed CI job."""
    head = os.environ["GITHUB_SHA"]
    repo = os.environ["GITHUB_REPOSITORY"]
    require(os.environ["GITHUB_REF_NAME"] == ACCEPTANCE and os.environ["GITHUB_EVENT_NAME"] == "push"
            and repo == "peng2132/WaftMail", "Launch checks require the acceptance branch")
    source = json.loads(fetch(f"runs/{run}"))
    parent = source["head_sha"]
    require(source["id"] == run and source["event"] == "push" and source["head_branch"] == "main"
            and source["path"] == ".github/workflows/ci.yml" and source["conclusion"] == "success"
            and source["head_repository"]["full_name"] == repo and commit_info(head)[1] == [parent],
            "Expected a direct child of successful main CI")
    changed = changed_paths(parent, head)
    product = {"native/apps/waftmail/src/main.rs", "native/apps/waftmail/src/system/single_instance.rs"}
    require(changed & product and "native/apps/waftmail/tests/system_e2e.rs" in changed
            and changed <= product | {"native/apps/waftmail/tests/system_e2e.rs", "native/scripts/ci/window-tests.txt",
                                      "native/scripts/ci/check-locked-start.py", ".github/workflows/native.yml",
                                      "native/scripts/ci/failed-checks.py", "native/scripts/ci/test_failed_checks.py"},
            "Expected an isolated launch fix and its regression case")
    runner, target = PLATFORMS["Linux (x64)"]
    name = f"waftmail-native-{target}"
    items = json.loads(fetch(f"runs/{run}/artifacts?name={name}"))["artifacts"]
    require(len(items) == 1 and items[0]["name"] == name and not items[0]["expired"], "Missing launch baseline")
    item = items[0]
    origin = item["workflow_run"]
    require(origin["id"] == run and origin["head_sha"] == parent and origin["head_branch"] == "main"
            and origin["head_repository_id"] == origin["repository_id"]
            and type(item["id"]) is int and item["id"] > 0
            and re.fullmatch(r"sha256:[0-9a-f]{64}", item["digest"]), "Unverified launch baseline")
    cases = ["a_busy_profile_without_a_listener_is_not_opened_again",
             "a_second_launch_on_the_same_data_directory_hands_over_to_the_first"]
    units = ["system::single_instance::tests::" + case for case in (
        "a_second_claim_on_the_same_folder_is_handed_to_the_first",
        "a_failed_address_publish_does_not_release_the_data_lock", "a_lock_file_error_stops_the_claim")]
    row = dict(name="Linux (x64)", runner=runner, target=target, launch_artifact=str(item["id"]),
               launch_digest=item["digest"], windows=True, targets=["system_e2e"], cases=cases, unit=True,
               units=[dict(package="waftmail-native", target="bin", cases=units)])
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        print("matrix=" + json.dumps({"include": [row]}), file=out)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print(f"Duplicate launch only, Linux. Main binary from {run}. No PR or release coverage.", file=out)


def plan():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    if os.environ.get("GPUI_PR_PROBE") == "true":
        requested = select_pr(event)
        with open(os.environ["GITHUB_OUTPUT"], "a") as out:
            print("requested=" + str(requested).lower(), file=out)
        return
    message = event["head_commit"]["message"]
    if "GPUI-Launch-Check:" in message:
        match = re.fullmatch(r"GPUI-Launch-Check: ([1-9][0-9]*)", message.rstrip().splitlines()[-1])
        require(match and message.count("GPUI-Launch-Check:") == 1 and not any(
            tag in message for tag in (PR_RETRY, "GPUI-Retry:", "GPUI-Gaps:", "GPUI-Inspect:")),
            "Expected a single launch check on the last line")
        require(required_pr_run() is None, "PR CI already owns this commit")
        return launch_check(int(match[1]))
    if PR_RETRY in message:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
            print("Only PR CI can process GPUI-PR-Retry. No push retries selected.", file=out)
        return
    if "GPUI-Gaps:" in message:
        return outstanding(message)
    run, requested = request(message)
    pr_run = required_pr_run()
    if pr_run is not None:
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
            print(f"Required PR CI run {pr_run} owns the full native matrix for this commit. "
                  "See its verify job for the result. This selector ran no tests.", file=out)
        return
    if run is not None:
        source = json.loads(fetch(f"runs/{run}"))
    else:
        require("GPUI-Inspect:" not in message, "GPUI-Inspect needs an installed check")
        allowed = CI_FILES if os.environ["GITHUB_REF_NAME"] == ACCEPTANCE else SELECTOR_FILES
        if selector_only(os.environ["GITHUB_SHA"], allowed):
            with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
                print("CI-only change. Offline selector tests only, no product coverage.", file=out)
            return
        query = urlencode({"branch": os.environ["GITHUB_REF_NAME"], "per_page": 20})
        runs = json.loads(fetch(f"workflows/native.yml/runs?{query}"))["workflow_runs"]
        previous = [r for r in runs if r["run_number"] < int(os.environ["GITHUB_RUN_NUMBER"])]
        require(previous, "No previous Native client run for this branch")
        source = max(previous, key=lambda r: r["run_number"])
        run = source["id"]
    require(source["id"] == run and source["head_sha"] != os.environ["GITHUB_SHA"]
            and (source.get("head_repository") or {}).get("full_name") == os.environ["GITHUB_REPOSITORY"],
            "Unrelated source run")
    main_retry = source["path"] == ".github/workflows/ci.yml"
    require(main_retry or requested != {"mail-ui@apple"}, "Mail UI requires a main CI push")
    require(not main_retry or requested != {"mail-tap@apple"}, "TAP requires a targeted run")
    if main_retry:
        check_main_parent(source, requested)
    else:
        require(source["head_branch"] == os.environ["GITHUB_REF_NAME"]
                and source["path"] == ".github/workflows/native.yml"
                and source["run_number"] < int(os.environ["GITHUB_RUN_NUMBER"]), "Invalid source run")
    select_failures(source, requested)


def select_failures(source, requested, *, pr_probe=False, jobs=None):
    run = source["id"]
    ci = source["path"] == ".github/workflows/ci.yml"
    if jobs is None:
        jobs = run_jobs(run)
    if requested == {"mail-tap@apple"}:
        return recheck_mail_tap(source, jobs)
    if requested == {"mail-ui@apple"}:
        return select_mail_ui(source, jobs)
    matrix, packages, selected, pending = [], [], set(), []
    for job in jobs:
        failed = {s["name"] for s in job.get("steps", []) if s["conclusion"] == "failure"}
        if not failed and job["conclusion"] not in ("failure", "timed_out"):
            continue
        # Match the called workflow's exact display names. Plain platform
        # jobs, aggregate results and verify cannot select a GPUI runner.
        title = job["name"]
        retry = pr_probe and title.startswith("PR fix / ")
        if retry:
            package = re.fullmatch(r"PR fix / GPUI installer \((.+)\)", title)
            name = package[1] if package else title.removeprefix("PR fix / Failed checks · ")
        elif ci:
            if not title.startswith("GPUI / "):
                continue
            package = re.fullmatch(r"GPUI / Package \((.+)\)", title)
            name = package[1] if package else title.removeprefix("GPUI / ")
        else:
            package = re.fullmatch(r"(?:Package|GPUI installer) \((.+)\)", title)
            name = package[1] if package else title.removeprefix("Failed checks · ")
        if name not in PLATFORMS and (ci or requested):
            continue
        require(name in PLATFORMS and job["head_sha"] == source["head_sha"] and job["run_id"] == run
                and job["run_attempt"] == source["run_attempt"], "Unexpected source job or attempt")
        if package:
            checks = {"package"} if failed & (TEST_PACKAGE | {PRODUCTION_PACKAGE}) else set()
            unmapped = failed - TEST_PACKAGE - {PRODUCTION_PACKAGE}
            if pr_probe:
                # A failed build can leave its own upload without a file.
                # Retry that pair together. An upload by itself cannot
                # authorize a new build, nor can one flavour mask the other.
                if "Build and bundle the test flavour" in failed:
                    unmapped.discard("Upload test package")
                if PRODUCTION_PACKAGE in failed:
                    unmapped.discard("Upload production inspection package")
        else:
            checks = {CHECKS[s] for s in failed if s in CHECKS}
            unmapped = failed - ({WINDOW, UNIT, READER} if pr_probe else CHECKS.keys())
            if ci:
                checks.discard("fixed")
        if not requested:
            require(checks and not package and failed <= CHECKS.keys(),
                    f"Unmapped failure in {name}. Inspect it before retrying.")
        key = PLATFORM_KEYS[name]
        todo = {check for check in checks if not requested or check in requested or f"{check}@{key}" in requested}
        print(f"{name}: failed {sorted(checks)}, selected {sorted(todo)}")
        if unmapped or checks - todo or not failed:
            pending.append(f"{name} job {int(job['id'])}: additional failures outside this selection")
        if not todo:
            continue
        if pr_probe:
            evidence = [s for s in job["steps"] if s["name"] in failed]
            require(can_have_failures(job) and not unmapped and len(failed) == len(evidence)
                    and all(s.get("status") == "completed" for s in evidence),
                    "Unexpected or incomplete PR failure")
        for check in todo:
            selected.add(check if check in requested else f"{check}@{key}")
        if package:
            packages.append(dict(package_row(name), test_only=PRODUCTION_PACKAGE not in failed,
                                 production_only=not bool(failed & TEST_PACKAGE)))
            continue
        runner, target = PLATFORMS[name]
        require(name in MACS or not todo & {"reader", "fixed"}, "WebKit requires a Mac")
        prefix = "pr-fix-" if retry else ""
        cases, targets, units = [], [], []
        if "windows" in todo:
            cases, targets = window_args(report(run, f"{prefix}window-report-{target}", "window-report.json", job), name)
        if "unit" in todo:
            units = failed_units.validated(report(run, f"{prefix}unit-failures-{target}", "unit-failures.json", job))
            require(units, "No failing Rust cases identified")
        if "fixed" in todo:
            boxes = report(run, f"webkit-boxes-{target}", "boxes-fixed.json", job)
            require(any(boxes.values()), "Fixed reference did not fail")
            if FIXED in failed:
                live = report(run, f"webkit-boxes-{target}", "boxes-live.json", job)
                require(live and not any(live.values()), "Live comparison needs its own investigation")
        readers = []
        if "reader" in todo:
            if pr_probe:
                data = report(run, f"{prefix}reader-failures-{target}", "reader-failures.json", job)
                readers = reader_report.validated(data)
            else:
                readers = reader_targets(job)
        matrix.append(dict(name=name, runner=runner, target=target, windows=bool(cases), cases=cases, targets=targets,
                           unit=bool(units), units=units, fixed="fixed" in todo,
                           reader=bool(readers), reader_targets=readers))
    require((matrix or packages) and requested <= selected, "No matching prior failures. Refusing an unverified retry.")
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        for label, rows in (("matrix", matrix), ("packages", packages)):
            if rows:
                require(len({row["target"] for row in rows}) == len(rows), "Duplicate platform in retry")
                print(label + "=" + json.dumps({"include": rows}), file=out)
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
        print(f"Partial verification of run {run}. Other results belong to {source['head_sha'][:10]}.", file=out)
        for item in pending:
            print(f"- Unverified: {item}", file=out)
        for row in matrix:
            suites = (["fixed"] if row["fixed"] else []) + row["reader_targets"]
            if row["units"]:
                suites.append(f"Rust: {len(row['units'])} failed targets")
            print(f"- {row['name']}: {', '.join(row['cases'] + suites)}", file=out)
        for row in packages:
            kinds = (["test"] if not row["production_only"] else []) + (["inspection"] if not row["test_only"] else [])
            print(f"- {row['name']}: {', '.join(kinds)} package", file=out)


if __name__ == "__main__":
    plan()
