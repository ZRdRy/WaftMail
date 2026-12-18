"""Use the released WebView2 UI on a new, offline, GitHub-hosted desktop only."""
from contextlib import contextmanager
from http.client import HTTPConnection
import json
import re
import socket
import time
from urllib.parse import urlsplit
import winreg

import psutil
from websockets.sync.client import connect

from released_ui import Browser, StageError, require, until


@contextmanager
def control_port():
    """Only the test copy of Waft, only for the original two account saves."""
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    key = r"Software\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments"
    options = (f"--remote-debugging-address=127.0.0.1 --remote-debugging-port={port} "
               "--disable-background-networking --disable-sync")
    with winreg.CreateKeyEx(winreg.HKEY_LOCAL_MACHINE, key, access=winreg.KEY_READ | winreg.KEY_SET_VALUE) as policy:
        try:
            winreg.QueryValueEx(policy, "Waft.exe")
        except FileNotFoundError:
            pass
        else:
            raise StageError("existing_policy")
        winreg.SetValueEx(policy, "Waft.exe", 0, winreg.REG_SZ, options)
        try:
            yield port
        finally:
            if winreg.QueryValueEx(policy, "Waft.exe")[0] == options:
                winreg.DeleteValue(policy, "Waft.exe")
            else:
                raise StageError("policy_changed")


def webview(port, client):
    sockets = [s for s in psutil.net_connections("tcp") if s.laddr.port == port and s.status == psutil.CONN_LISTEN]
    if not sockets:
        return None
    children = set()
    for process in client.children(recursive=True):
        try:
            if process.name().lower() == "msedgewebview2.exe":
                children.add(process.pid)
        except psutil.NoSuchProcess:
            continue
    require(client.is_running() and all(s.pid in children and s.laddr.ip in ("::1", "127.0.0.1")
                                       for s in sockets), "unexpected_webview")
    channel = HTTPConnection("127.0.0.1", port, timeout=4)
    try:
        channel.request("GET", "/json/list")
        reply = channel.getresponse()
        require(reply.status == 200, "webview_response")
        targets = json.loads(reply.read(131072))
    except (ConnectionRefusedError, ConnectionResetError):
        return None
    finally:
        channel.close()
    matches = [target for target in targets if target.get("type") == "page"
               and re.match(r"^(https?://tauri\.localhost(/|$)|tauri://localhost(/|$))", target.get("url", ""))]
    if not matches:
        return None
    require(len(matches) == 1, "ambiguous_webview")
    url = urlsplit(matches[0]["webSocketDebuggerUrl"])
    require(url.scheme == "ws" and url.hostname in ("localhost", "127.0.0.1") and url.port == port
            and not url.query and not url.fragment and re.fullmatch(r"/devtools/page/[a-zA-Z0-9_-]+", url.path),
            "nonlocal_webview")
    return f"ws://127.0.0.1:{port}{url.path}"


class Controls(Browser):
    def __init__(self, channel):
        super().__init__(0)
        self.channel = channel
        self.serial = 0

    def call(self, method, **params):
        self.serial += 1
        self.channel.send(json.dumps(dict(id=self.serial, method=method, params=params)))
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            message = json.loads(self.channel.recv(timeout=max(0.01, deadline - time.monotonic())))
            if message.get("id") == self.serial:
                result = message.get("result")
                require(isinstance(result, dict) and "exceptionDetails" not in result,
                        "control_" + self.control)
                return result
        raise StageError("webview_timeout")

    def inspect(self, expression):
        remote = self.call("Runtime.evaluate", expression=expression)["result"]
        if remote.get("subtype") == "node":
            return remote["objectId"]
        require(remote.get("type") in ("undefined", "boolean") or remote.get("subtype") == "null",
                "unexpected_value")
        return remote.get("value")

    def key(self, name, code):
        for event in ("keyDown", "keyUp"):
            self.call("Input.dispatchKeyEvent", type=event, key=name, code=name,
                      windowsVirtualKeyCode=code, nativeVirtualKeyCode=code)

    def perform(self, node, action, data):
        require(node and action in ("value", "click", "clear"), "missing_control")
        js = """function() {
          if(!this.isConnected || this.disabled) return false;
          this.scrollIntoView({block:'center', behavior:'instant'});
          const b=this.getBoundingClientRect(), x=b.left+b.width/2, y=b.top+b.height/2;
          if(!this.contains(document.elementFromPoint(x,y))) return false;
          return {x, y};
        }"""
        try:
            point = until(lambda: self.call("Runtime.callFunctionOn", objectId=node, functionDeclaration=js,
                                             returnByValue=True)["result"].get("value"),
                          "covered_" + self.control, 6)
            for event in ("mousePressed", "mouseReleased"):
                self.call("Input.dispatchMouseEvent", type=event, button="left", clickCount=1,
                          x=point["x"], y=point["y"])
            if action == "clear":
                active = self.call("Runtime.callFunctionOn", objectId=node,
                                   functionDeclaration="function(){this.select();return this===document.activeElement}",
                                   returnByValue=True)["result"]["value"]
                require(active, "port_focus")
                self.key("Backspace", 8)
                empty = self.call("Runtime.callFunctionOn", objectId=node,
                                  functionDeclaration="function(){return this.value===''}",
                                  returnByValue=True)["result"]["value"]
                require(empty, "port_not_cleared")
            elif action == "value":
                focused = self.call("Runtime.callFunctionOn", objectId=node,
                                    functionDeclaration="function(){return document.activeElement===this}",
                                    returnByValue=True)["result"]["value"]
                require(focused, "field_focus")
                if data["text"] == "\ue007":
                    self.key("Enter", 13)
                else:
                    self.call("Input.insertText", text=data["text"])
        finally:
            self.call("Runtime.releaseObject", objectId=node)



    def add_login_only_fixture(self, mailbox, credential, port, outgoing):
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
        until(lambda: self.inspect("!document.getElementById('waft-account-password')"),
              "old_client_did_not_save_sender", 40)
        time.sleep(0.45)


@contextmanager
def attached(port, client):
    url = until(lambda: webview(port, client), "no_waft_view", 35)
    with connect(url, proxy=None, open_timeout=5, close_timeout=3) as channel:
        yield Controls(channel)
