"""Prove the installed old editor, not a database fixture, staged a local draft."""
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import uuid

from candidate_sync import read
from released_ui import require, until


SUBJECT = "Offline draft preservation"
BODY = "Local editor retention check"
NAME = "offline-attachment.txt"
PAYLOAD = "Offline sample · 附件\n".encode()
COMPOSE = ",".join('button[aria-label="' + label + '"]' for label in
                   ("写邮件", "Compose", "Redactar", "Rédiger", "新規作成", "寫郵件"))
TITLE = ",".join('input[placeholder="' + label + '"]' for label in
                 ("邮件主题", "Message subject", "Asunto del mensaje", "Objet du message", "メールの件名", "郵件主題"))
EDITOR = '.ProseMirror[contenteditable="true"]'
PICKER = 'input[type="file"][multiple]'


def one(browser, selector, code):
    until(lambda: browser.inspect("document.querySelectorAll(" + json.dumps(selector) + ").length === 1"), code)


def snapshot(db, *, saving=False):
    """Read-only, no draft IDs from the UI, no credentials or display text in output."""
    with read(db) as c:
        c.execute("BEGIN")
        rows = c.execute(
            "SELECT d.message_id,d.request,d.state,d.send_at,m.account_id,m.thread_id,m.subject,"
            "m.is_draft,m.is_sent,m.is_trash,t.is_draft,b.text,b.html FROM draft_payloads d "
            "JOIN messages m ON m.id=d.message_id JOIN threads t ON t.id=m.thread_id "
            "JOIN message_bodies b ON b.message_id=m.id JOIN accounts a ON a.id=m.account_id "
            "WHERE a.provider!='demo'"
        ).fetchall()
        if not rows and saving:
            return None
        require(len(rows) == 1, "expected_one_user_draft")
        row = rows[0]
        mid, raw, state, when, owner, thread, subject = row[:7]
        require(re.fullmatch(r"draft:[0-9a-f-]{36}", mid) and state == "draft" and when is None
                and row[7:11] == (1, 0, 0, 1), "draft_state")
        data = json.loads(raw)
        require(owner == data["accountId"] and data["draftId"] == mid
                and all(data[k] == [] for k in ("to", "cc", "bcc")), "unsafe_draft")
        if saving and not data["attachments"]:
            return None
        require(subject == data["subject"] == SUBJECT and BODY in row[11] and BODY in row[12]
                and BODY in data["textBody"] and BODY in data["htmlBody"], "draft_content")
        require(len(data["attachments"]) == 1, "draft_files")
        item = data["attachments"][0]
        token = item.get("stagedId")
        require(token and str(uuid.UUID(token)) == token and item["dataBase64"] == ""
                and item["filename"] == NAME and item["size"] == len(PAYLOAD), "not_staged")
        meta = c.execute("SELECT id,filename,size,mime_type FROM attachments WHERE message_id=?", (mid,)).fetchall()
        require(meta == [(mid + ":att:0", NAME, len(PAYLOAD), item["mimeType"])], "draft_file_metadata")
        path = db.parent / "staged-attachments" / token
        require(path.resolve(strict=True) == db.parent.resolve() / "staged-attachments" / token
                and not path.is_symlink() and path.read_bytes() == PAYLOAD, "staged_content")
        require(c.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
                and not c.execute("PRAGMA foreign_key_check").fetchall(), "draft_db")
    return row, meta


def write(browser, db, accounts, *, check_editor=None):
    if sys.platform == "linux":
        require(check_editor is not None, "missing_editor_guard")
        for selector, value, stage in ((TITLE, SUBJECT, "draft_subject"), (EDITOR, BODY, "draft_body")):
            browser.control = stage
            browser.perform(check_editor(selector), "value", {"text": value})
            print(f"proof {stage}=1", flush=True)
    else:
        one(browser, TITLE, "no_subject_field")
        one(browser, EDITOR, "no_editor")
        one(browser, PICKER, "no_file_control")
        browser.enter(TITLE, SUBJECT)
        browser.enter(EDITOR, BODY)
    # Select only this guest's isolated synthetic file. No address input, key
    # chords, send button, programmatic IPC calls or mail delivery are involved.
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"]) as private:
        path = Path(private) / NAME
        path.write_bytes(PAYLOAD)
        browser.control = "choose_fixture"
        node = check_editor(PICKER) if check_editor else browser.inspect(
            "document.querySelector(" + json.dumps(PICKER) + ")")
        require(node, "no_file_element")
        if sys.platform == "win32":
            try:
                browser.call("DOM.setFileInputFiles", objectId=node, files=[str(path)])
            finally:
                browser.call("Runtime.releaseObject", objectId=node)
        else:
            browser.perform(node, "value", {"text": str(path)})
        saved = until(lambda: snapshot(db, saving=True), "draft_not_autosaved", 28)
    require(saved[0][4] in accounts.values() and not path.exists() and snapshot(db) == saved,
            "draft_without_source")
    print("proof old_editor=1 user_drafts=1 recipients=0 scheduled=0 staged=1 source_removed=1", flush=True)
    return saved


def open_editor(browser, db):
    with read(db) as c:
        require(not c.execute("SELECT 1 FROM draft_payloads d JOIN messages m ON m.id=d.message_id "
                              "JOIN accounts a ON m.account_id=a.id WHERE a.provider!='demo' LIMIT 1").fetchone(),
                "existing_ui_draft")
    one(browser, COMPOSE, "no_compose_control")
    browser.click(COMPOSE)
    print("proof compose_open_requested=1", flush=True)


def save_linux(browser, db, accounts):
    """Use only the new window in this isolated old WebKit session."""
    original = browser.request("GET", "/window")
    require(browser.request("GET", "/window/handles") == [original], "ambiguous_session")
    # pageLoadStrategy is "none". A newly published handle may still be at
    # about:blank. Do not inspect controls or provide a file until navigation
    # to the same bundled origin as the original window has finished.

    def allowed(url, expected=None):
        if url in ("", "about:blank"):
            return None
        matched = re.fullmatch(r"(tauri://localhost|https?://tauri\.localhost)(?:/(?:index\.html)?)?", url)
        require(matched and (not expected or matched[1] == expected), "wrong_origin")
        return matched[1]

    def document(expected=None):
        # GET /url can already name the incoming page while the JS context
        # still points at the previous empty document. Bind both observations.
        reported = browser.request("GET", "/url")
        origin = allowed(reported, expected)
        selectors = json.dumps([TITLE, EDITOR, PICKER] if expected else [])
        href, loaded, top, bound = browser.inspect(
            "[location.href, document.readyState === 'complete', window === window.top, "
            + selectors + ".every((s,i) => { const el = document.querySelectorAll(s); "
            "return el.length === 1 && (i === 2 || el[0].getClientRects().length > 0) })]")
        actual = allowed(href, expected)
        require(top is True, "not_top_level")
        if not (origin and actual and reported == href and loaded is True and bound is True):
            return None
        return origin

    origin = until(document, "main_navigation")
    open_editor(browser, db)

    def new_window():
        opened = browser.request("GET", "/window/handles")
        require(original in opened and len(opened) <= 2, "unexpected_windows")
        return next((h for h in opened if h != original), None)

    editor = until(new_window, "missing_editor_window", 30)
    browser.request("POST", "/window", {"handle": editor})

    def ready():
        require(browser.request("GET", "/window") == editor and new_window() == editor, "not_editor")
        return document(origin) == origin

    until(ready, "compose_not_bound", 30)
    print("proof draft_same_origin=1", flush=True)

    def bound(selector):
        require(ready(), "editor_changed_" + browser.control)
        # Use that document's specific element handle. Navigation during the
        # actual input will invalidate the handle, never retarget another view.
        paths = json.dumps([origin, origin + "/", origin + "/index.html"])
        probe = json.dumps(selector)
        node = browser.inspect("(window === window.top && document.readyState === 'complete' && " +
                               paths + ".includes(location.href) && document.querySelectorAll(" + probe +
                               ").length === 1) ? document.querySelector(" + probe + ") : null")
        return require(node, "editor_lost_" + browser.control)

    return write(browser, db, accounts, check_editor=bound)
