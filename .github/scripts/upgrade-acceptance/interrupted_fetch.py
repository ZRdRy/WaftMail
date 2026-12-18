"""Interrupt the first GPUI IMAP literal on a disposable offline desktop.

The listener and all messages remain identical across the forced exit. Discard
observations from the interrupted connections so only a new client can pass.
"""
import os
import threading
import time

from candidate_mail import Session
from mail_profile import ACCOUNTS, PasswordMail
from profile_evidence import snapshot
from released_ui import require


class PausedRead:
    def __init__(self):
        self.started = threading.Event()
        self.release = threading.Event()
        self.logins = set()
        self.invalid = False
        self.first_at = None


class PartialSession(Session):
    def handle(self):
        # Bind each connection to its original generation. A late close
        # after the forced exit cannot count as a login by the next process.
        with self.server.lock:
            self.pause = self.server.pause
        super().handle()

    def record(self, event, user=None):
        if self.pause is None:
            return super().record(event, user)
        with self.server.lock:
            if event == "login" and user in ACCOUNTS:
                self.pause.logins.add(user)
            elif event in ("denied", "body", "unsupported", "tls_error"):
                self.pause.invalid = True

    def write(self, response):
        if (self.pause is None or not response.startswith(f"* {self.phase} FETCH (UID {self.phase} ")
                or " BODY[] {" not in response):
            return super().write(response)
        header, sep, literal = response.partition("\r\n")
        body = literal.removesuffix(")").encode("ascii")
        require(sep and literal.endswith(")") and len(body) > 32 and
                header.endswith("{" + str(len(body)) + "}"), "unexpected_imap_literal")
        # Withhold the end of every fresh body, including parallel requests.
        self.conn.sendall((header + sep).encode("ascii") + body[:len(body) // 2])
        with self.server.lock:
            if self.pause.first_at is None:
                self.pause.first_at = time.monotonic()
            self.pause.started.set()
        self.pause.release.wait(90)
        raise ConnectionAbortedError()


class InterruptedMail(PasswordMail):
    def __init__(self, context, credentials):
        super().__init__(context, credentials)
        self.pause = None
        self.RequestHandlerClass = PartialSession

    def __exit__(self, *args):
        if self.pause is not None:
            self.pause.release.set()
        super().__exit__(*args)

    def begin_transfer(self, sync):
        require((os.environ.get("WAFT_FAULTS") == "2" or os.environ.get("WAFT_LOCAL_ONLY") == "windows")
                and sync.mail is self and sync.phases == 2 and len(sync.pending) == 2
                and len(sync.messages) == 4, "wrong_transfer_start")
        with self.lock:
            require(len(self.messages) == 3 and self.pause is None and not self.auth and not self.fetch,
                    "transfer_started_early")
            self.pause = PausedRead()

    def interrupt(self, process, sync, baseline):
        pause = self.pause
        require(pause and pause.started.wait(55), "missing_partial_read")
        with self.lock:
            require(pause.logins and not pause.invalid and not self.fetch and not self.auth
                    and not self.counts["errors"], "unexpected_fetch_completion")
            require(time.monotonic() - pause.first_at < 15, "missed_interruption_window")
        require(process.is_running(), "already_exited")
        process.kill()
        status = process.wait(timeout=15)
        require(status != 0 if os.name == "nt" else status == -9, "not_interrupted")
        with self.lock:
            require(self.pause is pause and not pause.invalid and not self.fetch, "raced_delivery")
            self.pause = None
            pause.release.set()
        sync.persisted()
        require(snapshot(sync.db) == baseline, "changed_on_partial_message")
        require(len(sync.pending) == 2 and len(sync.messages) == 4, "challenge_replaced")
        print("proof partial_literal=1 login_before_interrupt=1 process_killed=1 "
              "prior_intact=4 pending=2 no_complete_new_body=1", flush=True)
