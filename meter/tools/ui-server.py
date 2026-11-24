#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""ui-server.py - live viewer for the opendm meter screen in a browser.

Serves the UI as PNG and drives it through the test-script language of src/script.rs: every click and key
appends to the session script and the whole script is replayed, so every state is deterministic and a session
can be saved and run later as `opendm --script`.

    (cd meter && cargo build)          # the binary this serves
    python3 meter/tools/ui-server.py   # then open the URL it prints

    GET  /             the viewer page
    GET  /screen.png   the current screen
    GET  /session.txt  the session so far (runnable with opendm --script)
    POST /cmd          script lines (one per line) appended to the session, replayed, screen redrawn
    POST /reset        empty the session
"""
import json
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PORT = 8123
HERE = Path(__file__).resolve().parent
METER = HERE.parent
BIN = METER / "target" / "debug" / "opendm"
OUT = METER / "target" / "ui-server"
SESSION = OUT / "session.txt"
SCREEN = OUT / "screen.png"
LOCK = threading.Lock()

PAGE = """<!DOCTYPE html>
<html lang="ru">
<head>
<meta charset="utf-8">
<title>OpenDM UI</title>
<style>
  body { background:#15171a; color:#e8e8e8; font:13px/1.4 system-ui,sans-serif; margin:16px; }
  h1 { font-size:15px; font-weight:600; margin:0 0 10px; }
  #screen { width:1024px; max-width:100%; border:1px solid #333; border-radius:6px;
            image-rendering:pixelated; cursor:crosshair; display:block; }
  .bar { margin:10px 0; display:flex; flex-wrap:wrap; gap:6px; align-items:center; }
  button { background:#2a2d33; color:#e8e8e8; border:1px solid #444; border-radius:5px;
           padding:5px 11px; cursor:pointer; font-size:12px; }
  button:hover { background:#3a3e46; }
  button.acc { background:#234; border-color:#468; }
  #status { color:#9ab; font-family:monospace; font-size:12px; white-space:pre-wrap; }
  #entry { background:#1d2024; color:#e8e8e8; border:1px solid #444; border-radius:5px;
           padding:5px 8px; font-family:monospace; font-size:12px; width:340px; }
  #xy { color:#678; font-family:monospace; font-size:11px; margin-left:8px; }
</style>
</head>
<body>
<h1>OpenDM UI — живой просмотр (1024×600)</h1>
<div class="bar">
  <button class="acc" onclick="cmd('back')">Back</button>
  <button onclick="cmd('key measure')">Measure</button>
  <button onclick="cmd('key math')">Math</button>
  <button onclick="cmd('key trig')">Trigger</button>
  <button onclick="cmd('key display')">Display</button>
  <button onclick="cmd('key utility')">Utility</button>
  <button onclick="cmd('key 2nd')">2ND</button>
  <button onclick="cmd('key swap')">Swap</button>
  <button onclick="cmd('key auto')">Auto</button>
  <button onclick="cmd('key up')">Range ▲</button>
  <button onclick="cmd('key down')">Range ▼</button>
  <button onclick="cmd('key single')">Single</button>
  <button onclick="cmd('key runhold')">Run/Hold</button>
  <button onclick="cmd('reset')">Сброс</button>
</div>
<div class="bar">
  <input id="entry" placeholder="строка скрипта: input 10 / calc rel / tap 100 200 / expect ..." />
  <button onclick="sendEntry()">Выполнить</button>
  <button onclick="cmd('input 10')">input 10</button>
  <button onclick="cmd('input 0.1')">input 0.1</button>
  <span id="xy"></span>
</div>
<img id="screen" src="/screen.png">
<div class="bar"><div id="status">готово</div></div>
<script>
const img = document.getElementById("screen");
img.addEventListener("click", e => {
  const r = img.getBoundingClientRect();
  const x = Math.round((e.clientX - r.left) * 1024 / r.width);
  const y = Math.round((e.clientY - r.top) * 600 / r.height);
  cmd("tap " + x + " " + y);
});
img.addEventListener("mousemove", e => {
  const r = img.getBoundingClientRect();
  document.getElementById("xy").textContent =
    "x=" + Math.round((e.clientX - r.left) * 1024 / r.width) +
    " y=" + Math.round((e.clientY - r.top) * 600 / r.height);
});
function sendEntry() {
  const el = document.getElementById("entry");
  if (el.value.trim()) { cmd(el.value.trim()); el.value = ""; }
}
document.getElementById("entry").addEventListener("keydown", e => {
  if (e.key === "Enter") sendEntry();
});
async function cmd(line) {
  const reset = line === "reset";
  const r = await fetch(reset ? "/reset" : "/cmd", { method: "POST", body: reset ? "" : line });
  const j = await r.json();
  img.src = "/screen.png?v=" + Date.now();
  const s = document.getElementById("status");
  s.textContent = j.ok ? (j.status || "ok") : ("error: " + j.error);
  s.style.color = j.ok ? "#9ab" : "#e88";
}
</script>
</body>
</html>
"""


def replay():
    """Run the whole session and draw the screen. Returns (ok, message)."""
    lines = SESSION.read_text().splitlines() if SESSION.exists() else []
    script = OUT / "replay.txt"
    script.write_text("\n".join(lines + [f"shot {SCREEN}"]) + "\n")
    p = subprocess.run([str(BIN), "--script", str(script)], capture_output=True, text=True, timeout=30)
    msg = p.stdout.strip().splitlines()[-1] if p.stdout.strip() else "ok"
    return p.returncode == 0, msg if p.returncode == 0 else (p.stderr.strip() or p.stdout.strip() or "script failed")


class Handler(BaseHTTPRequestHandler):
    def _send(self, code, body, ctype="text/html; charset=utf-8"):
        data = body if isinstance(body, bytes) else body.encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/" or self.path.startswith("/?"):
            self._send(200, PAGE)
        elif self.path.startswith("/screen.png"):
            with LOCK:
                ok, msg = replay()
            if SCREEN.exists():
                self._send(200, SCREEN.read_bytes(), "image/png")
            else:
                self._send(500, json.dumps({"ok": False, "error": msg}), "application/json")
        elif self.path == "/session.txt":
            self._send(200, SESSION.read_text() if SESSION.exists() else "", "text/plain; charset=utf-8")
        else:
            self._send(404, "not found", "text/plain")

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode() if n else ""
        with LOCK:
            OUT.mkdir(parents=True, exist_ok=True)
            if self.path == "/reset":
                SESSION.write_text("")
                ok, msg = True, "сессия очищена"
            elif self.path == "/cmd":
                with SESSION.open("a") as f:
                    f.write(body.rstrip("\n") + "\n")
                ok, msg = replay()
            else:
                self._send(404, "not found", "text/plain")
                return
        self._send(200, json.dumps({"ok": ok, "status": msg}), "application/json")

    def log_message(self, fmt, *args):
        pass


def main():
    if not BIN.exists():
        sys.exit(f"build it first: (cd {METER} && cargo build)")
    OUT.mkdir(parents=True, exist_ok=True)
    with LOCK:
        ok, msg = replay()
    print(f"OpenDM UI viewer: http://localhost:{PORT}  ({'ok' if ok else msg})")
    print(f"binary: {BIN}\nsession: {SESSION} (runnable: opendm --script {SESSION})")
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()


if __name__ == "__main__":
    main()
