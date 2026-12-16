"""Compare the seeded mailbox before replacement, after installation and after restart."""
import hashlib
import json
from pathlib import Path
import sqlite3
import sys


def snapshot(root):
    database = root / "data/waftmail.sqlite"
    queries = {
        "accounts": "id FROM accounts ORDER BY id",
        "messages": "id, thread_id, subject, date, snippet FROM messages ORDER BY id",
        "drafts": "message_id, request, state FROM draft_payloads ORDER BY message_id",
        "bodies": "message_id, html, text FROM message_bodies ORDER BY message_id",
        "attachments": "id, message_id, filename, size FROM attachments ORDER BY id",
    }
    result = {}
    with sqlite3.connect(database.as_uri() + "?mode=ro", uri=True) as connection:
        if connection.execute("PRAGMA integrity_check").fetchall() != [("ok",)]:
            raise ValueError("Database integrity check failed")
        if connection.execute("PRAGMA foreign_key_check").fetchone():
            raise ValueError("Broken foreign keys")
        for name, columns in queries.items():
            rows = connection.execute("SELECT " + columns).fetchall()
            if not rows:
                raise ValueError(f"Missing sample {name}")
            result[name] = [len(rows), hashlib.sha256(repr(rows).encode()).hexdigest()]
        drafts = connection.execute(
            "SELECT 1 FROM draft_payloads WHERE request LIKE '%Typed just before restarting.%' "
            "AND request LIKE '%reader@example.test%'"
        ).fetchall()
        if len(drafts) != 1:
            raise ValueError("Expected exactly one saved draft with the typed body and recipient")
    return result


if __name__ == "__main__":
    root = Path(sys.argv[1])
    stage = sys.argv[2]
    actual = snapshot(root)
    before = root / "snapshot.json"
    if stage == "before":
        before.write_text(json.dumps(actual))
    elif json.loads(before.read_text()) != actual:
        raise ValueError(f"Mailbox data changed at {stage}")
    print(stage, "verified", {key: value[0] for key, value in actual.items()})
