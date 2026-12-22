#!/usr/bin/env python3
# Copyright (C) 2026 Julian Decker
# SPDX-License-Identifier: GPL-2.0-or-later
"""ui-server.py - live viewer for the opendm858 meter screen in a browser.

Serves the UI as PNG and drives one live `opendm858 --repl` process through the test-script language of
src/script.rs. The state stays in that process, so a tap stays tapped (a replay-from-file model
re-applies every stateful command on top of the restored state and toggles flip back). Every command
is still recorded in session.txt as a script for later.

    (cd src/meter && cargo build)      # the binary this serves
    python3 src/meter/tools/ui-server.py   # then open the URL it prints

    GET  /             the viewer page
    GET  /screen.png   the current screen
    GET  /session.txt  the commands sent so far (a script for opendm858 --script)
    POST /cmd          script lines (one per line) sent to the meter
    POST /reset        restart the meter process (a fresh state)
"""
import json
import queue
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

PORT = 8123
HERE = Path(__file__).resolve().parent
METER = HERE.parent
# what cargo builds is in the workspace's target/ at the root (src/meter -> the repository)
BIN = METER.parent.parent / "target" / "debug" / "opendm858"
OUT = METER / "target" / "ui-server"
SESSION = OUT / "session.txt"
SCREEN = OUT / "screen.png"
LOCK = threading.Lock()


class Repl:
    """A live `opendm858 --repl`: commands go in on stdin, status lines come out until a marker."""

    def __init__(self, binary: Path, cwd: Path):
        self.binary = binary
        self.cwd = cwd
        self.n = 0
        self.lock = threading.Lock()
        with self.lock:
            self._start()

    def _start(self):
        self.p = subprocess.Popen(
            [str(self.binary), "--repl"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            bufsize=1,
            cwd=str(self.cwd),
        )
        self.q = queue.Queue()
        threading.Thread(target=self._pump, daemon=True).start()
        self._send("")  # drain the start-up status

    def _pump(self):
        """Move every output line of the meter into the queue (one reader thread per process)."""
        for line in self.p.stdout:
            self.q.put(line.rstrip("\n"))

    def _send(self, text: str) -> str:
        """Send line(s) with the lock held; return the last status line the meter printed."""
        self.n += 1
        marker = f"@@{self.n}"
        try:
            self.p.stdin.write(text.rstrip("\n") + "\n")
            self.p.stdin.write(f"echo {marker}\n")
            self.p.stdin.flush()
        except (BrokenPipeError, ValueError):
            return "meter process lost"
        out = []
        while True:
            try:
                line = self.q.get(timeout=15)
            except queue.Empty:
                # the meter stopped answering: restart it rather than hang the request
                self.p.kill()
                self._start()
                return "meter restarted (no answer)"
            if line == marker:
                break
            out.append(line)
        return out[-1] if out else "ok"

    def cmd(self, text: str) -> str:
        with self.lock:
            if self.p.poll() is not None:
                self._start()
            return self._send(text)

    def shot(self, path: Path):
        self.cmd(f"shot {path}")

    def reset(self):
        with self.lock:
            self.p.kill()
            self._start()


PAGE = """<!DOCTYPE html>
<html lang="ru">
<head>
<meta charset="utf-8">
<title>OpenDM858 UI</title>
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
<h1>OpenDM858 UI - live view (1024x600)</h1>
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
  <button onclick="cmd('reset')">Reset</button>
</div>
<div class="bar">
  <input id="entry" placeholder="script line: input 10 / calc rel / tap 100 200 / expect ..." />
  <button onclick="sendEntry()">Run</button>
  <button onclick="cmd('input 10')">input 10</button>
  <button onclick="cmd('input 0.1')">input 0.1</button>
  <span id="xy"></span>
</div>
<img id="screen" src="/screen.png">
<div class="bar"><div id="status">ready</div></div>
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
// live-ish: keep the sim measuring and the trend growing while the page is open
setInterval(() => { img.src = "/screen.png?v=" + Date.now(); }, 1500);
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


class Handler(BaseHTTPRequestHandler):
    repl: Repl = None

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
            self.repl.cmd("frames 3")
            self.repl.shot(SCREEN)
            if SCREEN.exists():
                self._send(200, SCREEN.read_bytes(), "image/png")
            else:
                self._send(500, json.dumps({"ok": False, "error": "no screen"}), "application/json")
        elif self.path == "/session.txt":
            self._send(200, SESSION.read_text() if SESSION.exists() else "", "text/plain; charset=utf-8")
        else:
            self._send(404, "not found", "text/plain")

    def do_POST(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode() if n else ""
        if self.path == "/reset":
            self.repl.reset()
            self._send(200, json.dumps({"ok": True, "status": "reset done"}), "application/json")
            return
        if self.path != "/cmd":
            self._send(404, "not found", "text/plain")
            return
        status = self.repl.cmd(body)
        OUT.mkdir(parents=True, exist_ok=True)
        with SESSION.open("a") as f:
            f.write(body.rstrip("\n") + "\n")
        self._send(200, json.dumps({"ok": True, "status": status}), "application/json")

    def log_message(self, fmt, *args):
        pass


def main():
    if not BIN.exists():
        sys.exit(f"build it first: (cd {METER} && cargo build)")
    OUT.mkdir(parents=True, exist_ok=True)
    Handler.repl = Repl(BIN, METER)
    print(f"OpenDM858 UI viewer: http://localhost:{PORT}  (live {BIN})")
    print(f"session: {SESSION} (the commands sent, a script for opendm858 --script)")
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()


if __name__ == "__main__":
    main()
