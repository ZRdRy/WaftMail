"""No-delivery TLS fixture. Only an EHLO, the local AUTH check and QUIT can succeed."""
import base64
import hmac
import os
import socket
import socketserver
import ssl
import threading
from contextlib import contextmanager

from released_ui import require


class LoginOnly(socketserver.ThreadingTCPServer):
    daemon_threads = True

    def __init__(self, context, user, secret):
        private = (os.name == "nt" and os.environ.get("WAFT_LOCAL_ONLY") == "windows") or (
            os.name == "posix" and os.environ.get("WAFT_FAULTS") == "2"
            and {name for _, name in socket.if_nameindex()} == {"lo"})
        require(private and user == "password@waft.invalid" and len(secret) == 32
                and os.environ.get("GITHUB_REPOSITORY") == "peng2132/WaftMail"
                and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted",
                "auth_fixture")
        self.context = context
        self._user = user.encode("ascii")
        self._secret = secret.encode("ascii")
        self.success = threading.Event()
        self.failure = threading.Event()
        self.delivery = threading.Event()
        super().__init__(("127.0.0.1", 0), Session)
        self.port = self.server_address[1]

    def __enter__(self):
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)
        self.thread.start()
        return self

    def __exit__(self, *args):
        self.shutdown()
        self.thread.join()
        self.server_close()
        print(f"proof smtp_authenticated={int(self.success.is_set())} smtp_failed={int(self.failure.is_set())} "
              f"envelope_attempts={int(self.delivery.is_set())}", flush=True)
        require(not self.delivery.is_set(), "smtp_envelope_attempt")
        if args[0] is None:
            require(self.success.is_set() and not self.failure.is_set(), "no_authentication")

    def handle_error(self, request, client_address):
        self.failure.set()


class Session(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(12)
        server = self.server
        with server.context.wrap_socket(self.request, server_side=True) as tls, tls.makefile("rb") as stream:
            tls.sendall(b"220 local.test ESMTP\r\n")
            greeting = False
            for _ in range(8):
                line = stream.readline(4096)
                if not line:
                    return
                verb, _, rest = line.rstrip(b"\r\n").partition(b" ")
                if verb == b"EHLO":
                    greeting = True
                    tls.sendall(b"250-local.test\r\n250 AUTH PLAIN\r\n")
                elif verb == b"AUTH" and greeting and rest.split(b" ", 1)[0] == b"PLAIN":
                    answer = rest.partition(b" ")[2]
                    if not answer:
                        tls.sendall(b"334 \r\n")
                        answer = stream.readline(1024).strip()
                    values = base64.b64decode(answer, validate=True).split(b"\x00")
                    if (len(values) != 3 or values[0] not in (b"", server._user) or values[1] != server._user
                            or not hmac.compare_digest(server._secret, values[2])):
                        server.failure.set()
                        tls.sendall(b"535 Invalid synthetic credential\r\n")
                        return
                    server.success.set()
                    tls.sendall(b"235 2.7.0 Authentication successful\r\n")
                elif verb == b"QUIT":
                    tls.sendall(b"221 2.0.0 Closing\r\n")
                    return
                else:
                    if verb.upper() in (b"MAIL", b"RCPT", b"DATA", b"BDAT"):
                        server.delivery.set()
                    server.failure.set()
                    tls.sendall(b"554 Command not supported\r\n")
                    return
            server.failure.set()


@contextmanager
def refusal(context):
    """This negative fixture can neither read a password nor accept a message."""
    require(os.environ.get("WAFT_INBOX_ONLY") == "1" and os.environ.get("WAFT_FAULTS") == "2"
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and {name for _, name in socket.if_nameindex()} == {"lo"}, "wrong_rejection_guest")
    no_cipher = threading.Event()
    unexpected = threading.Event()

    class Refusal(socketserver.BaseRequestHandler):
        def handle(self):
            self.request.settimeout(10)
            try:
                with context.wrap_socket(self.request, server_side=True):
                    unexpected.set()
            except ssl.SSLError as error:
                if error.reason == "NO_SHARED_CIPHER":
                    no_cipher.set()
                else:
                    unexpected.set()
            except Exception:
                unexpected.set()

    with socketserver.TCPServer(("127.0.0.1", 0), Refusal) as peer:
        thread = threading.Thread(target=peer.serve_forever, daemon=True)
        thread.start()
        try:
            yield peer.server_address[1], no_cipher
        finally:
            peer.shutdown()
            thread.join()
        require(no_cipher.is_set() and not unexpected.is_set(), "smtp_rejection_missing")
