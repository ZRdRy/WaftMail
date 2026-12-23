#!/usr/bin/env python3
"""Publish registered tests, fixed driver milestones and numeric window measurements."""

import json
import os
from pathlib import Path
import re


# The Rust wrappers assert success and a PASS marker on one line. When a
# child fails, retain the last marker from its own libtest output section.
# Values in the JSON must come from this table, never from the child's text.
# The menu wrapper drains stdout and stderr separately. Record each observed
# milestone independently, never infer ordering across the two streams.
MENU_MARKERS = {
    "[text-menu] synthetic mailbox with sync and sending off: true": "isolated",
    "[text-menu] opening a menu to choose Share…": "share_menu",
    "[text-menu] share on press: fixture_match=true selected=0..10": "selection_on_press",
    "[text-menu] share menu tracking in ": "tracking",
    "[text-menu] share menu closed after ": "closed",
    "[text-menu] share action after tracking": "action",
    "[text-menu] share picker requested at selection": "requested",
    "[text-menu] share picker on main run loop": "main_run_loop",
    "[text-menu] share picker initialized; presenting": "presenting",
    "[text-menu] share picker presentation returned": "returned",
    '[text-menu] field share: "HELLOworld" 0..10': "selection_after_action",
    "[text-menu] share picker dismissed": "dismissed",
    "[text-menu] timeout main_thread_unidentified": "main_thread_unidentified",
}
DRIVERS = {
    "ai_settings_save_test_and_keep_keys_as_the_app_does": ("settings-ai-e2e:", {
        "settings-ai-e2e: opened:": "opened",
        "settings-ai-e2e: 仍然保存:": "kept",
        "settings-ai-e2e: 测试连接:": "tested",
        "settings-ai-e2e: AI 复核意见 on:": "review",
        "settings-ai-e2e: 本地 Ollama:": "ollama",
        "settings-ai-e2e: AI off:": "off",
        "settings-ai-e2e: done": "done",
    }),
    "the_list_pages_scopes_filters_and_refreshes_like_the_app": ("[list-e2e]", {
        "[list-e2e] after retrying the second page": "page_retry",
        "[list-e2e] after J at the end": "keyboard_page",
        "[list-e2e] acct-team Inbox, two pages": "account_page",
        "[list-e2e] acct-team Inbox refreshed": "search_refresh",
        "[list-e2e] reader: skeleton": "stale_read",
        "[list-e2e] reader: opened again": "prefetch",
        "[list-e2e] reader: trimming": "trim",
        "[list-e2e] reader: an overtaken": "search_drop",
        "[list-e2e] reader: one outside": "outside_list",
        "[list-e2e] a refresh mid-page": "refresh_paging",
        "[list-e2e] narrow: ": "resize",
        "[list-e2e] narrow start: ": "narrow_start",
    }),
    # Each milestone starts the next calendar check, which can also fail
    # without a FAIL line if the wrapper loses contact with the app.
    "the_calendar_chooses_days_within_the_limit_and_follows_the_field": ("[calendar-e2e]", {
        "[calendar-e2e] open at ": "click_22",
        "[calendar-e2e] 22nd chosen": "click_08",
        "[calendar-e2e] 8th gives the limit": "focus_year",
        "[calendar-e2e] year focused after ": "advance_year",
        "[calendar-e2e] follows the field": "close",
        "[calendar-e2e] closed with the focus": "finish",
        "[calendar-e2e] PASS": "wrapper",
    }),
    "microsoft_sign_in_through_the_window_against_stand_ins": ("[oauth-e2e]", {
        "[oauth-e2e] the strip offers 重新授权": "reauthorize_available",
        "[oauth-e2e] the declined sign-in is reported": "decline",
        "[oauth-e2e] 已重新授权, and the mailbox no longer waits": "reauthorized",
        "[oauth-e2e] the same mailbox synced and indexed the message after renewal": "indexed",
    }),
    "share_picker_opens_and_dismisses": ("[text-menu]", MENU_MARKERS),
    "a_text_fields_menu_holds_webkits_items_and_edits_as_they_do": ("[text-menu]", MENU_MARKERS),
    "typing_is_checked_and_substituted_as_webkit_does": ("[spelling]", {
        "[spelling] subject typed:": "subject_typed",
        "[spelling] opening a menu to choose Ignore Spelling": "open_ignore_menu",
        "[spelling] menu for Ignore Spelling:": "ignore_menu",
        "[spelling] subject ignored:": "subject_ignored",
        "[spelling] body typed:": "body_typed",
        "[spelling] opening a menu to choose Spelling and Grammar/Check Spelling While Typing": "open_toggle_menu",
        "[spelling] menu for Spelling and Grammar/Check Spelling While Typing:": "toggle_menu",
        "[spelling] body unchecked:": "body_unchecked",
        "[spelling] body on again:": "body_on_again",
        "[spelling] body typed again:": "body_typed_again",
    }),
    "the_reader_exports_prints_and_opens_files_as_the_app_does": ("[reader-export-e2e]", {
        "[reader-export-e2e] print:": "print",
        "[reader-export-e2e] preview:": "preview",
        "[reader-export-e2e] 已退订": "unsubscribe",
        "[reader-export-e2e] the digest is archived": "archived",
        "[reader-export-e2e] 撤销 brings the digest back": "undo_returned",
    }),
    "the_palette_opens_finds_and_runs_like_the_app": ("[palette-check]", {
        "[palette-check] accounts ": "accounts",
        "[palette-check] scale entering ": "entrance",
        "[palette-check] shift-down:": "navigation",
        "[palette-check] Esc:": "escape",
        "[palette-check] 进入逐封处理:": "flow",
        "[palette-check] a hit from the flow:": "flow_hit",
        "[palette-check] scoped query confirmed": "scoped_query",
        "[palette-check] 包裹 in ": "scoped_search",
        "[palette-check] expanded query confirmed": "expanded_query",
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
    "mail_goes_through_the_proxy_set_in_general": ("[accounts-e2e]", {
        "[accounts-e2e] the proxy typed is not used before 保存": "proxy_typed",
        "[accounts-e2e] a mailbox was added and synced through the proxy": "proxy_synced",
        "[accounts-e2e] 测试连接 reached": "proxy_tested",
        "[accounts-e2e] a proxy that isn't there is named:": "proxy_missing",
        "[accounts-e2e] 直接连接 and back": "proxy_switched",
        "[accounts-e2e] 直接连接 for one mailbox": "mailbox_direct",
        "[accounts-e2e] 跟随通用设置 synced": "mailbox_general",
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
    "添加邮箱 added the mailbox through the proxy": "proxy_mailbox",
    "the mailbox behind the proxy synced": "proxy_sync",
    "测试连接 answered": "proxy_test",
    "测试连接 with a closed port answered": "proxy_test_closed",
}

WAITS = {
    "[reader-export-e2e]": {
        "已退订": "unsubscribe",
        "the digest is archived": "archive",
        "撤销 brings the digest back": "undo_archive",
    },
    "[palette-check]": {
        "a conversation opens": "initial_conversation",
        "⌘K opens the palette": "open",
        "the palette's entrance ends": "entrance",
        "the palette's exit ends": "exit",
        "进入逐封处理 starts the flow": "flow",
        # last_marker distinguishes the flow search from expanding a scoped search.
        "包裹 in all mailboxes": "all_accounts_search",
        "a hit from the flow": "flow_hit",
        "切换到 the other mailbox": "other_account",
        "包裹 in the other mailbox": "scoped_search",
        "a hit in another mailbox": "other_account_hit",
        "lumen": "initial_query",
        "lumen again": "repeated_query",
        "切换到 全部邮箱": "all_accounts",
        "待办事项 shows": "todos",
        "migration": "older_search",
        "a hit on an older message, from 待办事项": "older_hit",
        "新手引导 starts the tour": "tour",
    },
    "[list-e2e]": {
        "unified Inbox at start": "initial_list",
        "the folders and counts": "folders",
        "automatic second page started": "page_start",
        "the failed page was reported": "page_error",
        "the retry button loaded page two": "page_retry",
        "J at the end": "keyboard_page",
        "the search hit opened": "search_hit",
        "acct-team Inbox refreshed": "search_refresh",
        "A ready for delivery": "a_ready",
        "B ready for delivery": "b_ready",
        "B read": "b_read",
        "the neighbours read ahead": "prefetch",
        "the one outside the list": "outside_list",
        "the conversation opened marked read": "mark_read",
        "the refresh started while the page is read": "refresh_during_page",
        "the page after a refresh mid-page": "page_after_refresh",
        "the refresh under way": "refresh_start",
        "the page after a refresh it waited for": "queued_page",
        "the window narrowed": "resize",
        "narrow start: unified Inbox": "narrow_unified",
        "narrow start: acct-work Inbox": "narrow_account",
    },
    "[oauth-e2e]": {
        "the same mailbox synced and indexed the message after renewal": "renewal_sync",
        "已重新授权, and the mailbox no longer waits": "reauthorization",
    },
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


# Match only fixed failure descriptions, excluding field values, marks and guesses.
SPELLING_FAILURES = {
    "the main window closed": "main_closed",
    "no compose window opened": "compose_open",
    "the compose window closed": "compose_closed",
    "typed": "subject_typed",
    "the subject wasn't drawn": "subject_bounds",
    "no menu opened to choose Ignore Spelling": "ignore_menu",
    "the guesses for wrold are": "guesses",
    "no Ignore Spelling and Learn Spelling after the guesses": "ignore_items",
    "ignored": "subject_ignored",
    "body typed": "body_typed",
    "the body wasn't drawn": "body_bounds",
    "no menu opened to choose Spelling and Grammar/Check Spelling While Typing": "toggle_menu",
    "Check Spelling While Typing is still on": "disable",
    "body unchecked": "body_unchecked",
    "Check Spelling While Typing is still off": "enable",
    "on again": "body_on_again",
    "typed again": "body_typed_again",
}


def calendar_failure(info, markers, line, wrapper):
    info.setdefault("failed_stage", "open")
    if line.startswith("[calendar-e2e] FAIL:"):
        info["result"] = "failed"
        if line.startswith("[calendar-e2e] FAIL: timed out waiting for "):
            info["result"] = "timeout"
            wait = line.partition("waiting for ")[2].partition(", field ")[0]
            stage = {"the calendar": "open", "the calendar in 2027": "advance_year",
                     "the calendar closed": "close"}.get(wait)
            if stage:
                info["failed_stage"] = stage
    elif wrapper:
        if line.startswith("no word from the app: "):
            info["result"] = "ipc_timeout" if line.startswith("no word from the app: timed out") else "ipc_closed"
        else:
            info.setdefault("result", "panic")
    elif click := re.fullmatch(
            r"\[calendar-e2e\] click on 2026-12-(22|08) at -?\d+,-?\d+: ([^,]+), picker ([^,]+), "
            r"locale .+, parent key ([01]), visible [01], window down ([01]), picker down ([01]), action ([01])", line):
        # Compare fixture values locally. Never publish dates, coordinates or locale.
        stage, expected = ("click_22", "Some(2026-12-22T10:30:00)") if click[1] == "22" else (
            "click_08", "Some(2026-12-10T09:30:00)")
        info["failed_stage"] = stage
        info[stage] = dict(parent_key=click[4] == "1", window_down=click[5] == "1",
                           picker_down=click[6] == "1", action=click[7] == "1",
                           field_expected=click[2] == expected, picker_expected=click[3] == expected,
                           disagree=click[2] != click[3])
    else:
        for marker, stage in markers.items():
            if line.startswith(marker):
                info["failed_stage"] = stage
                break


def palette_rows(info, key, raw):
    # Only the two post-results() prints prove that the corresponding search
    # returned. A deadline can also mean a late response. Count display rows,
    # never copy their subjects, account IDs or message IDs into the report.
    if len(raw) > 65536:
        return
    try:
        rows = json.loads(raw)
    except (ValueError, RecursionError):
        return  # Rust Debug escaping is not always JSON.
    if not isinstance(rows, list) or not all(isinstance(row, str) for row in rows):
        return
    info[key] = dict(answered=True, rows=len(rows),
                     mail_rows=sum(row.startswith("mail:") for row in rows),
                     no_match="status 未找到匹配 “包裹” 的邮件" in rows,
                     offer_all="search-all-accounts" in rows)


def palette_failure(info, reason):
    stage = {
        "the list did not settle": "list_settle",
        "the window closed": "window_closed",
        "the open palette did not retain its input": "input",
        "the palette did not schedule a search": "schedule",
        "no palette search to wait for": "missing_request",
        "the palette searched the wrong query or mailbox scope": "query_or_scope",
        "one mailbox only": "missing_mailbox",
        "lumen typed again showed its old answer at once": "stale_answer",
    }.get(reason)
    if stage:
        info["failed_stage"] = stage
    elif re.fullmatch(r"包裹 in [^:\s]+: \[.*\]", reason):
        info["failed_stage"] = "scoped_rows"
    elif reason.startswith("在全部账号中搜索 should be highlighted, not "):
        info["failed_stage"] = "expand_selection"
    elif reason.startswith("在全部账号中搜索 listed ["):
        info["failed_stage"] = "expanded_rows"
    elif reason.startswith("the hit opened in "):
        info["failed_stage"] = "hit_mailbox"
    else:
        wait, _, error = reason.partition(": ")
        stage = WAITS["[palette-check]"].get(wait)
        if stage in ("scoped_search", "all_accounts_search", "initial_query", "repeated_query", "older_search"):
            if error == "the search failed":
                info.update(failed_stage=stage, search_error="failed")
            elif error == "the palette or request changed while waiting":
                info.update(failed_stage=stage, search_error="request_changed")


def wrapper_failure(info, line):
    # Read only the first line after a registered wrapper panic. Its status
    # is independent of any FAIL or PASS marker emitted by the child.
    line = line.removeprefix("the client failed: ")
    if status := re.match(r"(exit status|exit code|signal): (-?[0-9]{1,10})\b", line):
        info["signal" if status[1] == "signal" else "exit_code"] = int(status[2])
    elif code := re.match(r"exit code: 0x([0-9a-fA-F]{1,8})\b", line):
        info["exit_code"] = int(code[1], 16)
    elif line.startswith("the app did not finish: [") or re.match(r"the app did not finish within [0-9]{1,5}s: \[", line):
        info["wrapper_error"] = "timeout"
    elif line == "no word from the app: timed out waiting on channel":
        info["wrapper_error"] = "ipc_timeout"
    elif line == "no word from the app: channel is empty and sending half is closed":
        info["wrapper_error"] = "ipc_closed"
    elif line.startswith("start the app: Os {"):
        info["wrapper_error"] = "spawn"


def palette_reader(info, snapshot):
    # open_hit prints (selected, reader thread, focused message). Neither
    # thread can be compared to the requested hit, which isn't printed.
    option = r'(None|Some\("(?:[^"\\]|\\.)*"\))'
    if len(snapshot) <= 2048 and (values := re.fullmatch(r"Ok\(\(" + ", ".join([option] * 3) + r"\)\)", snapshot)):
        selected, thread, focused = values.groups()
        info["reader"] = dict(selected=selected != "None", loaded=thread != "None", focused=focused != "None")
        if selected != "None" and thread != "None":
            info["reader"]["same_thread"] = selected == thread


def report(lines):
    registry = Path(__file__).with_name("window-tests.txt").read_text(encoding="utf-8")
    tests = {}
    for line in registry.splitlines():
        if line.strip() and not line.lstrip().startswith("#"):
            target, name = line.split()
            tests[name] = target
    outcomes, panics = {}, {}
    drivers, current = {}, None
    batch = []
    counts = dict(passed=0, failed=0, ignored=0)
    result = {"counts": counts, "skipped": [], "other_skips": 0}
    for raw in lines:
        line = re.sub(r"\x1b\[[0-9;]*m", "", raw.strip())
        if re.fullmatch(r"running [0-9]+ tests?", line):
            batch = []
            current = None
        section = re.fullmatch(r"---- (\S+) stdout ----", line)
        if section:
            current = section[1] if section[1] in tests else None
        if current:
            prefix, markers = DRIVERS.get(current, (None, {}))
            info = drivers.setdefault(current, {})
            if prefix == "[calendar-e2e]":
                calendar_failure(info, markers, line, current in panics)
                if current in panics:
                    current = None  # The rest is the wrapper's duplicate debug dump.
            elif current in panics:
                # Only the first line of the wrapper's assertion can carry its exit status.
                if prefix == "[list-e2e]":
                    if demo := re.match(r"^list-e2e(-narrow)?: ", line):
                        mode = "narrow" if demo[1] else "wide"
                        if mode == "narrow" and info.get("mode") != "narrow":
                            info.clear()  # Second child exited without producing output.
                        info["mode"] = mode
                        line = line[demo.end():]
                    elif line.startswith("the app did not finish:"):
                        info["result"] = "timeout"
                elif prefix == "[spelling]":
                    if line == "--demo spelling-e2e did not finish in 90s; it printed:":
                        info["result"] = "timeout"
                wrapper_failure(info, line)
                if prefix == "[text-menu]" and line == "--demo text-menu-e2e did not finish in 90s":
                    info["result"] = "timeout"
                current = None
            elif prefix is None:
                pass  # Only the wrapper is known for this registered case.
            elif prefix == "settings-ai-e2e:" and line.startswith("settings-ai-e2e: 清除密钥: "):
                # The assertion combines the toast and field. Never publish the
                # settings snapshot, which also contains the server address.
                state, _, toasts = line.partition(" | toasts ")
                info["last_marker"] = "cleared"
                info["clear_toast"] = '"已清除 API Key"' in toasts
                info["empty_placeholder"] = r'placeholder \"sk-...\"' in state
                if saving := re.search(r"\bsaving Some\((\d{1,6})\)", state):
                    info["pending_saves"] = int(saving[1])
            elif prefix == "settings-ai-e2e:" and line.startswith("settings-ai-e2e: clear toast: "):
                duration = line.removeprefix("settings-ai-e2e: clear toast: ")
                if duration == "active":
                    info["clear_toast_active"] = True
                elif re.fullmatch(r"[0-9]{1,6}", duration):
                    info["clear_toast_closed_ms"] = int(duration)
            elif prefix == "settings-ai-e2e:" and line.startswith("settings-ai-e2e: 清除后复核: "):
                state, _, toasts = line.partition(" | toasts ")
                info["settled_clear_toast"] = '"已清除 API Key"' in toasts
                info["settled_empty_placeholder"] = r'placeholder \"sk-...\"' in state
                if saving := re.search(r"\bsaving Some\((\d{1,6})\)", state):
                    info["settled_pending_saves"] = int(saving[1])
            elif prefix == "[list-e2e]" and line.startswith(prefix):
                # The same test launches two processes. Keep the first PASS
                # separate from the second child's waits and last milestone.
                if info.get("result") == "pass_marker":
                    info.clear()
                    info["mode"] = "narrow"
                info.setdefault("mode", "wide")
                if line == "[list-e2e] PASS":
                    info["result"] = "pass_marker"
                elif line.startswith("[list-e2e] FAIL:"):
                    info["result"] = "failed"
                    if wait := re.match(r"\[list-e2e\] FAIL: (?:timed out|the list did not settle): ([^(]+)", line):
                        info["result"] = "timeout"
                        stage = WAITS[prefix].get(wait[1].rstrip())
                        if stage:
                            info["failed_wait"] = stage
                elif delayed := re.fullmatch(
                        r"\[list-e2e\] delayed ([AB]): newer=(true|false), selected=(true|false), waiting=(true|false)", line):
                    info["delayed"] = dict(read=delayed[1], newer=delayed[2] == "true",
                                           selected=delayed[3] == "true", waiting=delayed[4] == "true")
                else:
                    for marker, label in markers.items():
                        if line.startswith(marker):
                            info["last_marker"] = label
                            break
            elif line.startswith(prefix + " FAIL:"):
                info["result"] = "timeout" if line.startswith(prefix + " FAIL: timed out") else "failed"
                timeout = prefix + " FAIL: timed out waiting for"
                if line.startswith(timeout):
                    wait = line[len(timeout):].lstrip(": ").partition(" (")[0]
                    stage = WAITS.get(prefix, {}).get(wait)
                    if stage:
                        info["failed_wait"] = stage
                elif line.startswith("[palette-check] FAIL: timed out: "):
                    # open_hit appends the reader's thread and message IDs.
                    wait, _, snapshot = line.partition("timed out: ")[2].partition("; reader ")
                    if stage := WAITS[prefix].get(wait):
                        info["failed_wait"] = stage
                        if stage in ("flow_hit", "other_account_hit", "older_hit"):
                            palette_reader(info, snapshot)
                elif prefix == "[palette-check]":
                    palette_failure(info, line.removeprefix("[palette-check] FAIL: "))
                elif prefix == "[spelling]":
                    reason = line.removeprefix("[spelling] FAIL: ").partition(": ")[0].partition(" [")[0]
                    if stage := SPELLING_FAILURES.get(reason):
                        info["failed_stage"] = stage
                elif line.startswith("[first-run-e2e] FAIL: the hurried scene took "):
                    info["failed_wait"] = "hurried_button"
                    # Rust Duration prints up to nine fractional digits. Truncate
                    # these seconds to milliseconds without floating-point rounding.
                    if elapsed := re.fullmatch(
                            r"\[first-run-e2e\] FAIL: the hurried scene took "
                            r"([1-9][0-9]{0,5})(?:\.([0-9]{1,9}))?s to its button", line):
                        millis = (elapsed[2] or "")[:3].ljust(3, "0")
                        info["hurried_button_elapsed_ms"] = int(elapsed[1]) * 1000 + int(millis)
                elif line.startswith("[ai-e2e] FAIL: no AI 草稿 bar on the reply:"):
                    info["failed_stage"] = "bar"
                elif line.startswith("[ai-e2e] FAIL: 换一版 wasn't written piece by piece and kept:"):
                    info["failed_stage"] = "redo"
                elif line == "[ai-e2e] FAIL: the versions don't step back and forth":
                    info["failed_stage"] = "version_step"
            elif line == prefix + " PASS":
                info["result"] = "pass_marker"
            elif fetch := re.fullmatch(r"\[accounts-e2e\] FETCH requests (\d{1,10}) flushed (\d{1,10})", line):
                info["fetch_requests"], info["fetch_flushed"] = map(int, fetch.groups())
            elif polish := re.match(r"\[ai-e2e\] polished: (\d{1,10}) steps\b", line):
                info["polish_steps"] = int(polish[1])
            elif redo := re.match(r"\[ai-e2e\] redone: (\d{1,10}) steps, version \((\d{1,10}), (\d{1,10})\), body ", line):
                info["redo_steps"] = int(redo[1])
                info["redo_version"] = [int(redo[2]), int(redo[3])]
            elif renewal := re.fullmatch(r"\[oauth-e2e test\] owner refreshes=(\d{1,6}) renewed delta=(true|false)", line):
                info["refreshes"], info["renewed_delta"] = int(renewal[1]), renewal[2] == "true"
            elif prefix == "[text-menu]":
                if sample := re.fullmatch(r"\[text-menu\] timeout sharekit=(true|false) session=(true|false)", line):
                    info["sharekit"], info["session"] = (v == "true" for v in sample.groups())
                elif main := re.fullmatch(
                        r"\[text-menu\] timeout main_session=(true|false) main_queue_drain=(true|false) main_picker=(true|false)", line):
                    info["main_session"], info["main_queue_drain"], info["main_picker"] = (v == "true" for v in main.groups())
                elif waits := re.fullmatch(
                        r"\[text-menu\] timeout main_semaphore=(true|false) main_sync_xpc=(true|false) main_nsxpc=(true|false)", line):
                    info["main_semaphore"], info["main_sync_xpc"], info["main_nsxpc"] = (v == "true" for v in waits.groups())
                elif services := re.fullmatch(r"\[text-menu\] timeout main_pluginkit=(true|false) main_tcc=(true|false)", line):
                    info["main_pluginkit"], info["main_tcc"] = (v == "true" for v in services.groups())
                elif stderr := re.fullmatch(
                        r"\[text-menu\] timeout stderr_interrupted=(true|false) stderr_invalid=(true|false) stderr_unavailable=(true|false)", line):
                    info["stderr_interrupted"], info["stderr_invalid"], info["stderr_unavailable"] = (v == "true" for v in stderr.groups())
                elif count := re.fullmatch(r"\[text-menu\] share pickers: (\d{1,6})", line):
                    info["pickers"] = int(count[1])
                else:
                    for marker, label in markers.items():
                        if line.startswith(marker):
                            info[label] = True
                            break
            else:
                if prefix == "[palette-check]":
                    if line == "[palette-check] search timeout: no notice":
                        info["search_notice"] = "missing_at_timeout"
                    elif line == "[palette-check] search timeout: late notice":
                        info["search_notice"] = "late"
                    elif scoped := re.fullmatch(r"\[palette-check\] 包裹 in [^:\s]+: (\[.*\])", line):
                        palette_rows(info, "scoped", scoped[1])
                    elif line.startswith("[palette-check] 在全部账号中搜索: "):
                        palette_rows(info, "expanded", line.partition(": ")[2])
                for marker, label in markers.items():
                    if line.startswith(marker):
                        info["last_marker"] = label
                        break
        test = re.fullmatch(r"test (\w+) \.\.\. (ok|FAILED|ignored)(?:, .*)?", line)
        if test and test[1] in tests:
            outcomes[test[1]] = test[2]
            batch.append(test[1])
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
            # libtest times the entire executable, even with multiple failures.
            duration = re.search(r"; finished in ([0-9]{1,6})\.([0-9]{2})s$", line)
            if (duration and line.startswith("test result: FAILED.") and len(batch) == len(set(batch))
                    and len({tests[name] for name in batch}) == 1
                    and [sum(outcomes[name] == s for name in batch) for s in ("ok", "FAILED", "ignored")]
                    == list(map(int, summary.groups()))):
                for name in batch:
                    if outcomes[name] == "FAILED":
                        drivers.setdefault(name, {})["target_elapsed_ms"] = int(duration[1]) * 1000 + int(duration[2]) * 10
            batch = []
            current = None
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
