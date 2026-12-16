#!/usr/bin/env python3
"""Builds the benchmark's synthetic mailbox once (the "golden" data directory) and the plan the
drivers read (PROTOCOL.md). Both clients are later given byte-identical copies of it.

1. The native client seeds an empty data directory with the sample mailbox and N more made-up
   conversations (`--seed-large N`, waftmail_core::sample::seed_large_mailbox: the desktop's
   own database code writes every row). All accounts are made up (example.test / *.example);
   no server is ever contacted (the native client runs no sync for them, the desktop copy's
   patch turns sync off).
2. This script then gives the made-up conversations realistic bodies: the newest message of
   each one gets one of the synthetic HTML mails in fixtures/mail (bank statements,
   newsletters, nested tables, …) in rotation, instead of three short paragraphs. Further down
   the unified Inbox (past the 1000 mails the reading run opens) it makes:
   - one complex HTML mail (six of the fixtures' bodies and styles in one document),
   - 30 image-heavy mails (8 distinct JPEG photos each, inline as data: URIs),
   - 30 English mails to translate (fixture 21, each sentence made unique to its mail, as
     translations are cached by their text) and one short simple mail.
3. The settings row both clients read: remote images blocked (the fixtures name made-up
   remote hosts; WebKit would otherwise try them through the system proxy), close to the
   background on, everything else the defaults.

Usage: seed.py <out dir> <native binary> [conversations, default 3000]
Writes <out>/data (the data directory), <out>/plan.json and <out>/READY.
"""
import base64
import io
import json
import os
import random
import re
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
NATIVE = HERE.parent.parent
FIXTURES = NATIVE / "fixtures" / "mail"

SETTINGS = {
    "language": "zh-CN", "theme": "system", "listDensity": "card", "shortcutPreset": "modern",
    "blockRemoteImages": True, "blockTrackers": True, "darkenMessages": True, "sendDelaySeconds": 0,
    "newMailNotifications": True, "signInNotch": True, "markReadOnOpen": True,
    "archiveAfterReply": False, "confirmBeforeTrash": False, "textZoom": 1.0, "syncWindowDays": None,
    "closeToTray": True, "launchAtLogin": False, "startMinimized": False, "menuBarMode": False,
    "autoExtractTodos": False, "todoScanHours": 48, "todoRules": "",
}

COMPLEX_PARTS = [
    "01-bank-statement-zh.html", "09-marketing-promo-en.html", "10-newsletter-articles-en.html",
    "12-nested-table-report.html", "13-wide-table-1440.html", "23-modern-flex-grid-newsletter.html",
]


def html_to_text(html: str) -> str:
    html = re.sub(r"(?is)<(style|script|head)[^>]*>.*?</\1>", " ", html)
    text = re.sub(r"(?s)<[^>]+>", " ", html)
    return re.sub(r"\s+", " ", text).strip()


def seed_native(data: Path, binary: str, conversations: int) -> None:
    data.mkdir(parents=True, exist_ok=True)
    if (data / "waftmail.sqlite").exists():
        raise SystemExit(f"{data} already has a database")
    # `binary` is bench.py's private copy of the client, so no build can replace it meanwhile.
    cmd = [binary, "--data-dir", str(data), "--seed-large", str(conversations), "--hidden"]
    proc = subprocess.Popen(cmd, stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
    deadline = time.time() + 900
    for line in proc.stderr:
        sys.stderr.write("  native: " + line)
        if line.startswith("seeded "):
            break
        if time.time() > deadline:
            break
    time.sleep(3)
    proc.terminate()
    try:
        proc.wait(10)
    except subprocess.TimeoutExpired:
        proc.kill()


def jpeg(rng: random.Random, width: int, height: int) -> bytes:
    """A made-up photo: soft gradients, shapes and grain, so it compresses like one."""
    import numpy as np
    from PIL import Image, ImageDraw, ImageFilter

    y, x = np.mgrid[0:height, 0:width].astype(np.float32)
    base = np.stack([
        128 + 100 * np.sin(x / rng.uniform(40, 160) + rng.uniform(0, 6)) * np.cos(y / rng.uniform(40, 160)),
        128 + 100 * np.sin((x + y) / rng.uniform(60, 200) + rng.uniform(0, 6)),
        128 + 100 * np.cos(y / rng.uniform(30, 120) + rng.uniform(0, 6)),
    ], axis=-1)
    noise = np.random.default_rng(rng.randrange(1 << 30)).normal(0, 18, (height, width, 3))
    img = Image.fromarray(np.clip(base + noise, 0, 255).astype(np.uint8))
    draw = ImageDraw.Draw(img)
    for _ in range(12):
        x0, y0 = rng.randrange(width), rng.randrange(height)
        r = rng.randrange(20, 140)
        color = tuple(rng.randrange(256) for _ in range(3))
        draw.ellipse([x0 - r, y0 - r, x0 + r, y0 + r], fill=color)
    img = img.filter(ImageFilter.GaussianBlur(1.2))
    out = io.BytesIO()
    img.save(out, "JPEG", quality=82)
    return out.getvalue()


def image_mail(n: int) -> str:
    rng = random.Random(1000 + n)
    cells = []
    for k in range(8):
        w, h = (1200, 800) if k == 0 else (600, 400)
        data = base64.b64encode(jpeg(rng, w, h)).decode()
        cells.append(
            f'<tr><td style="padding:8px 0"><img src="data:image/jpeg;base64,{data}" width="{min(w, 600)}" '
            f'style="display:block;width:100%;max-width:600px;height:auto;border-radius:8px" alt="photo {k + 1}">'
            f'<p style="margin:6px 0 0;color:#555;font-size:13px">Photo {k + 1} of the set, number {n + 1}.</p></td></tr>'
        )
    return (
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>body{margin:0;background:#f4f4f4}"
        ".wrap{max-width:600px;margin:0 auto;background:#fff;font-family:-apple-system,Helvetica,sans-serif}</style></head>"
        f"<body><div class=\"wrap\"><h1 style=\"font-size:22px;padding:16px 0 0\">Lumen Photo Weekly #{n + 1}</h1>"
        "<p>Eight new pictures from the community this week.</p>"
        f"<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\">{''.join(cells)}</table>"
        "<p style=\"color:#888;font-size:12px\">You receive this because you follow Lumen Photo (a made-up sender).</p>"
        "</div></body></html>"
    )


def complex_mail() -> str:
    styles, bodies = [], []
    for name in COMPLEX_PARTS:
        html = (FIXTURES / name).read_text(encoding="utf-8")
        styles += re.findall(r"(?is)<style[^>]*>.*?</style>", html)
        body = re.search(r"(?is)<body[^>]*>(.*)</body>", html)
        bodies.append(f"<section data-part=\"{name}\">{body.group(1) if body else html}</section>")
    return "<!DOCTYPE html><html><head><meta charset=\"utf-8\">" + "".join(styles) + "</head><body>" + "<hr>".join(bodies) + "</body></html>"


def distinct_english(html: str, n: int) -> str:
    """Fixture 21 with every sentence of its body made unique to mail `n`. Translations are
    cached by their segments, so identical mails would be translated once and then come
    from the cache; each of these goes to the model."""
    head, sep, body = html.partition("<body")
    body = re.sub(r">([^<>]*[A-Za-z]{3,}[^<>]*)<", lambda m: f">{m.group(1).rstrip()} (issue {n + 1})<", body)
    return head + sep + body


def set_body(db: sqlite3.Connection, message_id: str, html: str) -> None:
    text = html_to_text(html)
    db.execute(
        "UPDATE message_bodies SET html=?, text=?, content_bytes=? WHERE message_id=?",
        (html, text, len(html.encode()) + len(text.encode()), message_id),
    )


def newest_message(db: sqlite3.Connection, thread_id: str) -> str:
    return db.execute("SELECT id FROM messages WHERE thread_id=? ORDER BY date DESC LIMIT 1", (thread_id,)).fetchone()[0]


def main() -> None:
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    out = Path(sys.argv[1]).resolve()
    if "app.waftmail" in str(out):
        raise SystemExit("refusing a path under the installed app's data")
    binary = sys.argv[2]
    conversations = int(sys.argv[3]) if len(sys.argv) > 3 else 3000
    data = out / "data"
    seed_native(data, binary, conversations)
    db = sqlite3.connect(data / "waftmail.sqlite")
    accounts = db.execute("SELECT id, email FROM accounts").fetchall()
    for _, email in accounts:
        if not (email.endswith(".test") or email.endswith(".example")):
            raise SystemExit(f"unexpected account {email}")

    # Realistic bodies for the made-up conversations, newest message of each.
    fixtures = sorted(p for p in FIXTURES.glob("*.html"))
    bodies = [p.read_text(encoding="utf-8") for p in fixtures]
    large = db.execute(
        "SELECT m.thread_id, m.id FROM messages m WHERE m.rfc_message_id LIKE '<large.%' "
        "AND m.date = (SELECT MAX(date) FROM messages WHERE thread_id = m.thread_id)"
    ).fetchall()
    for k, (_, mid) in enumerate(sorted(large)):
        set_body(db, mid, bodies[k % len(bodies)])

    # The unified Inbox, newest first, as both lists show it.
    inbox = [r[0] for r in db.execute(
        "SELECT id FROM threads WHERE in_inbox=1 AND is_trash=0 AND is_spam=0 AND is_draft=0 "
        "AND snooze_until IS NULL ORDER BY last_date DESC"
    )]
    print(f"unified inbox: {len(inbox)} conversations; {len(large)} bodies replaced")
    if len(inbox) < 1400:
        raise SystemExit("not enough conversations in the Inbox; seed more")
    simple = inbox[1050]
    set_body(db, newest_message(db, simple), "<div style=\"font-family:-apple-system,sans-serif\"><p>Hi,</p><p>Short note: the meeting moved to 3 pm.</p><p>Thanks</p></div>")
    complex_id = inbox[1100]
    set_body(db, newest_message(db, complex_id), complex_mail())
    images = inbox[1200:1230]
    for n, tid in enumerate(images):
        set_body(db, newest_message(db, tid), image_mail(n))
    translate = inbox[1300:1330]
    english = (FIXTURES / "21-translation-sample-en.html").read_text(encoding="utf-8")
    for n, tid in enumerate(translate):
        set_body(db, newest_message(db, tid), distinct_english(english, n))

    db.execute("INSERT OR REPLACE INTO kv_settings (key, value_json) VALUES ('app_settings', ?)", (json.dumps(SETTINGS, separators=(",", ":")),))
    # No window frame from the seeding run: both clients open at their default 1280×820.
    db.execute("DELETE FROM kv_settings WHERE key LIKE 'ui.native.window%'")
    db.commit()
    db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    db.execute("VACUUM")
    db.close()
    # Nor the seeding run's single-instance files.
    for extra in ("waftmail.sqlite-wal", "waftmail.sqlite-shm", "native-instance", "native-instance.lock"):
        try:
            os.remove(data / extra)
        except FileNotFoundError:
            pass

    plan = {
        "complex": complex_id,
        "simple": simple,
        "images": images,
        "translate": translate,
        "accounts": [a for a, _ in sorted(accounts)],
    }
    (out / "plan.json").write_text(json.dumps(plan, indent=1))
    sizes = {p.name: p.stat().st_size for p in data.iterdir() if p.is_file()}
    print(f"golden data: {sizes}")
    (out / "READY").write_text("ok\n")


if __name__ == "__main__":
    main()
