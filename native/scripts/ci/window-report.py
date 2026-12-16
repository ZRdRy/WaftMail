#!/usr/bin/env python3
"""Publish registered tests, fixed driver milestones and numeric window measurements."""

import json
import os
from pathlib import Path
import re


# The Rust wrappers assert success and a PASS marker on one line. When a
# child fails, retain the last marker from its own libtest output section.
# Values in the JSON must come from this table, never from the child's text.
DRIVERS = {
    "the_palette_opens_finds_and_runs_like_the_app": ("[palette-check]", {
        "[palette-check] accounts ": "accounts",
        "[palette-check] scale entering ": "entrance",
        "[palette-check] shift-down:": "navigation",
        "[palette-check] Esc:": "escape",
        "[palette-check] 进入逐封处理:": "flow",
        "[palette-check] a hit from the flow:": "flow_hit",
        "[palette-check] 包裹 in ": "scoped_search",
        "[palette-check] 在全部账号中搜索:": "all_accounts_search",
        "[palette-check] a hit in another mailbox:": "other_account_hit",
        "[palette-check] 切换到 全部邮箱:": "all_accounts",
        "[palette-check] a hit on an older message, from 待办事项:": "older_hit",
        "[palette-check] 新手引导:": "tour",
    }),
    "ways_in_storage_and_review": ("[accounts-e2e]", {
        "[mail-e2e] 添加邮箱账号 opened by itself": "account_form",
        "[mail-e2e] the mailbox was added": "account_added",
        "[mail-e2e] the first sync finished": "initial_sync",
        "[mail-e2e] the sidebar's 添加邮箱 opened": "sidebar",
        "[accounts-e2e] the account popover opened": "popover",
        "[mail-e2e] ⌘K opened the palette": "palette",
        '[mail-e2e] "tjzh" highlights': "palette_match",
        "[mail-e2e] the palette's 添加新邮箱账号 opened": "palette_action",
        "[mail-e2e] Settings closed for it": "settings",
        "[mail-e2e] 管理 opened 本地存储": "storage",
        "[mail-e2e] 确认清理 freed the body": "body_cleanup",
        "[mail-e2e] 确认清理 removed the empty attachment": "attachment_cleanup",
        "[mail-e2e] 确认清理 found nothing": "empty_cleanup",
        "[mail-e2e] E archived it": "archive",
        "[accounts-e2e] to review:": "review",
        "[mail-e2e] 采用服务器状态 settled it": "review_resolved",
    }),
    "receive_only_is_stored_and_tagged": ("[accounts-e2e]", {
        "[accounts-e2e] 仅收信 ticked:": "receive_only",
        "[accounts-e2e] 测试收信连接 passed:": "imap_login",
        "[accounts-e2e] the 仅收信 mailbox is added now": "receive_only_saved",
        "[accounts-e2e] the 仅收信 mailbox was stored without an outgoing server and synced": "receive_only_synced",
        "[accounts-e2e] the mailbox added with 仅收信 clear kept its SMTP server": "outgoing_saved",
        "[accounts-e2e] Settings › 账号 tagged": "settings_tag",
    }),
    "the_first_run_shows_once": ("[first-run-e2e]", {
        "[first-run-e2e] welcome shown": "welcome",
        "[first-run-e2e] button after ": "hurried",
        "[first-run-e2e] reduced motion:": "reduced_motion",
        "[first-run-e2e] welcome done,": "account_form",
        "[first-run-e2e] tour started": "tour_started",
        "[first-run-e2e] tour finished": "tour_finished",
        "[first-run-e2e] replay skipped": "tour_replayed",
    }),
    "the_reader_asks_ai_about_selected_text": ("[ai-e2e]", {
        "[ai-e2e] the mail is listed (": "mail_listed",
        "[ai-e2e] the mail is shown (": "mail_shown",
        "[ai-e2e] the panel opened (": "panel_open",
        **{f"[ai-e2e] mark {mark}": mark for mark in (
            "explained", "context", "retried", "fixed", "stopped", "closed", "off",
            "layout", "grow", "reply-opened", "replied", "reply-stopped",
            "attachment-check", "redone", "redo-stopped", "polished", "polish-retried",
        )},
    }),
}

# Several waits share a single last_marker between opening the palette's
# account dialog and leaving Settings. Never include the toast or sync dump.
ACCOUNT_WAITS = {
    "关闭添加邮箱's tooltip shows": "close_tooltip_shown",
    "the first Escape closed the tooltip": "close_tooltip_dismissed",
    "the second Escape closed it": "account_dialog_closed",
    "⌘, opened Settings": "settings_opened",
    "Settings › 账号 shows": "accounts_page_shown",
    "Settings closed for it": "settings_closed",
    "the 仅收信 mailbox synced and its mail is listed": "receive_only_sync",
    "添加邮箱 added the second mailbox": "second_mailbox",
}

WAITS = {
    "[accounts-e2e]": ACCOUNT_WAITS,
    "[first-run-e2e]": {
        "the welcome scene": "welcome", "the 开始使用 button": "start_button",
        "the sky cleared": "welcome_closed", "添加邮箱账号": "account_form",
        "the account listed": "account_listed", "the tour": "tour",
        "the tour gone": "tour_closed", "the tour again": "replay",
        "the replay skipped": "replay_closed",
    },
    "[ai-e2e]": {
        "the mail is listed": "mail_listed", "the mail is shown": "mail_shown",
        "the panel opened": "panel_open", "the explanation finished": "explanation",
        "the typed question was answered": "answer", "the retry was answered": "retry",
        "the long mail is listed": "long_mail", "the picture mail is listed": "picture_mail",
    },
}


def report(lines):
    registry = Path(__file__).with_name("window-tests.txt").read_text(encoding="utf-8")
    tests = {}
    for line in registry.splitlines():
        if line.strip() and not line.lstrip().startswith("#"):
            target, name = line.split()
            tests[name] = target
    outcomes, panics = {}, {}
    drivers, current = {}, None
    counts = dict(passed=0, failed=0, ignored=0)
    result = {"counts": counts, "skipped": [], "other_skips": 0}
    for raw in lines:
        line = re.sub(r"\x1b\[[0-9;]*m", "", raw.strip())
        section = re.fullmatch(r"---- (\S+) stdout ----", line)
        if section:
            current = section[1] if section[1] in DRIVERS and section[1] in tests else None
        if current:
            prefix, markers = DRIVERS[current]
            info = drivers.setdefault(current, {})
            if current in panics:
                # Only the first line of the wrapper's assertion can carry its exit status.
                status = re.match(r"(exit status|exit code|signal): (-?\d{1,10})\b", line)
                if status:
                    info["signal" if status[1] == "signal" else "exit_code"] = int(status[2])
                current = None
            elif line.startswith(prefix + " FAIL:"):
                info["result"] = "timeout" if line.startswith(prefix + " FAIL: timed out") else "failed"
                timeout = prefix + " FAIL: timed out waiting for"
                if line.startswith(timeout):
                    wait = line[len(timeout):].lstrip(": ").partition(" (")[0]
                    stage = WAITS.get(prefix, {}).get(wait)
                    if stage:
                        info["failed_wait"] = stage
                elif line.startswith("[first-run-e2e] FAIL: the hurried scene took "):
                    info["failed_wait"] = "hurried_button"
            elif line == prefix + " PASS":
                info["result"] = "pass_marker"
            elif fetch := re.fullmatch(r"\[accounts-e2e\] FETCH requests (\d{1,10}) flushed (\d{1,10})", line):
                info["fetch_requests"], info["fetch_flushed"] = map(int, fetch.groups())
            elif polish := re.match(r"\[ai-e2e\] polished: (\d{1,10}) steps\b", line):
                info["polish_steps"] = int(polish[1])
            else:
                for marker, label in markers.items():
                    if line.startswith(marker):
                        info["last_marker"] = label
                        break
        test = re.fullmatch(r"test (\w+) \.\.\. (ok|FAILED|ignored)(?:, .*)?", line)
        if test and test[1] in tests:
            outcomes[test[1]] = test[2]
        # Only a line number in the registered test itself, never arbitrary
        # paths, stack traces or assertion text (which can include mail data).
        panic = re.fullmatch(
            r"thread '(\w+)'(?: \(\d+\))? panicked at apps/waftmail/tests/(\w+)\.rs:(\d+):\d+:",
            line.replace("\\", "/"))
        if panic and tests.get(panic[1]) == panic[2]:
            panics[panic[1]] = int(panic[3])
        summary = re.match(r"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored;", line)
        if summary:
            for key, value in zip(counts, summary.groups()):
                counts[key] += int(value)
        if line.startswith("ci-skipped: text_menu_e2e share_picker:"):
            result["skipped"].append("text_menu_e2e.share_picker")
        elif line.startswith("ci-skipped:"):
            result["other_skips"] += 1

        calendar = re.fullmatch(
            r"\[calendar-e2e\] date order ([MDY]{3}), parent key (\d)/2, window down (\d)/2, "
            r"picker down (\d)/2, action (\d)/2", line)
        if calendar and set(calendar[1]) == set("MDY"):
            result["calendar"] = dict(month_position=calendar[1].index("M") + 1,
                                      day_position=calendar[1].index("D") + 1,
                                      year_position=calendar[1].index("Y") + 1,
                                      parent_key=int(calendar[2]), window_down=int(calendar[3]),
                                      picker_down=int(calendar[4]), action=int(calendar[5]))
        images = re.fullmatch(
            r"\[images-e2e\] answers (\d+)/(\d+) -> (\d+)/(\d+), height "
            r"(\d+(?:\.\d+)?) -> (\d+(?:\.\d+)?)", line)
        if images:
            result["images"] = dict(requests=[int(images[2]), int(images[4])],
                                    answers=[int(images[1]), int(images[3])],
                                    heights=[float(images[5]), float(images[6])])
        reader = re.fullmatch(
            r"\[system-e2e\] reader (before|dock) (\[-?\d+(?:, -?\d+){5}\])", line)
        if reader:
            keys = ("x", "y", "width", "height", "scroll", "extent")
            result.setdefault("reader", {})[reader[1]] = dict(zip(keys, json.loads(reader[2])))
        dock = re.fullmatch(
            r"\[system-e2e\] Dock (\d+)x(\d+) painted (\d)/2, active \[(true|false), (true|false)\], "
            r"changed (\d+\.\d{2})%, 4x4 (\[(?:\[\d+(?:, \d+){3}\], ){3}\[\d+(?:, \d+){3}\]\])", line)
        if dock:
            grid = json.loads(dock[7])
            result["dock"] = dict(width=int(dock[1]), height=int(dock[2]), painted=int(dock[3]),
                                  active=[int(dock[4] == "true"), int(dock[5] == "true")],
                                  changed_pct=float(dock[6]), grid=grid,
                                  changed_pixels=sum(map(sum, grid)))

    for status, key in [("ok", "passed"), ("FAILED", "failed"), ("ignored", "ignored")]:
        result[key] = sorted(name for name, outcome in outcomes.items() if outcome == status)
    result["failed_at_line"] = {name: panics[name] for name in result["failed"] if name in panics}
    result["failed_drivers"] = {name: drivers[name] for name in result["failed"] if drivers.get(name)}
    # Includes platform-specific and interrupted tests. Missing results are never a pass.
    result["not_reported"] = sorted(tests.keys() - outcomes.keys())
    return result


if __name__ == "__main__":
    directory = Path(os.environ["RESULTS"])
    with (directory / "window.log").open(encoding="utf-8", errors="replace") as log:
        summary = report(log)
    (directory / "window-report.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
