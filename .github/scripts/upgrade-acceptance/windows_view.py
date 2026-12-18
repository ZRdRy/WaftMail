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
    """Only the disposable original app, while provisioning through its UI."""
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


def webview(port, client, *, previous=None):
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
    if previous is not None:
        require(sum(t.get("id") == previous for t in matches) == 1, "lost_main_view")
        matches = [t for t in matches if t.get("id") != previous]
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



def offline_checks(browser):
    """Two deliberate checks on the released app in the isolated desktop.

    Automatic checks do not issue the manual error toast. Require it to be
    absent, present and gone twice, with the button again available.
    """
    same = r"/^https?:\/\/tauri\.localhost(\/|$)/.test(location.href)"
    require(browser.inspect(same), "unexpected_settings_origin")
    dialog = "document.querySelector('[role=dialog][aria-modal=true]')"
    error = r"""Array.from(document.querySelectorAll('[data-sonner-toast][data-type=error]'))
        .filter(n => n.getClientRects().length && [...n.querySelectorAll('[data-title]')].some(
          t => ["Couldn't check for updates. Try again later.", "无法检查更新，请稍后重试",
                "無法檢查更新，請稍後重試"].includes(t.textContent.trim()))).length"""
    version = """Array.from(root.querySelectorAll('div')).some(n => !n.children.length &&
      ['Version 0.4.8 · A quiet desktop email client', '版本 0.4.8 · 安静的桌面邮箱客户端',
       '版本 0.4.8 · 安靜的桌面電子郵件用戶端'].includes(n.textContent.trim()))"""

    def button(name, labels, *, press=True):
        browser.control = name
        scope = "document" if name == "settings" else dialog
        gate = version if name == "update" else "true"
        selector = f"""(() => {{
            if (!({same})) return null;
            const root = {scope};
            if (!root || !({gate})) return null;
            const names = {json.dumps(labels)};
            const buttons = [...root.querySelectorAll('button')].filter(b =>
              !b.disabled && b.getClientRects().length &&
              names.includes((b.getAttribute('aria-label') || b.textContent).trim()));
            return buttons.length === 1 ? buttons[0] : null;
        }})()"""
        if press:
            node = until(lambda: browser.inspect(selector), "missing_" + name, 26)
            browser.perform(node, "click", {})
        else:
            until(lambda: browser.inspect("!!" + selector), "unavailable_" + name, 7)

    button("settings", ["Settings", "设置", "設定"])
    button("about", ["About", "关于", "關於"])
    update = ["Check for updates", "检查更新", "檢查更新"]
    for attempt in (1, 2):
        until(lambda: browser.inspect(f"({same}) && ({error})===0"), "existing_offline_notice", 12)
        button("update", update)
        until(lambda: browser.inspect(f"({same}) && ({error})===1"), "missing_offline_notice", 25)
        button("update", update, press=False)
        print(f"proof manual_offline={attempt} version=0.4.8 visible_error=1 enabled=1", flush=True)
    until(lambda: browser.inspect(f"({same}) && ({error})===0"), "offline_notice_not_cleared", 12)
    button("close_settings", ["Close settings", "关闭设置", "關閉設定"])
    until(lambda: browser.inspect(f"({same}) && !{dialog}"), "settings_not_closed", 8)


@contextmanager
def attached(port, client):
    url = until(lambda: webview(port, client), "no_waft_view", 35)
    with connect(url, proxy=None, open_timeout=5, close_timeout=3) as channel:
        browser = Controls(channel)
        browser.page_id = url.rsplit("/", 1)[1]
        yield browser


def save_draft(browser, port, client, db, accounts):
    from ui_draft import open_editor, write
    open_editor(browser, db)
    url = until(lambda: webview(port, client, previous=browser.page_id), "no_compose_view", 30)
    with connect(url, proxy=None, open_timeout=5, close_timeout=3) as channel:
        return write(Controls(channel), db, accounts)
