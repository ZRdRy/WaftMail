"""Provision three new receive-only IMAP fixtures on a disposable hosted desktop.

These are synthetic entries in the published schema. The original and upgraded
clients must both authenticate from cold start. No provider token refresh occurs.
"""
from contextlib import ExitStack, closing, contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import sqlite3
import subprocess
import sys
import time
import uuid


SERVICE = "app.waftmail.desktop"
FIXTURES = ["password@waft.invalid", "appcode@waft.invalid", "oauth@waft.invalid"]
FOLDERS = (
    ("inbox", "收件箱"), ("starred", "星标邮件"), ("snoozed", "稍后处理"),
    ("sent", "已发送"), ("drafts", "草稿箱"), ("archive", "归档"),
    ("spam", "垃圾邮件"), ("trash", "废纸篓"),
)


def call(*args, data=None):
    # Never include arguments, payloads or tool output in the job's failure log.
    try:
        result = subprocess.run(args, input=data, capture_output=True, timeout=30)
    except (OSError, subprocess.TimeoutExpired):
        raise RuntimeError(f"Unable to run {args[0]} for synthetic entries") from None
    if result.returncode:
        raise RuntimeError(f"{args[0]} failed for synthetic entries ({result.returncode})")
    return result.stdout


def mac_keychain(stack):
    keychain = Path(os.environ["RUNNER_TEMP"]) / f"waft-{uuid.uuid4()}.keychain-db"
    previous = call("security", "default-keychain", "-d", "user").decode().strip().strip('"')
    if not previous or keychain.exists():
        raise RuntimeError("Expected a fresh hosted keychain")
    password = secrets.token_hex(24)
    call("security", "create-keychain", "-p", password, keychain)
    stack.callback(call, "security", "delete-keychain", keychain)
    stack.callback(call, "security", "default-keychain", "-d", "user", "-s", previous)
    call("security", "default-keychain", "-d", "user", "-s", keychain)
    call("security", "unlock-keychain", "-p", password, keychain)
    return keychain


def store(stack, uid, payload, keychain, binaries):
    if sys.platform == "darwin":
        # Only the two installed Waft executables can read these new items.
        call("security", "add-generic-password", "-a", uid, "-s", SERVICE,
             "-T", binaries[0], "-T", binaries[1], "-w", payload, keychain)
    elif sys.platform == "win32":
        root = Path(os.environ["LOCALAPPDATA"]) / SERVICE / "account-secrets"
        root.mkdir(parents=True, exist_ok=True)
        path = root / (hashlib.sha256(uid.encode()).hexdigest() + ".bin")
        encrypted = call("pwsh", "-NoProfile", "-NonInteractive", "-Command", """
            $ErrorActionPreference = 'Stop'
            $bytes = [Text.Encoding]::UTF8.GetBytes([Console]::In.ReadToEnd())
            $blob = [Security.Cryptography.ProtectedData]::Protect(
                $bytes, $null, [Security.Cryptography.DataProtectionScope]::CurrentUser)
            [Console]::OpenStandardOutput().Write($blob, 0, $blob.Length)
        """, data=payload.encode())
        if not encrypted:
            raise RuntimeError("No DPAPI output")
        with path.open("xb") as f:
            stack.callback(path.unlink)
            f.write(encrypted)
    elif sys.platform == "linux":
        attrs = ("target", "default", "service", SERVICE, "username", uid)
        call("secret-tool", "store", "--label=Waft hosted upgrade fixture", *attrs, data=payload.encode())
        stack.callback(call, "secret-tool", "clear", *attrs)
    else:
        raise RuntimeError("Unsupported system store")


@contextmanager
def seed_accounts(db, port, passwords, mac_apps):
    if (os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted"
            or os.environ.get("GITHUB_REPOSITORY") != "peng2132/WaftMail"
            or db.name != "waftmail.sqlite" or db.parent.name != SERVICE or not db.is_file()
            or db.is_symlink() or db.parent.is_symlink()
            or list(passwords) != FIXTURES or not isinstance(port, int) or not 1024 <= port <= 65535
            or not all(re.fullmatch(r"[0-9a-f]{32}", v) for v in passwords.values())):
        raise RuntimeError("Expected disposable hosted profile and synthetic mailboxes")
    if sys.platform == "darwin":
        root = Path(os.environ["RUNNER_TEMP"]).resolve()
        if len(mac_apps) != 2 or not all(p.is_file() and p.resolve().is_relative_to(root)
                                        and p.name == "Waft" for p in mac_apps):
            raise RuntimeError("Only the two disposable installed applications can use this fixture")
    if sys.platform == "linux" and not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        raise RuntimeError("Expected a private Secret Service session")
    config = dict(imapHost="127.0.0.1", imapPort=port, imapTls=True, needsImapId=False,
                  receiveOnly=True, smtpHost="", smtpPort=0, smtpTls="", oauthClientId=None)
    ids = [str(uuid.uuid4()) for _ in passwords]
    now = int(time.time() * 1000)
    with ExitStack() as stack:
        with closing(sqlite3.connect(db.as_uri() + "?mode=rw", uri=True)) as conn, conn:
            if conn.execute("SELECT id,provider FROM accounts").fetchall() != [("demo-waftmail", "demo")]:
                raise RuntimeError("Expected the old client's untouched demo mailbox")
            conn.execute("PRAGMA foreign_keys=ON")
            keychain = mac_keychain(stack) if sys.platform == "darwin" else None
            for index, (email, uid) in enumerate(zip(passwords, ids, strict=True)):
                token = email == "oauth@waft.invalid"
                secret = dict(password=None if token else passwords[email],
                              accessToken=passwords[email] if token else None,
                              refreshToken=secrets.token_hex(16) if token else None,
                              expiresAt=now + 86_400_000 if token else None,
                              clientId="local-fixture" if token else None)
                store(stack, uid, json.dumps(secret, separators=(",", ":")), keychain, mac_apps)
                conn.execute("""INSERT INTO accounts
                    (id,email,display_name,provider,auth_method,signature,server_config_json,created_at)
                    VALUES (?,?,?,'customImap',?,?,?,?)""",
                    (uid, email, f"Fixture {index}", "oauth" if token else "password",
                     f"Test signature {index}", json.dumps(config), now + index))
                conn.executemany("""INSERT INTO folders
                    (id,account_id,name,remote_name,role,is_pinned,sort_order,is_system)
                    VALUES (?,?,?,?,?,?,?,1)""",
                    [(f"{uid}:{role}", uid, name, role.upper(), role, int(order <= 6), order)
                     for order, (role, name) in enumerate(FOLDERS, 1)])
        print(f"{sys.platform}: 3 synthetic receive-only entries in platform store", flush=True)
        yield ids
    print(f"{sys.platform}: synthetic platform entries removed", flush=True)
