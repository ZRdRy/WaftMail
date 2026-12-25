#!/usr/bin/env python3
"""End-to-end run of the local Agent bridge in the native client.

The client runs on a seeded data directory of its own (`--seed`, never the installed app's),
with `--demo agent-e2e`: its Agent 访问 page is open and driven through its own switches by
commands on standard input, and it prints its state (the page, the Drafts counts, the compose
windows, the list) as `agent-e2e:` lines. Against it, `waftmail-native --data-dir DIR agent …`
runs every request the desktop's agent supports, and the refusals. The database is read
read-only to check what changed; the window's refresh after `waftmail://data-changed` is read
from its state lines; the page and the compose window are captured.

Usage: python3 -I scripts/agent-e2e.py <out-dir>
WAFT_BIN picks the client (default ./target/release/waftmail-native).
"""

import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

NATIVE = Path(__file__).resolve().parent.parent
OUT = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else sys.exit("usage: agent-e2e.py <out-dir>")
OUT.mkdir(parents=True, exist_ok=True)
WINDOWS = sys.platform == "win32"
BIN = os.environ.get("WAFT_BIN", str(NATIVE / ("target/release/waftmail-native" + (".exe" if WINDOWS else ""))))
# A short directory: the socket path has to fit in 104 bytes.
DATA = Path(tempfile.mkdtemp(prefix="wae", dir=os.environ.get("TMPDIR") or (None if WINDOWS else "/tmp")))
assert not any(part.startswith("app.waftmail") for part in DATA.parts)

checks = []


def check(name, ok, detail=""):
    checks.append((name, bool(ok)))
    print(("PASS " if ok else "FAIL ") + name + (f"  ({detail})" if detail and not ok else ""))


class App:
    def __init__(self):
        self.lines = []
        self.proc = subprocess.Popen(
            [BIN, "--data-dir", str(DATA), "--seed", "--size", "1280x820", "--theme", "light", "--demo", "agent-e2e"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8", bufsize=1,
        )
        self.log = open(OUT / "app.log", "w", encoding="utf-8")
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.proc.stdout:
            self.log.write(line)
            self.log.flush()
            if line.startswith("agent-e2e: "):
                self.lines.append(line[len("agent-e2e: "):].rstrip("\n"))

    def send(self, command):
        self.proc.stdin.write(command + "\n")
        self.proc.stdin.flush()

    def state(self):
        return self.lines[-1] if self.lines else ""

    def wait(self, pattern, timeout=15):
        """The latest state line matching `pattern`, waited for."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            if re.search(pattern, self.state()):
                return self.state()
            time.sleep(0.05)
        raise TimeoutError(f"waiting for {pattern!r}; last state: {self.state()!r}")

    def window(self, width):
        found = subprocess.run(["swift", str(NATIVE / "scripts/window-id-size.swift"), str(self.proc.pid), str(width)],
                               capture_output=True, text=True)
        return found.stdout.strip().splitlines()[0] if found.returncode == 0 and found.stdout.strip() else None

    def capture(self, width, name):
        """A picture of the window that wide (macOS only)."""
        if sys.platform != "darwin":
            return None
        wid = self.window(width)
        if wid:
            subprocess.run(["screencapture", "-x", "-o", "-l", wid, str(OUT / name)], check=True)
        return wid


def agent(*args, stdin=None, data=DATA):
    command = [BIN] + (["--data-dir", str(data)] if data else []) + ["agent", *args]
    done = subprocess.run(command, input=stdin, capture_output=True, encoding="utf-8", timeout=30)
    with open(OUT / "cli.log", "a", encoding="utf-8") as log:
        log.write(f"$ agent {' '.join(args)}  -> exit {done.returncode}\n{done.stdout}{done.stderr}\n")
    try:
        value = json.loads(done.stdout) if done.stdout.strip().startswith("{") else None
    except json.JSONDecodeError:
        value = None
    return done.returncode, value, done.stdout


def code_of(value):
    return value and value.get("error", {}).get("code")


def db():
    conn = sqlite3.connect(f"file:{DATA / 'waftmail.sqlite'}?mode=ro", uri=True)
    conn.execute("PRAGMA query_only = ON")
    return conn


def main():
    app = App()
    try:
        run(app)
    finally:
        if app.proc.poll() is None:
            app.send("quit")
            try:
                app.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                app.proc.kill()
        if not WINDOWS:  # A named pipe there, which goes with the process.
            check("the socket file is gone after quit", not (DATA / "agent" / "sock").exists())
        failed = [name for name, ok in checks if not ok]
        print(f"\n{len(checks) - len(failed)}/{len(checks)} checks passed; logs in {OUT}")
        shutil.rmtree(DATA, ignore_errors=True)
    sys.exit(1 if failed else 0)


def run(app):
    app.wait(r"^page enabled=false .*listening=false", 30)
    check("the page opens with access off and nothing listening", True)
    check("no socket while access is off", not (DATA / "agent" / "sock").exists())
    code, value, _ = agent("accounts")
    check("the command says Waft isn't reachable while access is off", code == 1 and code_of(value) == "unavailable", value)
    code, _, text = agent("--help")
    check("--help prints the desktop's usage", code == 0 and text.startswith("Usage: Waft agent <command>"))
    app.capture(1280, "page-off.png")

    # 允许本机 Agent 访问, for the first mailbox.
    app.send("on")
    state = app.wait(r"enabled=true .*listening=true")
    account = re.search(r"account=(\S+)", state).group(1)
    if not WINDOWS:
        check("turning access on starts the socket", (DATA / "agent" / "sock").is_socket())
        mode = oct((DATA / "agent").stat().st_mode & 0o777)
        check("the socket directory is private (0700)", mode == "0o700", mode)
    time.sleep(0.6)
    app.capture(1280, "page-ready.png")

    code, value, _ = agent("accounts")
    check("accounts: the authorised mailbox only", code == 0 and [a["id"] for a in value["data"]["accounts"]] == [account], value)
    check("accounts: drafts not allowed yet", value["data"]["accounts"][0]["allowDrafts"] is False)
    code, page, _ = agent("list", "--limit", "3")
    messages = page["data"]["messages"]
    check("list: the Inbox, newest first", code == 0 and len(messages) == 3 and messages[0]["date"] >= messages[1]["date"], page)
    code, more, _ = agent("list", "--limit", "3", "--before", page["data"]["nextCursor"])
    check("list --before: the next page, no repeats",
          code == 0 and not {m["messageId"] for m in more["data"]["messages"]} & {m["messageId"] for m in messages})
    code, unread, _ = agent("list", "--unread")
    check("list --unread: unread only", code == 0 and all(m["isUnread"] for m in unread["data"]["messages"]))
    target = unread["data"]["messages"][0]
    word = re.findall(r"[A-Za-z]{5,}", target["subject"])
    code, found, _ = agent("search", word[0] if word else target["subject"][:2], "--limit", "5")
    check("search: the local index, this mailbox", code == 0 and any(m["messageId"] == target["messageId"] for m in found["data"]["messages"]), found)

    with db() as conn:
        before = conn.execute("SELECT is_unread FROM messages WHERE id=?", (target["messageId"],)).fetchone()[0]
    code, read, _ = agent("read", target["messageId"])
    body = read["data"]["message"]
    check("read: plain text, no HTML", code == 0 and body["bodyAvailable"] and "htmlBody" not in body)
    code, offset, _ = agent("read", target["messageId"], "--offset", "10")
    check("read --offset: the text from there", code == 0 and offset["data"]["message"]["bodyText"] == body["bodyText"][10:])
    with db() as conn:
        after = conn.execute("SELECT is_unread FROM messages WHERE id=?", (target["messageId"],)).fetchone()[0]
    check("reading leaves the message unread", before == after == 1, (before, after))

    # Refusals.
    with db() as conn:
        other = conn.execute("SELECT id FROM messages WHERE account_id<>? LIMIT 1", (account,)).fetchone()[0]
    code, value, _ = agent("read", other)
    check("another mailbox's message: not_found", code == 1 and code_of(value) == "not_found", value)
    code, value, _ = agent("draft", "reply", target["messageId"], stdin="Thanks\n")
    check("draft reply without the drafts permission: draft_access_denied", code == 1 and code_of(value) == "draft_access_denied", value)
    for args in (["send", target["messageId"]], ["list", "--limit", "101"], ["read", target["messageId"], "--account", other]):
        code, value, _ = agent(*args)
        check(f"refused arguments ({args[0]}): invalid_request, exit 2", code == 2 and code_of(value) == "invalid_request", value)
    code, value, _ = agent("accounts", data=None)
    check("without --data-dir: unavailable", code == 1 and code_of(value) == "unavailable", value)
    installed = (Path(os.environ["APPDATA"]) if WINDOWS else Path.home() / "Library/Application Support") / "app.waftmail.desktop"
    code, value, _ = agent("accounts", data=installed)
    check("the installed app's data directory is refused", code == 1 and code_of(value) == "unavailable", value)

    # 允许保存回复草稿.
    app.send("drafts-on")
    app.wait(r"drafts=true .*listening=true .*saving=false")
    drafts_before = int(re.search(r"\| drafts (\d+) \|", app.state()).group(1))
    reply_text = "收到，谢谢。我明天回复 <细节> & 时间。\n"
    code, saved, _ = agent("draft", "reply", target["messageId"], stdin=reply_text)
    check("draft reply: saved as a draft", code == 0 and saved["data"]["status"] == "draft", saved)
    draft_id, revision = saved["data"]["draftId"], saved["data"]["revision"]
    state = app.wait(rf"\| drafts {drafts_before + 1} \|", 10)
    check("the window reads the mailbox again after data-changed (Drafts count +1)", True)
    code, again, _ = agent("draft", "reply", target["messageId"], stdin=reply_text)
    check("the same reply again is the same draft", code == 0 and again["data"]["draftId"] == draft_id and again["data"]["revision"] == revision)
    code, shown, _ = agent("draft", "show", draft_id)
    check("draft show: its revision", code == 0 and shown["data"]["revision"] == revision)
    with db() as conn:
        row = conn.execute("SELECT d.state, d.send_at, d.request, m.is_draft, m.account_id FROM draft_payloads d JOIN messages m ON m.id=d.message_id WHERE d.message_id=?", (draft_id,)).fetchone()
        queued = conn.execute("SELECT COUNT(*) FROM draft_payloads WHERE state<>'draft'").fetchone()[0]
    request = json.loads(row[2])
    check("stored: a draft of the authorised mailbox, not queued", row[0] == "draft" and row[1] is None and row[3] == 1 and row[4] == account, row[:2])
    check("stored: the reply's text and escaped HTML",
          request["textBody"] == reply_text and "&lt;细节&gt; &amp; 时间" in request["htmlBody"] and request["inReplyTo"])
    check("nothing is in the outbox", queued == 0)

    code, updated, _ = agent("draft", "update", draft_id, "--revision", revision, stdin="改过的回复\n")
    check("draft update: a new revision", code == 0 and updated["data"]["revision"] != revision, updated)
    code, value, _ = agent("draft", "update", draft_id, "--revision", revision, stdin="旧版本\n")
    check("draft update with an old revision: draft_conflict", code == 1 and code_of(value) == "draft_conflict", value)
    revision = updated["data"]["revision"]

    # draft open: a compose window with the draft.
    code, opened, _ = agent("draft", "open", draft_id)
    check("draft open: opened", code == 0 and opened["data"] == {"draftId": draft_id, "opened": True}, opened)
    app.wait(r"compose windows 1 ")
    time.sleep(1.2)
    shot = app.capture(720, "compose-agent-draft.png")
    if sys.platform == "darwin":
        check("draft open: a compose window appears", shot is not None)
    code, value, _ = agent("draft", "open", draft_id)
    time.sleep(0.5)
    check("draft open again: the same window comes forward", code == 0 and "compose windows 1 " in app.state())
    code, value, _ = agent("draft", "update", draft_id, "--revision", revision, stdin="窗口打开时\n")
    check("draft update while a window edits it: draft_conflict", code == 1 and code_of(value) == "draft_conflict", value)
    app.send("close-compose")
    app.wait(r"compose windows 0 ")
    time.sleep(0.3)
    code, value, _ = agent("draft", "update", draft_id, "--revision", revision, stdin="窗口关上以后\n")
    check("draft update once the window is closed: saved", code == 0, value)
    revision = value["data"]["revision"] if code == 0 else revision

    # Another mailbox chosen on the page: what is reachable moves with it.
    with db() as conn:
        second = conn.execute("SELECT id FROM accounts WHERE id<>? ORDER BY id LIMIT 1", (account,)).fetchone()[0]
    app.send(f"account {second}")
    app.wait(r"account=\S+,\S+ .*saving=false")
    with db() as conn:
        stored = json.loads(conn.execute("SELECT value_json FROM kv_settings WHERE key='agent_access'").fetchone()[0])
    check("manual selection of both mailboxes remains explicit", not stored["allAccounts"] and set(stored["accountIds"]) == {account, second}, stored)
    app.send("all")
    app.wait(r"account=all .*saving=false")
    with db() as conn:
        stored = json.loads(conn.execute("SELECT value_json FROM kv_settings WHERE key='agent_access'").fetchone()[0])
    check("All includes future mailboxes", stored["allAccounts"] and stored["accountIds"] == [], stored)
    time.sleep(0.6)
    app.capture(1280, "page-all.png")
    code, value, _ = agent("accounts")
    check("all mailboxes are visible", code == 0 and {a["id"] for a in value["data"]["accounts"]} == {account, second}, value)
    code, value, _ = agent("list", "--limit", "100")
    check("combined inbox identifies both mailboxes", code == 0 and {m["accountId"] for m in value["data"]["messages"]} == {account, second}, value)
    app.send(f"account {account}")
    app.wait(rf"account={second} .*saving=false")
    code, value, _ = agent("read", target["messageId"])
    check("after choosing another mailbox, the first one's mail is not_found", code == 1 and code_of(value) == "not_found", value)
    code, value, _ = agent("draft", "show", draft_id)
    check("and its drafts are out of reach: draft_unavailable", code == 1 and code_of(value) == "draft_unavailable", value)
    app.send("drafts-off")
    app.wait(r"drafts=false .*saving=false")
    code, value, _ = agent("draft", "show", draft_id)
    check("drafts turned off: draft_access_denied", code == 1 and code_of(value) == "draft_access_denied", value)

    # Revoked.
    app.send("off")
    app.wait(r"enabled=false .*listening=false .*saving=false")
    check("turning access off removes the socket", not (DATA / "agent" / "sock").exists())
    code, value, _ = agent("accounts")
    check("revoked: unavailable", code == 1 and code_of(value) == "unavailable", value)
    with db() as conn:
        stored = json.loads(conn.execute("SELECT value_json FROM kv_settings WHERE key='agent_access'").fetchone()[0])
    check("stored access is off", stored == {"enabled": False, "allAccounts": False, "accountIds": [second], "allowDrafts": False}, stored)

    # The Drafts folder shows the agent's draft.
    app.send("close-settings")
    app.send("drafts-folder")
    app.wait(r"\| drafts \[")
    time.sleep(1.0)
    check("the Drafts list shows the agent's draft", "[draft]" in app.state(), app.state())
    app.capture(1280, "drafts-folder.png")


if __name__ == "__main__":
    main()
