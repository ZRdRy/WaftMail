"""Observe two synthetic accounts created through the installed release, never seed secrets."""
import json
import re

from candidate_mail import MailServer
from candidate_sync import Sync, read
from released_ui import require

SERVICE = "app.waftmail.desktop"
ACCOUNTS = ("password@waft.invalid", "appcode@waft.invalid")


class PasswordMail(MailServer):
    """The third fixture identity may never authenticate in this test."""
    def advance(self):
        subjects = super().advance()
        return {name: subjects[name] for name in ACCOUNTS}

    def ready(self):
        with self.lock:
            return self.auth == self.fetch == set(ACCOUNTS) and not self.counts["denied"]


def read_profiles(db, port, *, outgoing=None):
    with read(db) as conn:
        rows = conn.execute("SELECT id,email,provider,auth_method,needs_reauth,server_config_json "
                            "FROM accounts WHERE provider!='demo'").fetchall()
        require(conn.execute("PRAGMA quick_check").fetchall() == [("ok",)], "sqlite_integrity")
    identities = {}
    for uid, name, provider, method, needs_login, config in rows:
        require(name in ACCOUNTS and name not in identities and re.fullmatch(r"acc-[0-9a-f-]{36}", uid)
                and method == "password" and provider == "customImap" and not needs_login, "profile_identity")
        settings = json.loads(config)
        require(settings["imapHost"] == "127.0.0.1" and settings["imapPort"] == port
                and settings["imapTls"] is True and "pop3" not in settings, "profile_endpoints")
        if outgoing is not None and name == ACCOUNTS[0]:
            require(outgoing > 1024 and settings.get("receiveOnly", False) is False
                    and settings["smtpHost"] == "127.0.0.1" and settings["smtpPort"] == outgoing
                    and settings["smtpTls"] == "tls", "outgoing_endpoints")
        else:
            require(settings["receiveOnly"] is True and settings["smtpHost"] == ""
                    and settings["smtpPort"] == 0 and settings["smtpTls"] == "", "receive_only_endpoints")
        identities[name] = uid
    require(set(identities) == set(ACCOUNTS) and len(set(identities.values())) == 2, "profile_count")
    return identities


def check_profiles(db, port, stored, *, outgoing=None):
    identities = read_profiles(db, port, outgoing=outgoing)
    items = set()
    for uid in identities.values():
        refs = stored(uid)
        require(len(refs) == 1 and items.isdisjoint(refs), "missing_separate_vault_entries")
        items.update(refs)
    require(stored() == items, "unexpected_store_items")
    return identities


def first_sync(db, mail, accounts, challenge, first):
    sync = Sync(db, mail, accounts)
    sync.before = dict.fromkeys(accounts.values(), 0)
    sync.pending = {(accounts[name], subject) for name, subject in challenge.items()}
    sync.first_inbox = {(uid, subject, f"{uid}:inbox") for uid, subject in sync.pending}
    sync.wait(first, "old_ui")
    return sync
