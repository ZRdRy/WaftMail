"""Observe a synthetic, local-only draft and a non-sendable uncertain item during handover."""
from contextlib import closing
import json
from pathlib import Path
import runpy
import sqlite3
import uuid

from released_ui import require


def fixtures(db, owner):
    # Never create an account, write a credential, enqueue mail or change an
    # existing message. Both records are isolated test input, not UI evidence.
    with closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)) as c:
        require(c.execute("select count(*) from accounts where id=? and email='password@waft.invalid' "
                          "and auth_method='password' and needs_reauth=0", (owner,)).fetchone() == (1,),
                "fixture_owner")
    _drafts(db, owner)


def offline_drafts(db):
    # A separate data-only case on a guest without accessibility access.
    # The released demo account is never counted as a credential or sync.
    with closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)) as c:
        require(c.execute("SELECT id,provider FROM accounts").fetchall() == [("demo-waftmail", "demo")],
                "expected_demo_only")
    _drafts(db, "demo-waftmail")


def _drafts(db, owner):
    runpy.run_path(str(Path(__file__).resolve().parents[1] / "gpui-transition.py"))["seed"](db, owner)
    with closing(sqlite3.connect(db.as_uri() + "?mode=rw", uri=True)) as c, c:
        c.execute("PRAGMA foreign_keys=ON")
        c.execute("INSERT INTO threads(id,account_id,subject,last_date,in_inbox,is_draft) "
                  "SELECT 'hold-thread',account_id,'Unconfirmed',last_date,0,1 FROM threads WHERE id='thread'")
        c.execute("INSERT INTO messages(id,thread_id,account_id,subject,date,in_inbox,is_draft) "
                  "SELECT 'hold','hold-thread',account_id,'Unconfirmed',date,0,1 FROM messages WHERE id='message'")
        payload = dict(accountId=owner, to=[], cc=[], bcc=[], subject="Unconfirmed", htmlBody="",
                       textBody="Unconfirmed", attachments=[])
        c.execute("INSERT INTO draft_payloads(message_id,request,state,send_at) VALUES ('hold',?,'uncertain',NULL)",
                  (json.dumps(payload),))


def snapshot(db):
    with closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)) as c:
        c.execute("BEGIN")
        require(c.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
                and not c.execute("PRAGMA foreign_key_check").fetchall(), "sqlite_integrity")
        profiles = c.execute("SELECT id,email,provider,auth_method,signature,server_config_json,needs_reauth "
                             "FROM accounts WHERE provider!='demo' ORDER BY id").fetchall()
        drafts = c.execute("SELECT d.message_id,d.state,d.send_at,d.request,m.subject,m.account_id,m.thread_id,"
                           "m.is_draft,t.is_draft FROM draft_payloads d JOIN messages m ON d.message_id=m.id "
                           "JOIN threads t ON m.thread_id=t.id WHERE d.message_id IN ('hold','message') "
                           "ORDER BY d.message_id").fetchall()
        require([row[:3] for row in drafts] == [("hold", "uncertain", None), ("message", "draft", None)]
                and all(row[-2:] == (1, 1) for row in drafts), "pending_state")
        for row in drafts:
            request = json.loads(row[3])
            require(request["accountId"] == row[5] and request["subject"] == row[4]
                    and all(request[k] == [] for k in ("to", "cc", "bcc")), "draft_identity")
        require(c.execute("SELECT text FROM message_bodies WHERE message_id='message'").fetchall() ==
                [("Offline body",)], "draft_body")
        require(c.execute("SELECT value_json FROM kv_settings WHERE key='upgrade.sample'").fetchall() ==
                [("true",)], "setting")
        file = db.parent / "fixture-附件.txt"
        require(c.execute("SELECT filename,size,local_path,mime_type FROM attachments WHERE id='file' "
                          "AND message_id='message'").fetchall() == [(file.name, 15, str(file), "text/plain")],
                "attachment_metadata")
        require(len(request["attachments"]) == 1, "staged_count")
        item = request["attachments"][0]
        token = item["stagedId"]
        require(str(uuid.UUID(token)) == token and item == dict(stagedId=token, dataBase64="", size=15,
                filename=file.name, mimeType="text/plain"), "staged_metadata")
        staged = db.parent / "staged-attachments" / token
        for path in (file, staged):
            require(path.resolve().is_relative_to(db.parent.resolve()) and not path.is_symlink()
                    and path.read_bytes() == b"offline fixture", "attachment_content")
    return profiles, drafts
