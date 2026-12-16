"""Read-only loopback IMAP for the three synthetic RC upgrade accounts."""
import base64
import collections
from datetime import datetime, timezone
from email.utils import format_datetime
import hmac
import os
import secrets
import shlex
import socketserver
import ssl
import threading


OAUTH = "oauth@waft.invalid"
USERS = {"password@waft.invalid", "appcode@waft.invalid", OAUTH}
CAPABILITY = "IMAP4rev1 AUTH=XOAUTH2"


class MailServer(socketserver.ThreadingTCPServer):
    daemon_threads = True
    request_queue_size = 32

    def __init__(self, context, credentials):
        if (os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted"
                or credentials.keys() != USERS or not all(credentials.values())):
            raise RuntimeError("Expected disposable GitHub runner and synthetic accounts")
        self.context = context
        self.credentials = dict(credentials)
        self.lock = threading.Lock()
        self.messages = []
        self.counts = collections.Counter()
        self.auth = set()
        self.fetch = set()
        super().__init__(("127.0.0.1", 0), Session)
        self.port = self.server_address[1]

    def __enter__(self):
        self.listener = threading.Thread(target=self.serve_forever, daemon=True)
        self.listener.start()
        return self

    def __exit__(self, *args):
        self.shutdown()
        self.listener.join()
        self.server_close()

    def advance(self):
        now = datetime.now(timezone.utc)
        subjects = {user: "waftprobe " + secrets.token_hex(10) for user in USERS}
        with self.lock:
            self.messages.append((now, subjects))
            self.counts.clear()
            self.auth.clear()
            self.fetch.clear()
        return subjects.copy()

    def mark(self, phase, event, user=None):
        with self.lock:
            if phase != len(self.messages):
                return
            self.counts[event] += 1
            if event == "login":
                self.auth.add(user)
            if event == "body":
                self.fetch.add(user)

    def ready(self):
        with self.lock:
            return self.auth == self.fetch == USERS and not self.counts["denied"]

    def summary(self):
        with self.lock:
            counts = " ".join(f"{key}={self.counts[key]}" for key in
                              ("tls", "no_cipher", "tls_error", "denied", "list", "flags", "unsupported", "errors"))
            return f"{counts} authenticated={len(self.auth)} xoauth2={int(OAUTH in self.auth)} fetched={len(self.fetch)}"

    def handle_error(self, request, client_address):
        # Do not forward exceptions with user input from a request to Actions logs.
        with self.lock:
            self.counts["errors"] += 1


class Session(socketserver.BaseRequestHandler):
    def handle(self):
        with self.server.lock:
            self.messages = self.server.messages.copy()
        self.phase = len(self.messages)
        self.request.settimeout(25)
        try:
            conn = self.server.context.wrap_socket(self.request, server_side=True)
        except OSError as exc:
            self.record("no_cipher" if getattr(exc, "reason", "") == "NO_SHARED_CIPHER" else "tls_error")
            return
        self.record("tls")
        with conn, conn.makefile("rb") as stream:
            self.stream = stream
            self.conn = conn
            try:
                self.session()
            except OSError:
                # The client can close a watcher when the runner ends a phase.
                return

    def record(self, event, user=None):
        self.server.mark(self.phase, event, user)

    def write(self, response):
        self.conn.sendall((response + "\r\n").encode("ascii"))

    def authenticate(self, verb, rest):
        credentials = self.server.credentials
        if verb == "LOGIN":
            user, password = shlex.split(rest)
            if user in credentials and user != OAUTH and hmac.compare_digest(password, credentials[user]):
                return user
        elif verb == "AUTHENTICATE":
            mechanism, _, initial = rest.partition(" ")
            if mechanism.upper() == "XOAUTH2":
                if not initial:
                    self.write("+ ")
                    initial = self.stream.readline(4096).strip()
                wanted = f"user={OAUTH}\x01auth=Bearer {credentials[OAUTH]}\x01\x01".encode()
                if hmac.compare_digest(base64.b64decode(initial, validate=True), wanted):
                    return OAUTH
        return None

    def session(self):
        self.write(f"* OK [CAPABILITY {CAPABILITY}] loopback ready")
        user = None
        selected = False
        for _ in range(100):
            line = self.stream.readline(4096)
            if not line:
                return
            tag, command = line.decode("ascii").strip().split(" ", 1)
            verb, _, rest = command.partition(" ")
            verb = verb.upper()
            done = f"{tag} OK completed"
            if verb == "CAPABILITY":
                self.write("* CAPABILITY " + CAPABILITY)
            elif verb == "LOGOUT":
                self.write("* BYE logout")
                self.write(done)
                return
            elif user is None:
                user = self.authenticate(verb, rest)
                if not user:
                    self.record("denied")
                    self.write(f"{tag} NO [AUTHENTICATIONFAILED] denied")
                    return
                self.record("login", user)
            elif verb == "LIST":
                self.write(r'* LIST (\HasNoChildren) "/" "INBOX"')
                self.record("list")
            elif verb in ("EXAMINE", "SELECT") and rest.strip('"').upper() == "INBOX":
                selected = True
                self.write(f"* {self.phase} EXISTS")
                self.write("* 0 RECENT")
                self.write(r"* FLAGS (\Answered \Flagged \Deleted \Seen \Draft)")
                self.write("* OK [UIDVALIDITY 17] stable")
                self.write(f"* OK [UIDNEXT {self.phase + 1}] next")
                done = f"{tag} OK [READ-ONLY] selected"
            elif selected and command.upper().startswith("UID FETCH "):
                self.fetch(user, command.split(" ", 2)[2])
            elif selected and command.upper() == "UID SEARCH ALL":
                self.write("* SEARCH " + " ".join(map(str, range(1, self.phase + 1))))
            elif verb in ("CLOSE", "UNSELECT"):
                selected = False
            elif verb not in ("NOOP", "CHECK"):
                self.record("unsupported")
                done = f"{tag} BAD unsupported"
            self.write(done)

    def fetch(self, user, query):
        sequence, items = query.upper().split(" ", 1)
        for uid, (date, subjects) in enumerate(self.messages, 1):
            if sequence != "1:*" and str(uid) not in sequence.split(","):
                continue
            flags = r"\Seen \Flagged" if uid == 1 else ""
            row = f"* {uid} FETCH (UID {uid} FLAGS ({flags})"
            if "INTERNALDATE" in items:
                row += f' INTERNALDATE "{date:%d-%b-%Y %H:%M:%S} +0000"'
            body = "BODY.PEEK[]" in items or "BODY[]" in items
            if body:
                subject = subjects[user]
                message = (f"From: probe@waft.invalid\r\nTo: {user}\r\nDate: {format_datetime(date)}\r\n"
                           f"Subject: {subject}\r\nMessage-ID: <{subject.split()[1]}@waft.invalid>\r\n"
                           f"Content-Type: text/plain; charset=us-ascii\r\n\r\n{subject}\r\n")
                row += f" BODY[] {{{len(message)}}}\r\n{message}"
            self.write(row + ")")
            if uid == self.phase:
                self.record("body" if body else "flags", user)
