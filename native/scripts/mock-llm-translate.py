#!/usr/bin/env python3
"""A local stand-in for an OpenAI-compatible translation model, for translation-e2e.sh.

Answers POST .../chat/completions the way the desktop's custom-model engine expects
(src-tauri/src/translate.rs: a JSON object with `translations`, one per segment), translating
with the stand-in translator the tests use (every ASCII letter outside tags and character
references becomes a Chinese character; `waftmail_mail_html::pseudo_translate`). Listens on
127.0.0.1 only, prints its port on the first line, and appends one JSON line per request
(the model, the target, the segment count and the key sent; the runs only send made-up
keys) to the log file given. A key with "bad" in it is refused with 401.

With MOCK_LLM_FAIL set it answers every request with 503 instead.

Usage: mock-llm-translate.py <log-file>
"""
import json
import os
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

TABLE = "安北测大饿风高和见技看了满你哦片去人是天优为我西言字"


def pseudo_translate(html: str) -> str:
    out = []
    in_tag = in_reference = False
    for c in html:
        if in_tag:
            in_tag = c != ">"
            out.append(c)
        elif c == "<":
            in_tag = True
            out.append(c)
        elif in_reference:
            in_reference = c.isascii() and (c.isalnum() or c == "#")
            out.append(c)
        elif c == "&":
            in_reference = True
            out.append(c)
        elif c.isascii() and c.isalpha():
            out.append(TABLE[ord(c.lower()) - 97])
        else:
            out.append(c)
    return "".join(out)


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", "0"))) or b"{}")
        messages = body.get("messages") or []
        user = json.loads(messages[-1].get("content", "{}")) if messages else {}
        segments = user.get("segments") or []
        auth = self.headers.get("authorization") or ""
        with open(sys.argv[1], "a", encoding="utf-8") as log:
            log.write(json.dumps({"path": self.path, "model": body.get("model"), "target": user.get("targetLanguage"), "segments": len(segments), "key": auth.removeprefix("Bearer ") or None}) + "\n")
        if "bad" in auth:
            # A key the service doesn't know.
            answer = json.dumps({"error": {"message": "Incorrect API key provided", "type": "invalid_request_error"}}).encode()
            self.send_response(401)
        elif os.environ.get("MOCK_LLM_FAIL"):
            # The service refusing every request, as an overloaded one does.
            answer = json.dumps({"error": {"message": "mock overloaded", "type": "server_error"}}).encode()
            self.send_response(503)
        else:
            content = json.dumps({"detectedLanguage": "en", "translations": [pseudo_translate(s) for s in segments]}, ensure_ascii=False)
            answer = json.dumps({"choices": [{"message": {"role": "assistant", "content": content}}]}).encode()
            self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(answer)))
        self.end_headers()
        self.wfile.write(answer)

    def log_message(self, *args):
        pass


server = HTTPServer(("127.0.0.1", 0), Handler)
print(server.server_address[1], flush=True)
server.serve_forever()
