"""Drive the installed Tauri WebView via its real account controls, with no IPC calls."""
from contextlib import contextmanager
from http.client import HTTPConnection
import json
import os
import re
import socket
import subprocess
import sys
import time


class StageError(Exception):
    """Use only fixed diagnostic codes. Never embed a returned page or an exception."""


def require(value, stage):
    if not value:
        raise StageError(stage)
    return value


def incoming_version():
    """The GPUI version taking over: a signed candidate's own (gpui-candidate.yml VERSION), or
    0.5.0 for the acceptance branch's pinned inspection packages."""
    if os.environ.get("WAFT_CANDIDATE_UI") != "1":
        return "0.5.0"
    version = os.environ.get("VERSION", "")
    parts = re.fullmatch(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", version)
    require(parts and tuple(map(int, parts.groups())) >= (0, 5, 0), "candidate_version")
    return version


def until(check, stage, seconds=20):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        result = check()
        if result:
            return result
        time.sleep(0.2)
    raise StageError(stage)


class Browser:
    def __init__(self, port):
        self.port = port
        self.route = ""
        self.control = "session"

    def request(self, method, path, args=None):
        connection = HTTPConnection("127.0.0.1", self.port, timeout=30)
        try:
            data = json.dumps(args).encode() if args is not None else None
            connection.request(method, self.route + path, body=data,
                               headers={"Content-Type": "application/json"})
            response = connection.getresponse()
            value = json.loads(response.read(262144))["value"]
            if response.status != 200:
                code = value.get("error") if isinstance(value, dict) else None
                if code not in ("element click intercepted", "element not interactable",
                                "stale element reference", "no such element", "invalid element state",
                                "javascript error", "invalid argument", "no such window"):
                    code = "command failed"
                raise StageError("webdriver_" + self.control + "_" + code.replace(" ", "_"))
            return value
        finally:
            connection.close()

    def ready(self):
        try:
            return self.request("GET", "/status").get("ready")
        except ConnectionRefusedError:
            return False

    def inspect(self, expression):
        return self.request("POST", "/execute/sync", {"script": "return " + expression, "args": []})

    def click(self, selector):
        # WebDriver's element click scrolls the form into view, as for real typing.
        self.element(selector, "click", {})

    def element(self, selector, action, data):
        self.control = selector.removeprefix("#waft-") if selector.startswith("#waft-") else "navigate"
        self.control = self.control.replace("-", "_") + "_" + action
        node = until(lambda: self.inspect("document.querySelector(" + json.dumps(selector) + ")"),
                     "control_not_found")
        return self.perform(node, action, data)

    def perform(self, node, action, data):
        key = "element-6066-11e4-a52e-4f735466cecf"
        require(key in node and re.fullmatch(r"[-\w.]+", node[key]), "invalid_element")
        return self.request("POST", "/element/" + node[key] + "/" + action, data)

    def enter(self, selector, value):
        self.element(selector, "value", {"text": value})

    def open_account(self, first):
        until(lambda: self.inspect("!!document.querySelector('[data-tour=add-account]')"),
              "no_sidebar", 40)
        if first:
            # The sidebar is already in the DOM under a full-screen welcome.
            # Entering opens the first gallery automatically, before the tour.
            if self.inspect("!!document.querySelector('.waftmail-intro-enter')"):
                shown = ".waftmail-intro-enter[data-state=shown]"
                until(lambda: self.inspect(f"!!document.querySelector('{shown}')"), "intro_hidden", 40)
                self.click(shown)
                until(lambda: self.inspect("!document.querySelector('.waftmail-intro-enter')"),
                      "intro_not_dismissed")
        else:
            skip = """Array.from(document.querySelectorAll('[data-tour-card] button')).find(b =>
              ['跳过引导','Skip tour','Passer la visite','Omitir la visita','ガイドをスキップ','跳過引導']
                .includes(b.textContent.trim()))"""
            self.control = "tour"
            until(lambda: self.inspect("!!" + skip), "no_tour")
            time.sleep(0.35)
            self.perform(self.inspect(skip), "click", {})
            until(lambda: self.inspect("!document.querySelector('[data-tour-card]')"), "tour_open")
            time.sleep(0.3)
            self.click("[data-tour=add-account]")
        # Match the one actual provider button, not a preset for a live domain.
        custom = """Array.from(document.querySelectorAll('button')).filter(b =>
          Array.from(b.querySelectorAll('div')).some(d =>
            ['自定义邮箱','Custom mailbox','Compte personnalisé','Cuenta personalizada',
             'カスタムメール','自訂郵箱'].includes(d.textContent.trim())))"""
        self.control = "gallery"
        until(lambda: self.inspect(custom + ".length === 1"), "no_custom_provider")
        time.sleep(0.3)
        self.perform(self.inspect(custom + "[0]"), "click", {})
        until(lambda: self.inspect("!!document.getElementById('waft-incoming-host')"), "custom_form")
        time.sleep(0.35)

    def submit_sender_form(self, mailbox, credential, port, outgoing):
        require(mailbox == "password@waft.invalid" and port > 1024 and outgoing > 1024, "synthetic_only")
        self.open_account(first=True)
        self.enter("#waft-incoming-host", "127.0.0.1")
        self.element("#waft-imap-port", "clear", {})
        self.enter("#waft-imap-port", str(port))
        host = """Array.from(document.querySelectorAll('label')).find(label =>
            ['SMTP host','SMTP 主机'].includes(label.textContent.trim()))?.parentElement.querySelector('input')"""
        self.control = "smtp_host"
        self.perform(until(lambda: self.inspect(host), "smtp_field"), "value", {"text": "127.0.0.1"})
        self.element("#waft-smtp-port", "clear", {})
        self.enter("#waft-smtp-port", str(outgoing))
        self.enter("#waft-account-email", mailbox)
        self.enter("#waft-account-password", credential)
        ready = """(() => {
          const get = name => document.getElementById('waft-' + name);
          return !get('receive-only').checked && get('incoming-protocol').value === 'imap' &&
            get('incoming-host').value === '127.0.0.1' && get('incoming-security').value === 'tls' &&
            get('imap-port').value === '%d' && get('smtp-port').value === '%d' &&
            (%s).value === '127.0.0.1' && get('account-email').value === '%s' &&
            get('account-password').type === 'password' && get('account-password').value.length === %d;
        })()""" % (port, outgoing, host, mailbox, len(credential))
        until(lambda: self.inspect(ready), "sender_form_not_bound", 5)
        self.enter("#waft-account-password", "\ue007")

    def add_login_only_fixture(self, mailbox, credential, port, outgoing):
        self.submit_sender_form(mailbox, credential, port, outgoing)
        until(lambda: self.inspect("!document.getElementById('waft-account-password')"),
              "old_client_did_not_save_sender", 40)
        time.sleep(0.45)

    def save_incoming_after_rejection(self):
        self.click("#waft-receive-only")
        until(lambda: self.inspect("document.getElementById('waft-receive-only')?.checked === true && "
                                  "!document.getElementById('waft-smtp-port')"),
              "incoming_not_selected", 5)
        self.enter("#waft-account-password", "\ue007")
        until(lambda: self.inspect("!document.getElementById('waft-account-password')"),
              "old_client_did_not_save_incoming", 40)
        time.sleep(0.45)

    def add_receive_only(self, mailbox, credential, port):
        self.open_account(first=mailbox == "password@waft.invalid")
        # Fill the host *before* the address to avoid the auto-discovery on blur.
        self.click("#waft-receive-only")
        self.enter("#waft-incoming-host", "127.0.0.1")
        self.element("#waft-imap-port", "clear", {})
        self.enter("#waft-imap-port", str(port))
        self.enter("#waft-account-email", mailbox)
        self.enter("#waft-account-password", credential)
        ready = """(() => {
          const get = name => document.getElementById('waft-' + name);
          return get('receive-only').checked && !get('smtp-port') &&
            get('incoming-protocol').value === 'imap' &&
            get('incoming-host').value === '127.0.0.1' &&
            get('incoming-security').value === 'tls' &&
            get('imap-port').value === '%d' &&
            get('account-email').value === '%s' &&
            get('account-password').type === 'password' &&
            get('account-password').value.length === %d;
        })()""" % (port, mailbox, len(credential))
        until(lambda: self.inspect(ready), "form_not_bound", 4)
        print("old-ui form_bound=1 loopback=1 receive_only=1", flush=True)
        self.enter("#waft-account-password", "\ue007")
        until(lambda: self.inspect("!document.getElementById('waft-account-password')"),
              "old_client_did_not_save", 40)
        time.sleep(0.45)


@contextmanager
def installed_window(binary):
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    proc = subprocess.Popen(["WebKitWebDriver", "--host=127.0.0.1", f"--port={port}"],
                            env=dict(os.environ, TAURI_WEBVIEW_AUTOMATION="true"),
                            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    browser = Browser(port)
    try:
        until(browser.ready, "webdriver_not_ready", 12)
        session = browser.request("POST", "/session", {
            "capabilities": {"alwaysMatch": {"pageLoadStrategy": "none",
                                              "webkitgtk:browserOptions": {"binary": str(binary), "args": []}}}
        })
        require(re.fullmatch(r"[-\w.]+", session["sessionId"]), "invalid_session")
        browser.route = "/session/" + session["sessionId"]
        yield browser
    finally:
        had_failure = sys.exc_info()[0] is not None
        try:
            if browser.route:
                browser.control = "close"
                browser.request("DELETE", "")
        except Exception:
            if not had_failure:
                raise
            print("old-ui webdriver_cleanup_failed=1", flush=True)
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=5)
                    if not had_failure:
                        raise StageError("webdriver_not_stopped") from None
