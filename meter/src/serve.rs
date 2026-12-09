// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's screen in a web browser: `--serve [ADDR]` runs the app like `--live`, but instead of the panel it
//! serves the screen over HTTP and turns the browser's mouse into the touch screen. A developer tool: look at and
//! drive the UI without a meter and without a framebuffer - the same code paths a finger on the panel takes.
//!
//! The page polls `/frame.png` (the screen as it was last drawn), sends `/touch?e=down|move|up&x=&y=` for each
//! pointer step in panel coordinates (1024 x 600), and `/cmd` runs one script line (`src/script.rs`: `input 1.2`,
//! `press FREQ`, `expect function DCV`, ...); its answer is the error, if any. Nothing is persisted: the app runs
//! without a settings file.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use opendm858_render::png::png_of;

use crate::input::touch::Touch;
use crate::view::View;
use crate::{make_app, make_view, script, HwOpts};

/// What the HTTP threads share with the meter loop: the screen out, the touches and commands in. Lives with the
/// loop - `--serve` runs its own, and `--live` has one behind System > Remote UI.
pub(super) struct Shared {
    /// The screen as it was last drawn, as PNG.
    png: Mutex<Vec<u8>>,
    /// Touches from the browser, applied in order on the next turn.
    touches: Mutex<Vec<Touch>>,
    /// Script lines from the page's command box, with where each answer goes.
    cmds: Mutex<Vec<(String, mpsc::Sender<String>)>>,
    /// Serving at all: System > Remote UI switches it off and on (`--serve` keeps it on).
    on: AtomicBool,
    /// A browser asked for a frame since the last one was drawn - the loop only encodes PNGs then, so a meter
    /// nobody watches over the network pays nothing.
    wanted: AtomicBool,
    /// The frame counter: the ETag the browser's polls carry, so an unchanged screen answers 304 with no body.
    seq: AtomicU64,
    /// The last encoded frame: the loop encodes at most 30 a second, whatever the poll rate.
    last_encode: Mutex<Instant>,
}

impl Shared {
    pub(super) fn new() -> Self {
        Self {
            png: Mutex::new(Vec::new()),
            touches: Mutex::new(Vec::new()),
            cmds: Mutex::new(Vec::new()),
            on: AtomicBool::new(false),
            wanted: AtomicBool::new(true),
            seq: AtomicU64::new(0),
            last_encode: Mutex::new(Instant::now() - Duration::from_secs(1)),
        }
    }

    pub(super) fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    /// The loop draws a frame when this is true: none was drawn yet, or a browser asked and one was not drawn in
    /// the last 33 ms (the encoding rate cap, whatever the poll rate).
    pub(super) fn needs_frame(&self) -> bool {
        if self.png.lock().unwrap().is_empty() {
            return true;
        }
        if !self.wanted.swap(false, Ordering::Relaxed) {
            return false;
        }
        let mut last = self.last_encode.lock().unwrap();
        if last.elapsed() < Duration::from_millis(33) {
            return false;
        }
        *last = Instant::now();
        true
    }

    /// The screen the next polls answer with.
    pub(super) fn push_frame(&self, png: Vec<u8>) {
        *self.png.lock().unwrap() = png;
        self.seq.fetch_add(1, Ordering::Relaxed);
    }

    /// The frame counter: changes with every pushed frame, so a browser can ask for "the frame I already have".
    pub(super) fn frame_seq(&self) -> u64 {
        self.seq.load(Ordering::Relaxed)
    }

    /// Every touch since the last call, in order.
    pub(super) fn drain_touches(&self) -> Vec<Touch> {
        self.touches.lock().unwrap().drain(..).collect()
    }

    /// Every command from the command box since the last call, with where its answer goes.
    pub(super) fn drain_cmds(&self) -> Vec<(String, mpsc::Sender<String>)> {
        self.cmds.lock().unwrap().drain(..).collect()
    }
}

/// Binds `addr` and serves in background threads; `shared` connects them to the meter loop.
pub(super) fn start_server(addr: &str, shared: Arc<Shared>) -> Result<(), String> {
    let listener = TcpListener::bind(addr).map_err(|e| format!("{addr}: {e}"))?;
    thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(s) => {
                    let shared = Arc::clone(&shared);
                    thread::spawn(move || {
                        let _ = handle(shared, s);
                    });
                }
                Err(e) => eprintln!("opendm858: serve: accept failed: {e}"),
            }
        }
    });
    Ok(())
}

/// Serves the meter on `addr` (default 127.0.0.1:8080) until killed. Like `--live`: the simulated front end (or the
/// hardware one with `--device`) measures for real, the clock runs, the trend fills; only the glass is the browser.
pub(super) fn serve(addr: Option<&str>, hw: HwOpts) {
    let addr = addr.unwrap_or("127.0.0.1:8080");
    let shared = Arc::new(Shared::new());
    shared.set_on(true);
    if let Err(e) = start_server(addr, Arc::clone(&shared)) {
        eprintln!("opendm858: --serve {e}");
        std::process::exit(2);
    }
    eprintln!("opendm858: the meter in the browser at http://{addr}/");

    let mut app = make_app(hw, None, crate::app::Clock::System);
    let mut view = make_view(&mut app, false);
    loop {
        app.measure();
        for t in shared.drain_touches() {
            view.touch(&mut app, t);
        }
        for (line, reply) in shared.drain_cmds() {
            let answer = match script::line(&mut app, &mut view, &line) {
                Ok(()) => String::new(),
                Err(e) => e,
            };
            let _ = reply.send(answer);
        }
        if shared.needs_frame() {
            shared.push_frame(png_of(view.canvas(&app)));
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// One HTTP request. GET / the page, GET /frame.png the screen, GET /touch?e=down|move|up&x=&y= one touch step in
/// panel coordinates, POST /cmd one script line (the answer is its error, if any), POST /update?name=FILE an
/// update file - the meter then asks "Install this update?" on its screen, like for a file picked on a stick.
fn handle(shared: Arc<Shared>, mut s: TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    let head_end = loop {
        let n = s.read(&mut tmp)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        match find(&buf, b"\r\n\r\n") {
            Some(i) => break i + 4,
            None if buf.len() > 65536 => return respond(&mut s, "431 Request Header Fields Too Large", "text/plain", b""),
            None => {}
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut words = head.split_whitespace();
    let method = words.next().unwrap_or("").to_string();
    let target = words.next().unwrap_or("/").to_string();
    let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
    if !shared.on.load(Ordering::Relaxed) {
        return respond(&mut s, "503 Service Unavailable", "text/plain", b"the remote UI is off");
    }
    match (method.as_str(), path) {
        ("GET", "/") | ("GET", "/index.html") => respond(&mut s, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes()),
        ("GET", "/frame.png") => {
            // the loop draws a frame for the next poll only when a poll came in
            shared.wanted.store(true, Ordering::Relaxed);
            let etag = format!("\"{}\"", shared.frame_seq());
            let have = head.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim().eq_ignore_ascii_case("if-none-match").then(|| v.trim().to_string())
            });
            if have.as_deref() == Some(etag.as_str()) {
                // the browser already has this frame: nothing changed, answer without a body
                write!(s, "HTTP/1.1 304 Not Modified\r\nETag: {etag}\r\nConnection: close\r\n\r\n")?;
                return Ok(());
            }
            let png = shared.png.lock().unwrap();
            write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nETag: {etag}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                png.len()
            )?;
            s.write_all(&png)
        }
        ("GET", "/touch") => {
            let q = query_map(query);
            let at = |k: &str| q.get(k).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
            let t = match q.get("e").map(String::as_str) {
                Some("down") => Some(Touch::Down(at("x"), at("y"))),
                Some("move") => Some(Touch::Move(at("x"), at("y"))),
                Some("up") => Some(Touch::Up(at("x"), at("y"))),
                _ => None,
            };
            if let Some(t) = t {
                shared.touches.lock().unwrap().push(t);
            }
            respond(&mut s, "200 OK", "text/plain", b"ok")
        }
        ("POST", "/cmd") => {
            let body = read_body(&mut s, &head, &buf[head_end..])?;
            let line = String::from_utf8_lossy(&body).trim().to_string();
            let (tx, rx) = mpsc::channel();
            shared.cmds.lock().unwrap().push((line, tx));
            let answer = rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| "no answer: the meter loop is busy".to_string());
            respond(&mut s, "200 OK", "text/plain", answer.as_bytes())
        }
        ("POST", "/update") => {
            if content_length(&head) > 512 * 1024 * 1024 {
                return respond(&mut s, "413 Payload Too Large", "text/plain", b"too large");
            }
            let body = read_body(&mut s, &head, &buf[head_end..])?;
            if body.is_empty() {
                return respond(&mut s, "400 Bad Request", "text/plain", b"empty upload");
            }
            let raw = query_map(query).get("name").cloned().unwrap_or_else(|| "OpenDM858Update.GEL".to_string());
            let name: String = raw
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&raw)
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                .collect();
            let name = if name.is_empty() { "OpenDM858Update.GEL".to_string() } else { name };
            let dir = std::path::Path::new("/tmp/opendm858-updates");
            let path = dir.join(&name);
            if std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, &body)).is_err() {
                return respond(&mut s, "500 Internal Server Error", "text/plain", b"cannot keep the upload");
            }
            // the question is the meter's, on its screen: "Install this update?"
            let (tx, rx) = mpsc::channel();
            shared.cmds.lock().unwrap().push((format!("install {}", path.display()), tx));
            let answer = rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| "no answer: the meter loop is busy".to_string());
            if answer.is_empty() {
                let msg = format!("{name} uploaded - answer \"Install this update?\" on the meter's screen");
                respond(&mut s, "200 OK", "text/plain", msg.as_bytes())
            } else {
                respond(&mut s, "400 Bad Request", "text/plain", answer.as_bytes())
            }
        }
        _ => respond(&mut s, "404 Not Found", "text/plain", b"not found"),
    }
}

/// Writes one answer and closes the connection (the page's polls open a new one each time).
fn respond(s: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    s.write_all(body)
}

/// The request's `Content-Length`, 0 when absent or not a number.
fn content_length(head: &str) -> usize {
    head.lines()
        .find_map(|l| {
            let l = l.to_ascii_lowercase();
            l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())
        })
        .unwrap_or(0)
}

/// The request body of a POST: `Content-Length` bytes, `already` being what came with the head.
fn read_body(s: &mut TcpStream, head: &str, already: &[u8]) -> std::io::Result<Vec<u8>> {
    let len = content_length(head);
    let mut body = already.to_vec();
    body.truncate(len.min(body.len()));
    let mut tmp = [0u8; 1024];
    while body.len() < len {
        let n = s.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n.min(len - body.len())]);
    }
    Ok(body)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// `x=1&y=2` as it comes in; the page sends plain numbers, so nothing is percent-decoded.
fn query_map(query: &str) -> std::collections::HashMap<String, String> {
    query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// The page. The image is polled through a throwaway `Image` (no half-frame flicker), the mouse and the fingers
/// are the touch screen in panel coordinates, and the command box runs script lines.
const PAGE: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>OpenDM858 - live UI</title>
<style>
  body { background: #14171c; color: #d7dde4; font-family: system-ui, sans-serif; margin: 0; padding: 16px; }
  h1 { font-size: 18px; font-weight: 600; margin: 0 0 4px; }
  p.sub { color: #8b96a3; margin: 0 0 12px; font-size: 13px; }
  code { color: #c9d4e0; }
  #scr { width: 100%; max-width: 1024px; display: block; border: 1px solid #2a313b; border-radius: 6px;
         touch-action: none; user-select: none; -webkit-user-drag: none; cursor: pointer; }
  .row { display: flex; gap: 8px; margin-top: 10px; flex-wrap: wrap; align-items: center; }
  button, input { background: #1c2128; color: #d7dde4; border: 1px solid #2a313b; border-radius: 6px;
                  padding: 8px 12px; font-size: 14px; }
  button { cursor: pointer; } button:hover { background: #262c35; }
  input { flex: 1; min-width: 260px; }
  #resp { font-size: 13px; color: #8fd18f; } #resp.err { color: #e88; }
</style>
</head>
<body>
<h1>OpenDM858 - live UI (simulated front end)</h1>
<p class="sub">Click or tap the screen: the mouse is the touch screen. The command box runs script lines,
e.g. <code>input 1.2</code>, <code>press FREQ</code>, <code>theme candy</code>, <code>expect function DCV</code>.</p>
<img id="scr" src="/frame.png" draggable="false" alt="meter screen">
<div class="row">
  <button data-cmd="input 1.2">input 1.2</button>
  <button data-cmd="input 0.05">input 0.05</button>
  <button data-cmd="input 0">input 0</button>
  <button data-cmd="press FREQ">FREQ</button>
  <button data-cmd="press SENSOR">SENSOR</button>
  <button data-cmd="theme candy">theme</button>
</div>
<div class="row">
  <input id="cmd" placeholder="script line..." autocomplete="off">
  <button id="send">Run</button>
  <span id="resp"></span>
</div>
<div class="row">
  <input id="up" type="file" accept=".gel,.img,.gz,.GEL,.IMG,.GZ" hidden>
  <button id="uppick">Choose file</button>
  <span id="upname">No file chosen</span>
  <button id="upgo">Upload &amp; install</button>
  <span id="upresp"></span>
</div>
<script>
const scr = document.getElementById('scr');
// Polls as fast as the screen changes: a frame is fetched again only when the ETag says it is new,
// so an unchanged screen answers 304 with no body and the polls are nearly free.
let etag = null;
let objUrl = null;
async function tick() {
  try {
    const r = await fetch('/frame.png', etag ? { headers: { 'If-None-Match': etag } } : undefined);
    if (r.status === 200) {
      etag = r.headers.get('ETag');
      if (objUrl) URL.revokeObjectURL(objUrl);
      objUrl = URL.createObjectURL(await r.blob());
      scr.src = objUrl;
    }
    setTimeout(tick, 20);
  } catch (e) {
    setTimeout(tick, 500);
  }
}
tick();
function at(e) {
  const r = scr.getBoundingClientRect();
  return [Math.round((e.clientX - r.left) * 1024 / r.width), Math.round((e.clientY - r.top) * 600 / r.height)];
}
function touch(kind, e) { const [x, y] = at(e); fetch('/touch?e=' + kind + '&x=' + x + '&y=' + y); }
let down = false;
scr.addEventListener('mousedown', e => { down = true; touch('down', e); e.preventDefault(); });
window.addEventListener('mousemove', e => { if (down) touch('move', e); });
window.addEventListener('mouseup', e => { if (down) { down = false; touch('up', e); } });
scr.addEventListener('touchstart', e => { touch('down', e.touches[0]); e.preventDefault(); }, { passive: false });
scr.addEventListener('touchmove', e => { touch('move', e.touches[0]); e.preventDefault(); }, { passive: false });
scr.addEventListener('touchend', e => { touch('up', e.changedTouches[0]); e.preventDefault(); }, { passive: false });
const resp = document.getElementById('resp');
function run(cmd) {
  fetch('/cmd', { method: 'POST', body: cmd })
    .then(r => r.text())
    .then(t => { resp.textContent = t ? t : 'ok'; resp.className = t ? 'err' : ''; });
}
document.getElementById('send').addEventListener('click', () => run(document.getElementById('cmd').value));
document.getElementById('cmd').addEventListener('keydown', e => { if (e.key === 'Enter') run(e.target.value); });
for (const b of document.querySelectorAll('button[data-cmd]')) b.addEventListener('click', () => run(b.dataset.cmd));
// An update over the network: the file lands on the meter and the meter asks "Install this update?" on its
// screen - the same question as for a file picked on a USB stick. The native picker's own words follow the
// browser's language, so it is hidden behind a button and a name of our own.
document.getElementById('uppick').addEventListener('click', () => document.getElementById('up').click());
document.getElementById('up').addEventListener('change', e => {
  const f = e.target.files[0];
  document.getElementById('upname').textContent = f ? f.name : 'No file chosen';
});
document.getElementById('upgo').addEventListener('click', async () => {
  const f = document.getElementById('up').files[0];
  const out = document.getElementById('upresp');
  if (!f) { out.textContent = 'choose a file first'; out.className = 'err'; return; }
  out.className = '';
  out.textContent = 'uploading ' + f.name + '...';
  try {
    const r = await fetch('/update?name=' + encodeURIComponent(f.name), { method: 'POST', body: f });
    out.textContent = await r.text();
    out.className = r.ok ? '' : 'err';
  } catch (e) {
    out.textContent = 'upload failed';
    out.className = 'err';
  }
});
</script>
</body>
</html>
"#;
