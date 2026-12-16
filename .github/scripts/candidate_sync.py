"""Observe genuine mailbox sync by both installed clients, exclusively on a hosted test VM."""
from contextlib import closing, contextmanager
import os
import secrets
import sqlite3
import subprocess
import sys
import time

from candidate_mail import MailServer
from candidate_tls import loopback_tls
from candidate_vault import seed_accounts


def read(db):
    return closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True, timeout=2))


class Sync:
    def __init__(self, db, mail, accounts):
        self.db = db
        self.mail = mail
        self.accounts = accounts
        self.owner = accounts["password@waft.invalid"]
        self.messages = {}
        self.pending = set()
        self.phases = 0

    def persisted(self):
        with read(self.db) as db:
            rows = db.execute(
                "SELECT account_id,subject,id,thread_id,remote_uid,rfc_message_id FROM messages "
                "WHERE account_id IN (SELECT id FROM accounts WHERE provider!='demo') AND is_draft=0"
            ).fetchall()
            if len(rows) != len(self.messages) or {(uid, subject): fields for uid, subject, *fields in rows} != self.messages:
                raise RuntimeError("Messages changed while the app was stopped")
            if db.execute("SELECT count(*) FROM accounts WHERE provider!='demo' AND needs_reauth != 0").fetchone()[0]:
                raise RuntimeError("Stopped client flagged an account for reauthentication")

    def advance(self):
        if self.pending:
            raise RuntimeError("Previous sync did not complete")
        self.persisted()
        with read(self.db) as db:
            self.before = dict(db.execute("SELECT id,coalesce(last_synced_at,0) FROM accounts"))
        subjects = self.mail.advance()
        if subjects.keys() != self.accounts.keys():
            raise RuntimeError("Unexpected fixture account set")
        self.pending = {(self.accounts[email], subject) for email, subject in subjects.items()}
        if self.pending & self.messages.keys():
            raise RuntimeError("Reused an earlier sync challenge")

    def wait(self, proc, phase):
        # Only messages unique to this phase can satisfy the check. Also require
        # the client's own sync completion stamp, without writing it ourselves.
        end = time.monotonic() + 78
        due = {**self.messages, **dict.fromkeys(self.pending)}
        synced = received = 0
        try:
            while time.monotonic() < end:
                if not proc.is_running():
                    raise RuntimeError("App exited during sync")
                with read(self.db) as db:
                    accounts = db.execute("SELECT id,email,needs_reauth,coalesce(last_synced_at,0) "
                                          "FROM accounts WHERE provider!='demo'").fetchall()
                    if {email: uid for uid, email, _, _ in accounts} != self.accounts:
                        raise RuntimeError("Account identity changed")
                    if any(reauth for _, _, reauth, _ in accounts):
                        raise RuntimeError("Client requested a new login")
                    synced = sum(stamp > self.before[uid] for uid, _, _, stamp in accounts)
                    rows = db.execute(
                        "SELECT account_id,subject,id,thread_id,remote_uid,rfc_message_id FROM messages "
                        "WHERE account_id IN (SELECT id FROM accounts WHERE provider!='demo') AND is_draft=0"
                    ).fetchall()
                    received = len(rows)
                    if self.mail.ready() and synced == len(accounts) and received == len(due):
                        messages = {(uid, subject): fields for uid, subject, *fields in rows}
                        if messages.keys() != due.keys() or any(messages[k] != v for k, v in self.messages.items()):
                            raise RuntimeError("Prior message identity or synchronized subjects changed")
                        for (uid, subject), fields in messages.items():
                            found = db.execute(
                                "SELECT message_id FROM message_search WHERE account_id=? AND message_search MATCH ?",
                                (uid, 'subject:"' + subject.replace('"', '""') + '"')).fetchall()
                            if found != [(fields[0],)]:
                                raise RuntimeError("Message missing or duplicated in full-text search")
                        self.messages = messages
                        self.pending.clear()
                        self.phases += 1
                        print(f"{phase}: authenticated and synced={synced}, retained and searchable={received}",
                              flush=True)
                        return
                time.sleep(0.5)
            raise RuntimeError("Timed out waiting for authenticated mailbox sync")
        finally:
            print(f"{phase}: sync stamps={synced} received={received} {self.mail.summary()}", flush=True)


@contextmanager
def probe(db, mac_apps):
    if (os.getenv("RUNNER_ENVIRONMENT") != "github-hosted" or os.getenv("GITHUB_ACTIONS") != "true"
            or os.getenv("GITHUB_REPOSITORY") != "peng2132/WaftMail"
            or any(os.getenv(k) for k in ("GH_TOKEN", "GITHUB_TOKEN", "APPLE_CERTIFICATE", "TAURI_SIGNING_PRIVATE_KEY"))):
        raise RuntimeError("Use a disposable runner without publishing secrets")
    with read(db) as conn:
        if conn.execute("SELECT id,provider FROM accounts").fetchall() != [("demo-waftmail", "demo")]:
            raise RuntimeError("Expected only the newly initialized sample mailbox")
    if sys.platform == "linux":
        if not os.getenv("DBUS_SESSION_BUS_ADDRESS") or os.getenv("WAFT_X11_SESSION") != "1":
            raise RuntimeError("Expected a private desktop session")
        subprocess.run(["gnome-keyring-daemon", "--unlock", "--components=secrets"],
                       input=secrets.token_hex(20).encode(), check=True, timeout=30,
                       stdout=subprocess.DEVNULL)
    credentials = {kind + "@waft.invalid": secrets.token_hex(16) for kind in ("password", "appcode", "oauth")}
    with loopback_tls() as tls, MailServer(tls, credentials) as mail:
        with seed_accounts(db, mail.port, credentials, mac_apps) as ids:
            probe = Sync(db, mail, dict(zip(credentials, ids, strict=True)))
            yield probe
            probe.persisted()
            if probe.phases != 4 or probe.pending or len(probe.messages) != 12:
                raise RuntimeError("Incomplete account transition")
    print(f"{sys.platform}: four cold processes, 12 authenticated mailbox checks, cleanup finished", flush=True)
