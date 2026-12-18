"""Drive the installed Tauri WebView via its real account controls, with no IPC calls."""
from contextlib import contextmanager
from http.client import HTTPConnection
import json
import os
import re
import socket
import subprocess
import time


class StageError(Exception):
    """Use only fixed diagnostic codes. Never embed a returned page or an exception."""


def require(value, stage):
    if not value:
        raise StageError(stage)
    return value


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

    def request(self, method, path, args=None):
        connection = HTTPConnection("127.0.0.1", self.port, timeout=30)
        try:
            data = json.dumps(args).encode() if args is not None else None
            connection.request(method, self.route + path, body=data,
                               headers={"Content-Type": "application/json"})
            response = connection.getresponse()
            value = json.loads(response.read(262144))["value"]
            if response.status != 200:
                raise StageError("webdriver_command_failed")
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
        key = "element-6066-11e4-a52e-4f735466cecf"
        node = until(lambda: self.inspect("document.querySelector(" + json.dumps(selector) + ")"),
                     "control_not_found")
        require(key in node and re.fullmatch(r"[-\w.]+", node[key]), "invalid_element")
        return self.request("POST", "/element/" + node[key] + "/" + action, data)

    def enter(self, selector, value):
        self.element(selector, "value", {"text": value})

    def open_account(self):
        until(lambda: self.inspect("!!document.querySelector('[data-tour=add-account]')"),
              "no_sidebar", 40)
        time.sleep(0.55)
        if self.inspect("!!document.querySelector('[data-tour-card]')"):
            self.click("[data-tour-card] button:not([data-tour-primary])")
            until(lambda: self.inspect("!document.querySelector('[data-tour-card]')"), "tour_open")
        self.click("[data-tour=add-account]")
        # Match the one actual provider button, not a preset for a live domain.
        custom = """Array.from(document.querySelectorAll('button')).filter(b =>
          Array.from(b.querySelectorAll('div')).some(d =>
            ['自定义邮箱','Custom mailbox','Compte personnalisé'].includes(d.textContent.trim())))"""
        until(lambda: self.inspect(custom + ".length === 1"), "no_custom_provider")
        time.sleep(0.3)
        self.inspect(custom + "[0].click()")
        until(lambda: self.inspect("!!document.getElementById('waft-incoming-host')"), "custom_form")
        time.sleep(0.35)

    def add_receive_only(self, mailbox, credential, port):
        self.open_account()
        # Fill the host *before* the address to avoid the auto-discovery on blur.
        self.click("#waft-receive-only")
        self.enter("#waft-incoming-host", "127.0.0.1")
        self.element("#waft-imap-port", "clear", {})
        self.enter("#waft-imap-port", str(port))
        self.enter("#waft-account-email", mailbox)
        self.enter("#waft-account-password", credential)
        ready = """(() => {
          const get = name => document.getElementById('waft-' + name);
          return get('receive-only').checked && !get('smtp-host') &&
            get('incoming-host').value === '127.0.0.1' &&
            get('incoming-security').value === 'tls' &&
            get('imap-port').value === '%d' &&
            get('account-email').value === '%s' &&
            get('account-password').type === 'password' &&
            get('account-password').value.length === %d;
        })()""" % (port, mailbox, len(credential))
        until(lambda: self.inspect(ready), "form_not_bound", 4)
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
        try:
            if browser.route:
                browser.request("DELETE", "")
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=10)
