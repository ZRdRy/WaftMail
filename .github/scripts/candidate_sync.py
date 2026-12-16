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
        self.first_inbox = set()
        self.pending = set()
        self.phases = 0

    def check_first_inbox(self, db):
        # The loopback IMAP server always returns UID 1 as Seen and Flagged in
        # INBOX, epoch 17. Later messages can be marked read by opening them.
        rows = db.execute(
            "SELECT m.account_id,m.subject,m.folder_id FROM messages m "
            "JOIN folders f ON f.id=m.folder_id AND f.account_id=m.account_id "
            "WHERE m.remote_uid=1 AND m.uid_validity=17 AND f.uid_validity=17 "
            "AND f.remote_name='INBOX' AND f.role='inbox' AND m.in_inbox=1 "
            "AND m.is_unread=0 AND m.is_starred=1 AND m.is_draft=0 "
            "AND m.account_id IN (SELECT id FROM accounts WHERE provider!='demo')"
        ).fetchall()
        if len(rows) != len(self.accounts) or set(rows) != self.first_inbox:
            raise RuntimeError("First message lost its read/star flags, inbox or IMAP identity")

    def persisted(self):
        with read(self.db) as db:
            rows = db.execute(
                "SELECT account_id,subject,id,thread_id,remote_uid,rfc_message_id FROM messages "
                "WHERE account_id IN (SELECT id FROM accounts WHERE provider!='demo') AND is_draft=0"
            ).fetchall()
            if len(rows) != len(self.messages) or {(uid, subject): fields for uid, subject, *fields in rows} != self.messages:
                raise RuntimeError("Messages changed while the app was stopped")
            if self.phases:
                self.check_first_inbox(db)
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
        if not self.phases:
            # candidate_vault seeds the inbox with this account-scoped ID.
            self.first_inbox = {(uid, subject, f"{uid}:inbox") for uid, subject in self.pending}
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
                        self.check_first_inbox(db)
                        for (uid, subject), fields in messages.items():
                            found = db.execute(
                                "SELECT message_id FROM message_search WHERE account_id=? AND message_search MATCH ?",
                                (uid, 'subject:"' + subject.replace('"', '""') + '"')).fetchall()
                            if found != [(fields[0],)]:
                                raise RuntimeError("Message missing or duplicated in full-text search")
                        self.messages = messages
                        self.pending.clear()
                        self.phases += 1
                        print(f"{phase}: authenticated and synced={synced}, retained and searchable={received}, "
                              f"read and starred in original inbox={len(self.first_inbox)}",
                              flush=True)
                        return
                time.sleep(0.5)
            raise RuntimeError("Timed out waiting for authenticated mailbox sync")
        finally:
            print(f"{phase}: sync stamps={synced} received={received} {self.mail.summary()}", flush=True)


def check_runner():
    if (os.getenv("RUNNER_ENVIRONMENT") != "github-hosted" or os.getenv("GITHUB_ACTIONS") != "true"
            or os.getenv("GITHUB_REPOSITORY") != "peng2132/WaftMail"
            or any(os.getenv(k) for k in ("GH_TOKEN", "GITHUB_TOKEN", "APPLE_CERTIFICATE", "TAURI_SIGNING_PRIVATE_KEY"))):
        raise RuntimeError("Use a disposable runner without publishing secrets")


def prepare_secret_service():
    # Start the vault before WebKit/xdg-desktop-portal can D-Bus activate a
    # locked daemon and route a headless runner into the system password dialog.
    check_runner()
    if sys.platform != "linux" or not os.getenv("DBUS_SESSION_BUS_ADDRESS") or os.getenv("WAFT_X11_SESSION") != "1":
        raise RuntimeError("Expected a private Linux desktop session")
    subprocess.run(["gnome-keyring-daemon", "--unlock", "--components=secrets"],
                   input=secrets.token_hex(20).encode(), check=True, timeout=30,
                   stdout=subprocess.DEVNULL)
    command = ["gdbus", "call", "--session", "--dest", "org.freedesktop.secrets", "--object-path"]
    service = "/org/freedesktop/secrets"
    login = service + "/collection/login"
    locked = subprocess.check_output([*command, login, "--method", "org.freedesktop.DBus.Properties.Get",
                                      "org.freedesktop.Secret.Collection", "Locked"], text=True, timeout=10)
    if "<false>" not in locked:
        raise RuntimeError("Private login collection did not unlock")
    subprocess.run([*command, service, "--method", "org.freedesktop.Secret.Service.SetAlias",
                    "default", login], check=True, timeout=10, stdout=subprocess.DEVNULL)
    print("Private Secret Service unlocked before first launch", flush=True)


@contextmanager
def probe(db, mac_apps):
    check_runner()
    with read(db) as conn:
        if conn.execute("SELECT id,provider FROM accounts").fetchall() != [("demo-waftmail", "demo")]:
            raise RuntimeError("Expected only the newly initialized sample mailbox")
    credentials = {kind + "@waft.invalid": secrets.token_hex(16) for kind in ("password", "appcode", "oauth")}
    with loopback_tls() as tls, MailServer(tls, credentials) as mail:
        with seed_accounts(db, mail.port, credentials, mac_apps) as ids:
            probe = Sync(db, mail, dict(zip(credentials, ids, strict=True)))
            yield probe
            probe.persisted()
            if probe.phases != 4 or probe.pending or len(probe.messages) != 12:
                raise RuntimeError("Incomplete account transition")
    print(f"{sys.platform}: four cold processes, 12 authenticated mailbox checks, cleanup finished", flush=True)
