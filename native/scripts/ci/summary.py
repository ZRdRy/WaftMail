#!/usr/bin/env python3
"""The run's summary of all jobs, from each job's results (scripts/ci/results.sh, uploaded as
results-* artifacts) and the jobs' conclusions (jobs.json, from the GitHub API).

    usage: scripts/ci/summary.py <artifacts dir> <jobs.json>

Prints Markdown: one table for the native client's jobs, one for the desktop Rust tests, one
for the package jobs, the failed tests, the checks a runner could not do ("ci-skipped:" lines) of each job by step, the known failures, and each runner's reader comparison.
"""
import json
import sys
from pathlib import Path

STEPS = {"unit": "non-window tests", "window": "window tests", "known": "known failures",
         "webkit": "WebKit boxes", "gpui": "vendored GPUI tests", "desktop": "desktop tests", "credentials": "credential-store tests"}


def read(path):
    job = {"name": "", "counts": {}, "failed": {}, "known": [], "skipped": [], "outcome": {}}
    for line in path.read_text(encoding="utf-8").splitlines():
        cols = line.split("\t")
        kind = cols[0]
        if kind == "job":
            job["name"] = cols[1]
        elif kind == "counts":
            job["counts"][cols[1]] = tuple(int(c) for c in cols[2:6])
        elif kind == "failed":
            job["failed"].setdefault(cols[1], []).append(cols[2])
        elif kind == "known":
            job["known"].append((cols[2], cols[3]))
        elif kind == "skipped":
            job["skipped"].append((cols[1], cols[2], cols[3], cols[4]))
        elif kind == "outcome":
            job["outcome"][cols[1]] = cols[2]
    return job


def counts(job, step):
    if step not in job["counts"]:
        return "not run"
    passed, failed, ignored, _ = job["counts"][step]
    text = f"{passed} passed, {failed} failed"
    if ignored:
        text += f", {ignored} ignored"
    return f"**{text}**" if failed == 0 and passed > 0 else text


def known(job):
    if not job["known"]:
        return "none listed" if "known" in job["counts"] else "not run"
    still = sum(1 for state, _ in job["known"] if state == "still fails")
    now = len(job["known"]) - still
    return f"{still} still fail" + (f", {now} pass now" if now else "")


def main():
    artifacts, jobs_json = Path(sys.argv[1]), Path(sys.argv[2])
    jobs = json.loads(jobs_json.read_text())["jobs"]
    # A platform job and the native job use the same platform name. Their
    # status must never depend on the order returned by the jobs API.
    if any(j["name"].startswith("GPUI / ") for j in jobs):
        jobs = [j for j in jobs if j["name"].startswith("GPUI / ")]
    conclusions = {j["name"].removeprefix("GPUI / "): (j["conclusion"] or j["status"], j["html_url"])
                   for j in jobs}
    native, desktop, package, reader = [], [], [], []
    groups = {"desktop": desktop, "package": package, "reader": reader}
    for results in sorted(artifacts.glob("results-*/results.tsv")):
        job = read(results)
        job["dir"] = results.parent
        kind = results.parent.name.split("-", 2)[1]
        groups.get(kind, native).append(job)

    def link(job):
        conclusion, url = conclusions.get(job["name"], ("unknown", ""))
        return f"[{job['name']}]({url})" if url else job["name"], conclusion

    print("## All jobs\n")
    print("### Native client\n")
    print("| job | result | release build | release-binary check | non-window tests | window tests | known failures | vendored GPUI tests |")
    print("| --- | --- | --- | --- | --- | --- | --- | --- |")
    for job in native:
        name, conclusion = link(job)
        o = job["outcome"]
        print(f"| {name} | {conclusion} | {o.get('build', 'not run')} | {o.get('binary-check', 'not run')} | "
              f"{counts(job, 'unit')} | {counts(job, 'window')} | {known(job)} | {counts(job, 'gpui')} |")
    print("\n### Desktop Rust tests (src-tauri)\n")
    print("| job | result | tests | credential-store tests |")
    print("| --- | --- | --- | --- |")
    for job in desktop:
        name, conclusion = link(job)
        print(f"| {name} | {conclusion} | {counts(job, 'desktop')} | {counts(job, 'credentials')} |")
    if package:
        print("\n### Packages (CI builds, not releases)\n")
        print("| job | result | test package | install, start and uninstall | production package |")
        print("| --- | --- | --- | --- | --- |")
        for job in package:
            name, conclusion = link(job)
            o = job["outcome"]
            print(f"| {name} | {conclusion} | {o.get('test-package', 'not run')} | {o.get('install-smoke', 'not run')} | "
                  f"{o.get('production-package', 'not run')} |")
    # Jobs that left no results (cancelled, or failed before their tests).
    reported = {job["name"] for job in native + desktop + package + reader}
    missing = [n for n in conclusions if n not in reported and n != "All jobs"]
    if missing:
        print("\nNo results from: " + ", ".join(f"{n} ({conclusions[n][0]})" for n in missing))

    print("\n### Failed tests\n")
    any_failed = False
    for job in native + desktop:
        for step, tests in job["failed"].items():
            if step == "known":
                continue
            any_failed = True
            print(f"- {job['name']}, {STEPS.get(step, step)}: " + ", ".join(f"`{t}`" for t in tests))
    if not any_failed:
        print("None.")

    skipped = [(job, s) for job in native + desktop for s in job["skipped"]]
    if skipped:
        # Checks a test could not make on this runner; the test itself passed without them.
        print("\n### Not verified (the runner could not do these checks; not counted as passed)\n")
        for job, (step, test, check, reason) in skipped:
            print(f"- {job['name']}, {STEPS.get(step, step)}: `{test}` {check}: {reason}")

    print("\n### Known failures (scripts/ci/known-failures.txt; they run, but do not fail the job)\n")
    for job in native:
        for state, test in job["known"]:
            print(f"- {job['name']}: `{test}`: {state}")

    # Older runs kept compare.md with the native job. Show a single comparison
    # even if both artifact layouts are present.
    for job in reader or native:
        compare = job["dir"] / "compare.md"
        if reader:
            name, conclusion = link(job)
            print("\n### Reader samples against WebKit\n")
            print(f"{name} ({conclusion}) · Full-width comparison ({job['outcome'].get('full-width', 'not run')})\n")
        elif compare.exists():
            print(f"\n### Reader samples against WebKit ({job['name']})\n")
        if compare.exists():
            print("\n".join(compare.read_text(encoding="utf-8").splitlines()[2:]))


if __name__ == "__main__":
    main()
