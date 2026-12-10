// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter on the network: a small web server inside the app (port 80 on the meter, `--web PORT` elsewhere).
//!
//! The page (`web/index.html`, built in) shows the screen and the front panel and drives both. The screen
//! goes over a WebSocket as **lossless tile updates**: the frame is cut into 64x40 tiles, only the tiles
//! that changed since what *this client* last got are sent, as one zlib stream (the browser inflates it
//! natively). A frame is always a complete one - the live loop hands over the frame Slint drew - and the page
//! applies all its tiles before it shows them, so there is no tearing.
//!
//! Anyone on the network may watch; using the meter from the page (keys, touches, commands, an update, a
//! reboot) needs *Menu > System > Remote control* on, as upstream's Remote UI did. SCPI (VXI-11, the socket)
//! is separate (`vxi11.rs`).
//!
//!   GET  /                the page
//!   GET  /ws              the WebSocket: frames and state out, keys and touches in
//!   GET  /screen.png      the current screen
//!   GET  /history.csv     the trend's samples as CSV
//!   GET  /state.json      the reading, function, range, LEDs ... (also pushed over the WebSocket)
//!   GET  /scpi.html       the SCPI command reference
//!   POST /cmd             one line of the script language (`key dcv`, `press MATH`, ...); the answer is the status
//!   POST /update          an OpenDM858 image (or GEL) into the recovery slot (needs `X-OpenDM858-Confirm: install`),
//!                         through the same install as the USB stick's; the answer names the CRC-32 of what arrived
//!   POST /reboot          restart the meter (needs `X-OpenDM858-Confirm: reboot`)
//!   POST /local           LOCAL: the controls back from a SCPI client
//!
//! Only the main loop touches the app: the server threads send it [`WebReq`]s, [`WebServer::poll`] runs them.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::app::{Action, App};
use crate::input::touch::Touch;
use crate::ui::layout::{H, W};
use crate::view::View;

const PAGE: &str = include_str!("../web/index.html");
/// A fingerprint of the page: an open tab that reconnects after a firmware update sees it change
/// and reloads, instead of running the old page against the new meter.
const PAGE_ID: u32 = {
    let b = PAGE.as_bytes();
    let mut h: u32 = 0x811c_9dc5;
    let mut i = 0;
    while i < b.len() {
        h = (h ^ b[i] as u32).wrapping_mul(0x0100_0193);
        i += 1;
    }
    h
};
const SCPI_REF: &str = include_str!("../web/scpi.html");
const TILE_W: usize = 64;
const TILE_H: usize = 40;
/// What a refused control says.
const CONTROL_OFF: &str = "Remote control is off: switch it on at the meter (Menu > System > Remote control)";

/// What a server thread asks of the main loop.
pub enum WebReq {
    /// A front-panel key (its code, through the panel's own mapping with SHIFT).
    Key(u8),
    /// The pointer on the screen: down, moved, up (a finger on the panel).
    Down(i32, i32),
    Move(i32, i32),
    Up,
    /// The mouse wheel at (x, y): zoom in (> 1) or out.
    Wheel(i32, i32, f32),
    /// A line of the script language; the reply is the status line (or the error).
    Cmd(String, Sender<String>),
    /// The trend as CSV; the reply is (file name, text).
    Csv(Sender<Result<(String, String), String>>),
    /// An update image or package that arrived, saved at the path: installed by the main loop.
    Install(std::path::PathBuf, Sender<Result<String, String>>),
    /// Restart the meter (after an update).
    Reboot,
    /// The page's "go to local" (refused while a SCPI client locked LOCAL out).
    Local(Sender<Result<(), String>>),
}

/// What the main loop publishes for the clients.
struct Published {
    frame_seq: u64,
    frame: Option<Arc<Vec<u32>>>,
    w: usize,
    h: usize,
    state_seq: u64,
    state: String,
}

struct Shared {
    pubd: Mutex<Published>,
    changed: Condvar,
    clients: AtomicUsize,
    /// The page may use the meter (Menu > System > Remote control).
    control: AtomicBool,
}

/// The server, as the main loop holds it.
pub struct WebServer {
    shared: Arc<Shared>,
    rx: Receiver<WebReq>,
    last: Vec<u32>,
    last_pub: Option<Instant>,
    /// Where the page's pointer is (a release ends where the finger was).
    pointer: (i32, i32),
    pointer_down: bool,
    pub port: u16,
}

impl WebServer {
    /// Listens on `port` (all interfaces) and serves in background threads.
    pub fn start(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        let shared = Arc::new(Shared {
            pubd: Mutex::new(Published { frame_seq: 0, frame: None, w: 0, h: 0, state_seq: 0, state: String::from("{}") }),
            changed: Condvar::new(),
            clients: AtomicUsize::new(0),
            control: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let sh = Arc::clone(&shared);
        std::thread::Builder::new().name("web-accept".into()).spawn(move || {
            for conn in listener.incoming().flatten() {
                let sh = Arc::clone(&sh);
                let tx = tx.clone();
                let _ = std::thread::Builder::new().name("web-conn".into()).spawn(move || {
                    let _ = serve(conn, &sh, &tx);
                });
            }
        })?;
        Ok(Self { shared, rx, last: Vec::new(), last_pub: None, pointer: (0, 0), pointer_down: false, port })
    }

    /// Someone watches the screen (the frames are worth copying more often).
    pub fn watched(&self) -> bool {
        self.shared.clients.load(Ordering::Relaxed) > 0
    }

    /// Hands a drawn frame over (0x00RRGGBB words, `w` x `h`): copied only when it changed, at most 20 times a second
    /// while a client watches, twice a second otherwise (for /screen.png).
    pub fn publish(&mut self, frame: &[u32], w: usize, h: usize) {
        let every = if self.watched() { Duration::from_millis(50) } else { Duration::from_millis(500) };
        if self.last_pub.is_some_and(|t| t.elapsed() < every) {
            return;
        }
        self.last_pub = Some(Instant::now());
        if self.last == frame {
            return;
        }
        self.last.clear();
        self.last.extend_from_slice(frame);
        let mut p = self.shared.pubd.lock().unwrap_or_else(|e| e.into_inner());
        p.frame = Some(Arc::new(frame.to_vec()));
        p.w = w;
        p.h = h;
        p.frame_seq += 1;
        self.shared.changed.notify_all();
    }

    /// Publishes the state (the reading, LEDs ...) when it changed. `shift`/`single`: the panel's SHIFT and SINGLE.
    pub fn publish_state(&mut self, app: &App, shift: bool, single: bool) {
        self.shared.control.store(app.remote_on, Ordering::Relaxed);
        let s = state_json(app, shift, single, self.port);
        let mut p = self.shared.pubd.lock().unwrap_or_else(|e| e.into_inner());
        if p.state != s {
            p.state = s;
            p.state_seq += 1;
            self.shared.changed.notify_all();
        }
    }

    /// Runs what the clients asked for (on the main loop, which owns the app). `shift`/`single` are the panel's, as
    /// the live loop keeps them. True when something was done (the screen is drawn at once).
    pub fn poll(&mut self, app: &mut App, view: &mut dyn View, shift: &mut bool, single: &mut bool) -> bool {
        let mut did = false;
        while let Ok(req) = self.rx.try_recv() {
            did = true;
            match req {
                WebReq::Key(code) => {
                    use opendm858_hal::dm858::panel::{get_group, Frame};
                    let f = Frame::new(get_group::KEYCODE, code, 0x0a);
                    if let Some(a) = crate::input::panel::panel_action(app, f, shift) {
                        if matches!(a, Action::Single) {
                            *single = true;
                        }
                        if matches!(a, Action::RunHold) && app.meter.is_holding() {
                            *single = false;
                        }
                        app.run(a);
                    }
                }
                WebReq::Down(x, y) => {
                    if self.pointer_down {
                        view.touch(app, Touch::Up(self.pointer.0, self.pointer.1));
                    }
                    self.pointer = (x, y);
                    self.pointer_down = true;
                    view.touch(app, Touch::Down(x, y));
                }
                WebReq::Move(x, y) => {
                    if self.pointer_down && self.pointer != (x, y) {
                        self.pointer = (x, y);
                        view.touch(app, Touch::Move(x, y));
                    }
                }
                WebReq::Up => {
                    if self.pointer_down {
                        self.pointer_down = false;
                        view.touch(app, Touch::Up(self.pointer.0, self.pointer.1));
                    }
                }
                WebReq::Wheel(x, y, scale) => view.zoom(app, x, y, scale),
                WebReq::Cmd(line, reply) => {
                    let r = match crate::script::line(app, view, &line) {
                        Ok(()) if !app.toast.is_empty() => format!("{}\ntoast: {}", app.status(), app.toast),
                        Ok(()) => app.status(),
                        Err(e) => format!("error: {e}"),
                    };
                    let _ = reply.send(r);
                }
                WebReq::Csv(reply) => {
                    let _ = reply.send(app.history_csv());
                }
                WebReq::Install(path, reply) => {
                    let _ = reply.send(app.install_now(&path));
                }
                WebReq::Local(reply) => {
                    let _ = reply.send(app.go_local());
                }
                WebReq::Reboot => app.run_remote(Action::Reboot),
            }
        }
        did
    }
}

/// The state the page shows beside the screen, as JSON.
fn state_json(app: &App, shift: bool, single: bool, port: u16) -> String {
    let (num, unit) = app.main_parts();
    let s = app.meter.settings();
    let second = app.second.as_ref().map(|_| app.second_text());
    let model = opendm858_hal::dm858::model::model();
    format!(
        "{{\"num\":{},\"unit\":{},\"function\":{},\"range\":{},\"rate\":{},\"hold\":{},\"calc\":{},\"second\":{},\
         \"leds\":{},\"shift\":{},\"beep\":{},\"view\":{},\"samples\":{},\"live\":{},\"toast\":{},\"model\":{},\
         \"serial\":{},\"version\":{},\"sim\":{},\"port\":{},\"remote\":{},\"remote_text\":{},\"control\":{},\"page\":\"{:08x}\"}}",
        js(&num),
        js(&unit),
        js(s.function.name()),
        js(&app.range_label()),
        js(s.rate.word()),
        app.meter.is_holding(),
        js(app.meter.calculation().name()),
        second.as_deref().map_or("null".into(), js),
        crate::input::panel::led_mask(app, shift, single),
        shift,
        app.cont_beeping(),
        js(app.chart_view_name()),
        app.history_len(),
        app.history_live(),
        js(&app.toast),
        js(model.name()),
        js(opendm858_hal::dm858::model::serial()),
        js(env!("CARGO_PKG_VERSION")),
        app.front.is_sim(),
        port,
        js(app.remote.name()),
        app.remote_text.as_deref().map_or("null".into(), js),
        app.remote_on,
        PAGE_ID
    )
}

/// A JSON string.
fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

// ------------------------------------------------------------------ HTTP

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// The largest body: the recovery slot (32 MiB) for /update, 64 KiB for everything else.
const MAX_UPDATE: usize = 32 * 1024 * 1024;

fn read_request(r: &mut BufReader<TcpStream>) -> std::io::Result<Request> {
    let mut line = String::new();
    r.read_line(&mut line)?;
    let mut it = line.split_whitespace();
    let method = it.next().unwrap_or("").to_string();
    let path = it.next().unwrap_or("/").to_string();
    let mut headers = Vec::new();
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
        if headers.len() > 64 {
            break;
        }
    }
    let len: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let cap = if path.split('?').next() == Some("/update") { MAX_UPDATE } else { 64 * 1024 };
    if len > cap {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "request body too large"));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    Ok(Request { method, path, headers, body })
}

fn respond(s: &mut TcpStream, status: &str, ctype: &str, extra: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nContent-Language: en\r\nCache-Control: no-store\r\nConnection: close\r\n{extra}\r\n",
        body.len()
    )?;
    s.write_all(body)?;
    s.flush()
}

fn serve(conn: TcpStream, sh: &Arc<Shared>, tx: &Sender<WebReq>) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut reader = BufReader::new(conn.try_clone()?);
    let req = read_request(&mut reader)?;
    let mut out = conn;
    let path = req.path.split('?').next().unwrap_or("/").to_string();
    match (req.method.as_str(), path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => respond(&mut out, "200 OK", "text/html; charset=utf-8", "", PAGE.as_bytes()),
        ("GET", "/ws") if req.header("upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) => {
            let key = req.header("sec-websocket-key").unwrap_or("").to_string();
            let accept = base64(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
            write!(
                out,
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            )?;
            out.flush()?;
            out.set_read_timeout(None)?;
            websocket(reader, out, sh, tx)
        }
        ("GET", "/screen.png") => {
            let png = {
                let p = sh.pubd.lock().unwrap_or_else(|e| e.into_inner());
                p.frame.as_ref().map(|f| opendm858_render::png::png(p.w as u32, p.h as u32, f))
            };
            match png {
                Some(b) => respond(&mut out, "200 OK", "image/png", &format!("Content-Disposition: inline; filename=\"dm858-screen-{}.png\"\r\n", stamp()), &b),
                None => respond(&mut out, "503 Service Unavailable", "text/plain", "", b"no frame yet\n"),
            }
        }
        ("GET", "/state.json") => {
            let s = sh.pubd.lock().unwrap_or_else(|e| e.into_inner()).state.clone();
            respond(&mut out, "200 OK", "application/json", "", s.as_bytes())
        }
        ("GET", "/history.csv") | ("GET", "/window.csv") => {
            let (rtx, rrx) = mpsc::channel();
            let _ = tx.send(WebReq::Csv(rtx));
            match rrx.recv_timeout(Duration::from_secs(10)) {
                Ok(Ok((name, csv))) => respond(
                    &mut out,
                    "200 OK",
                    "text/csv; charset=utf-8",
                    &format!("Content-Disposition: attachment; filename=\"{name}\"\r\n"),
                    csv.as_bytes(),
                ),
                Ok(Err(e)) => respond(&mut out, "409 Conflict", "text/plain; charset=utf-8", "", format!("{e}\n").as_bytes()),
                Err(_) => respond(&mut out, "504 Gateway Timeout", "text/plain", "", b"the meter did not answer\n"),
            }
        }
        // the rest uses the meter: only with Remote control on (LOCAL, which gives the panel its controls back, always)
        ("POST", p) if p != "/local" && !sh.control.load(Ordering::Relaxed) => {
            respond(&mut out, "403 Forbidden", "text/plain; charset=utf-8", "", format!("{CONTROL_OFF}\n").as_bytes())
        }
        ("POST", "/update") => {
            if req.header("x-opendm858-confirm") != Some("install") {
                return respond(&mut out, "403 Forbidden", "text/plain", "", b"an update needs the header X-OpenDM858-Confirm: install\n");
            }
            let crc = opendm858_render::png::crc32(&req.body);
            // the file name says what it is (a GEL is unpacked, an image goes in as it is)
            let gel = req.body.starts_with(&[0x1f, 0x8b]);
            let path = std::path::PathBuf::from(if gel { "/tmp/opendm858-web-update.GEL" } else { "/tmp/opendm858-web-update.img" });
            let (status, msg) = match std::fs::write(&path, &req.body) {
                Err(e) => ("500 Internal Server Error", format!("{}: {e}", path.display())),
                Ok(()) => {
                    let (rtx, rrx) = mpsc::channel();
                    let _ = tx.send(WebReq::Install(path.clone(), rtx));
                    let r = rrx.recv_timeout(Duration::from_secs(120)).unwrap_or_else(|_| Err("the meter did not answer".into()));
                    let _ = std::fs::remove_file(&path);
                    match r {
                        Ok(m) => ("200 OK", m),
                        Err(e) => ("409 Conflict", e),
                    }
                }
            };
            let body = format!("{{\"ok\":{},\"bytes\":{},\"crc32\":\"{crc:08x}\",\"message\":{}}}", status.starts_with("200"), req.body.len(), js(&msg));
            respond(&mut out, status, "application/json", "", body.as_bytes())
        }
        ("POST", "/reboot") => {
            if req.header("x-opendm858-confirm") != Some("reboot") {
                return respond(&mut out, "403 Forbidden", "text/plain", "", b"a reboot needs the header X-OpenDM858-Confirm: reboot\n");
            }
            respond(&mut out, "200 OK", "text/plain", "", b"rebooting\n")?;
            let _ = tx.send(WebReq::Reboot);
            Ok(())
        }
        ("POST", "/local") => {
            let (rtx, rrx) = mpsc::channel();
            let _ = tx.send(WebReq::Local(rtx));
            match rrx.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(())) => respond(&mut out, "200 OK", "text/plain", "", b"local\n"),
                Ok(Err(e)) => respond(&mut out, "409 Conflict", "text/plain; charset=utf-8", "", format!("{e}\n").as_bytes()),
                Err(_) => respond(&mut out, "504 Gateway Timeout", "text/plain", "", b"the meter did not answer\n"),
            }
        }
        ("GET", "/scpi.html") => respond(&mut out, "200 OK", "text/html; charset=utf-8", "", SCPI_REF.as_bytes()),
        ("POST", "/cmd") => {
            let line = String::from_utf8_lossy(&req.body).trim().to_string();
            let (rtx, rrx) = mpsc::channel();
            let _ = tx.send(WebReq::Cmd(line, rtx));
            let r = rrx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| "error: the meter did not answer".into());
            respond(&mut out, "200 OK", "text/plain; charset=utf-8", "", format!("{r}\n").as_bytes())
        }
        _ => respond(&mut out, "404 Not Found", "text/plain", "", b"not found\n"),
    }
}

fn stamp() -> String {
    file_stamp(std::time::SystemTime::now())
}

/// `20261210-153000` (UTC) for file names.
pub fn file_stamp(t: std::time::SystemTime) -> String {
    let secs = t.duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    let (y, mo, day) = civil_from_days((secs / 86_400) as i64);
    let rem = secs % 86_400;
    format!("{y:04}{mo:02}{day:02}-{:02}{:02}{:02}", rem / 3600, rem / 60 % 60, rem % 60)
}

/// Days since 1970-01-01 to (year, month, day) - Howard Hinnant's algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

// ------------------------------------------------------------------ WebSocket

fn ws_send(s: &mut TcpStream, opcode: u8, data: &[u8]) -> std::io::Result<()> {
    let mut h = vec![0x80 | opcode];
    let n = data.len();
    if n < 126 {
        h.push(n as u8);
    } else if n < 65536 {
        h.push(126);
        h.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        h.push(127);
        h.extend_from_slice(&(n as u64).to_be_bytes());
    }
    s.write_all(&h)?;
    s.write_all(data)?;
    s.flush()
}

/// One client frame: (opcode, payload); None at the end of the connection.
fn ws_read(r: &mut BufReader<TcpStream>) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut h = [0u8; 2];
    if r.read_exact(&mut h).is_err() {
        return Ok(None);
    }
    let opcode = h[0] & 0x0f;
    let masked = h[1] & 0x80 != 0;
    let mut n = (h[1] & 0x7f) as u64;
    if n == 126 {
        let mut b = [0u8; 2];
        r.read_exact(&mut b)?;
        n = u16::from_be_bytes(b) as u64;
    } else if n == 127 {
        let mut b = [0u8; 8];
        r.read_exact(&mut b)?;
        n = u64::from_be_bytes(b);
    }
    if n > 1 << 20 {
        return Ok(None); // the page never sends that much: not ours
    }
    let mut mask = [0u8; 4];
    if masked {
        r.read_exact(&mut mask)?;
    }
    let mut data = vec![0u8; n as usize];
    r.read_exact(&mut data)?;
    if masked {
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Ok(Some((opcode, data)))
}

/// A WebSocket client: this thread reads its input, a second one sends it frames and state.
fn websocket(mut reader: BufReader<TcpStream>, out: TcpStream, sh: &Arc<Shared>, tx: &Sender<WebReq>) -> std::io::Result<()> {
    sh.clients.fetch_add(1, Ordering::Relaxed);
    let closed = Arc::new(AtomicBool::new(false));
    let writer = {
        let sh = Arc::clone(sh);
        let closed = Arc::clone(&closed);
        let mut out = out.try_clone()?;
        std::thread::Builder::new().name("web-ws-out".into()).spawn(move || {
            let _ = ws_writer(&mut out, &sh, &closed);
            closed.store(true, Ordering::Relaxed);
            let _ = out.shutdown(std::net::Shutdown::Both);
        })?
    };
    let mut pong = out;
    while !closed.load(Ordering::Relaxed) {
        let Some((opcode, data)) = ws_read(&mut reader)? else { break };
        match opcode {
            0x1 => {
                if let Some(req) = parse_input(&String::from_utf8_lossy(&data)) {
                    if sh.control.load(Ordering::Relaxed) {
                        let _ = tx.send(req);
                    }
                }
            }
            0x8 => break,
            0x9 => {
                let _ = ws_send(&mut pong, 0xA, &data);
            }
            _ => {}
        }
    }
    closed.store(true, Ordering::Relaxed);
    sh.changed.notify_all();
    let _ = writer.join();
    sh.clients.fetch_sub(1, Ordering::Relaxed);
    Ok(())
}

/// The page's messages: `key 3`, `down X Y`, `move X Y`, `up`, `wheel X Y SCALE`.
fn parse_input(s: &str) -> Option<WebReq> {
    let w: Vec<&str> = s.split_whitespace().collect();
    let n = |i: usize| w.get(i).and_then(|v| v.parse::<f32>().ok());
    let xy = |i: usize| -> Option<(i32, i32)> {
        let x = n(i)?.round() as i32;
        let y = n(i + 1)?.round() as i32;
        Some((x.clamp(0, W - 1), y.clamp(0, H - 1)))
    };
    Some(match *w.first()? {
        "key" => WebReq::Key(w.get(1)?.parse().ok()?),
        "down" => {
            let (x, y) = xy(1)?;
            WebReq::Down(x, y)
        }
        "move" => {
            let (x, y) = xy(1)?;
            WebReq::Move(x, y)
        }
        "up" => WebReq::Up,
        "wheel" => {
            let (x, y) = xy(1)?;
            WebReq::Wheel(x, y, n(3)?.clamp(0.25, 4.0))
        }
        _ => return None,
    })
}

/// Sends what changed: the state as text, the frame as the tiles that differ from what this client has.
fn ws_writer(out: &mut TcpStream, sh: &Arc<Shared>, closed: &AtomicBool) -> std::io::Result<()> {
    let mut frame_seq = 0u64;
    let mut state_seq = 0u64;
    let mut have: Option<Arc<Vec<u32>>> = None;
    loop {
        let (frame, w, h, state) = {
            let mut p = sh.pubd.lock().unwrap_or_else(|e| e.into_inner());
            while p.frame_seq == frame_seq && p.state_seq == state_seq && !closed.load(Ordering::Relaxed) {
                p = sh.changed.wait_timeout(p, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            }
            if closed.load(Ordering::Relaxed) {
                return Ok(());
            }
            let frame = (p.frame_seq != frame_seq).then(|| p.frame.clone()).flatten();
            let state = (p.state_seq != state_seq).then(|| p.state.clone());
            frame_seq = p.frame_seq;
            state_seq = p.state_seq;
            (frame, p.w, p.h, state)
        };
        if let Some(s) = state {
            ws_send(out, 0x1, s.as_bytes())?;
        }
        if let Some(f) = frame {
            if let Some(msg) = encode_frame(frame_seq, w, h, &f, have.as_ref().map(|v| v.as_slice())) {
                ws_send(out, 0x2, &msg)?;
            }
            have = Some(f);
        }
    }
}

/// A frame message: `ODF1`, seq u32, width u16, height u16, tile w u16, tile h u16, n u16, n tile indices
/// u16 (row-major), then one zlib stream of the tiles' RGB pixels, each tile row after row. Only the tiles
/// that differ from `prev` (all of them without one). None when nothing changed.
pub fn encode_frame(seq: u64, w: usize, h: usize, cur: &[u32], prev: Option<&[u32]>) -> Option<Vec<u8>> {
    let tx_n = w.div_ceil(TILE_W);
    let ty_n = h.div_ceil(TILE_H);
    let mut tiles: Vec<u16> = Vec::new();
    for ty in 0..ty_n {
        for tx in 0..tx_n {
            let (x0, y0) = (tx * TILE_W, ty * TILE_H);
            let (x1, y1) = ((x0 + TILE_W).min(w), (y0 + TILE_H).min(h));
            let differs = match prev {
                Some(p) if p.len() == cur.len() => (y0..y1).any(|y| cur[y * w + x0..y * w + x1] != p[y * w + x0..y * w + x1]),
                _ => true,
            };
            if differs {
                tiles.push((ty * tx_n + tx) as u16);
            }
        }
    }
    if tiles.is_empty() {
        return None;
    }
    let mut raw = Vec::with_capacity(tiles.len() * TILE_W * TILE_H * 3);
    for &t in &tiles {
        let (tx, ty) = (t as usize % tx_n, t as usize / tx_n);
        let (x0, y0) = (tx * TILE_W, ty * TILE_H);
        let (x1, y1) = ((x0 + TILE_W).min(w), (y0 + TILE_H).min(h));
        for y in y0..y1 {
            for &p in &cur[y * w + x0..y * w + x1] {
                raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
    }
    let mut msg = Vec::with_capacity(18 + tiles.len() * 2 + raw.len() / 4);
    msg.extend_from_slice(b"ODF1");
    msg.extend_from_slice(&(seq as u32).to_le_bytes());
    for v in [w, h, TILE_W, TILE_H, tiles.len()] {
        msg.extend_from_slice(&(v as u16).to_le_bytes());
    }
    for t in &tiles {
        msg.extend_from_slice(&t.to_le_bytes());
    }
    msg.extend_from_slice(&opendm858_render::png::zlib_rows(&raw, TILE_W * 3));
    Some(msg)
}

// ------------------------------------------------------------------ SHA-1 and Base64 (the handshake)

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut m = data.to_vec();
    let bits = (data.len() as u64) * 8;
    m.push(0x80);
    while m.len() % 64 != 56 {
        m.push(0);
    }
    m.extend_from_slice(&bits.to_be_bytes());
    for block in m.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[4 * i], block[4 * i + 1], block[4 * i + 2], block[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(v);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_websocket_handshake_matches_rfc6455() {
        // the example of RFC 6455, section 1.3
        let k = "dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
        assert_eq!(base64(&sha1(k.as_bytes())), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(base64(b"ab"), "YWI=");
    }

    #[test]
    fn a_frame_sends_only_the_tiles_that_changed() {
        let (w, h) = (128, 80); // 2 x 2 tiles
        let a = vec![0x00_10_20_30u32; w * h];
        let full = encode_frame(1, w, h, &a, None).unwrap();
        assert_eq!(&full[..4], b"ODF1");
        assert_eq!(u16::from_le_bytes([full[16], full[17]]), 4);
        assert!(encode_frame(2, w, h, &a, Some(&a)).is_none());
        let mut b = a.clone();
        b[(50 * w) + 70] = 0xff_ff_ff; // tile (1, 1)
        let d = encode_frame(3, w, h, &b, Some(&a)).unwrap();
        assert_eq!(u16::from_le_bytes([d[16], d[17]]), 1);
        assert_eq!(u16::from_le_bytes([d[18], d[19]]), 3);
    }

    #[test]
    fn the_page_messages_parse_and_stay_on_the_screen() {
        assert!(matches!(parse_input("key 19"), Some(WebReq::Key(19))));
        assert!(matches!(parse_input("down 5000 -3"), Some(WebReq::Down(1023, 0))));
        assert!(matches!(parse_input("up"), Some(WebReq::Up)));
        assert!(parse_input("rm -rf /").is_none());
    }
}
