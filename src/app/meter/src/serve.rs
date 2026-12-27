// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's screen in a web browser: the frames go out over HTTP, and the browser's mouse and fingers come back
//! as the touch screen's, on the same code paths a finger on the panel takes. `--live` serves it beside the panel -
//! the meter's remote page, which uses the meter only while Settings > Network > Remote access lets it.
//! `--serve [ADDR]` runs the app like `--live` with the page in the panel's place: the UI looked at and driven on a
//! PC. Nothing is persisted there: the app runs without a settings file.
//!
//! The page asks `/frame?since=N` for the screen: the rectangles that changed after its frame N, run-length encoded,
//! as soon as a newer frame is drawn (or the whole screen when it is new or too far behind); it posts its fingers'
//! steps to `/touch`, a line each (`down 1 512 300`: the step, the finger - 0 the mouse, 1 to 9 the touches - and
//! where, in panel coordinates, 1024 x 600), one request at a time so they arrive in order, and `/cmd` runs one
//! script line (`src/script.rs`: `input 1.2`,
//! `press FREQ`, `expect function DCV`, ...); its answer is the error, if any. `/trend.csv` downloads the readings the
//! trend holds (`opendm858_dmm::core::csv`), for anyone who sees the screen.

use log::{error, info, warn};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use opendm858_dmm::core::csv;
use opendm858_dmm::core::memory::Memory;
use opendm858_render::Rect;

use crate::ui::layout::{H, W};

use crate::input::touch::{Phase, Touch, REMOTE};
use crate::view::View;
use crate::{make_app, make_view, script, HwOpts};

/// A lock of the server's shared state, taken whatever became of the thread that held it last: a request that
/// panicked leaves the server serving (the meter's other locks do the same, e.g. remote's hub).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The history the server keeps for browsers that are behind (words); further behind, they get the whole screen.
const HISTORY_WORDS: usize = 1 << 20;
/// The encoder falls this many frames behind only when the meter cannot keep up: the loop then stops handing it
/// changes, and the browsers catch up with the whole screen.
const JOBS_MAX: usize = 8;
/// The pixel buffers kept for the loop to fill again.
const SPARE_MAX: usize = 4;
/// The most a page's fingers or a command line may weigh: far more than any sends, far less than the meter's memory.
const SMALL_BODY: usize = 64 * 1024;

/// One drawn frame's changes (`encode_rect` records), or the whole screen, at frame `seq`; with the answer for a
/// browser that needs just this, deflated once on first demand and then shared by every browser.
struct Delta {
    seq: u64,
    words: Vec<u32>,
    deflated: OnceLock<Vec<u8>>,
}

impl Delta {
    fn new(seq: u64, words: Vec<u32>) -> Arc<Self> {
        Arc::new(Self { seq, words, deflated: OnceLock::new() })
    }

    /// The answer that brings a browser to this frame from the one before (or from nothing, for the whole screen).
    fn answer(&self) -> &[u8] {
        self.deflated.get_or_init(|| deflate(self.seq, std::slice::from_ref(&self.words.as_slice())))
    }
}

/// An answer, deflated (the browser inflates it, `Content-Encoding: deflate`): `W H seq-low seq-high`, then `parts`.
/// The screen's runs and repeats shrink it several times over, so the meter's network driver, which copies every
/// byte by hand, has that much less to send.
fn deflate(seq: u64, parts: &[&[u32]]) -> Vec<u8> {
    let n: usize = parts.iter().map(|p| p.len()).sum();
    let mut bytes = Vec::with_capacity((4 + n) * 4);
    for w in [W as u32, H as u32, seq as u32, (seq >> 32) as u32].iter().chain(parts.iter().flat_map(|p| p.iter())) {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    miniz_oxide::deflate::compress_to_vec_zlib(&bytes, 1)
}

/// What a browser gets: one drawn frame's changes (or the whole screen), ready to send, or several frames' changes.
enum Answer {
    One(Arc<Delta>),
    Many(u64, Vec<Arc<Delta>>),
}

impl Answer {
    fn bytes(&self) -> std::borrow::Cow<'_, [u8]> {
        match self {
            Answer::One(d) => std::borrow::Cow::Borrowed(d.answer()),
            Answer::Many(seq, ds) => {
                let parts: Vec<&[u32]> = ds.iter().map(|d| d.words.as_slice()).collect();
                std::borrow::Cow::Owned(deflate(*seq, &parts))
            }
        }
    }
}
/// A browser that asked within this is watching: the drawn frames are recorded for it.
const WATCHING: Duration = Duration::from_secs(3);
/// A browser that touched or commanded the meter within this has the controls (the curtain names it).
const CONTROLLING: Duration = Duration::from_secs(10);

/// The browsers on the network, by address: when each last asked for the screen, and the one that last used the
/// meter - a touch, a command, an upload - with when.
#[derive(Default)]
struct Peers {
    watching: Vec<(IpAddr, Instant)>,
    used: Option<(IpAddr, Instant)>,
}

impl Peers {
    /// `who` asked for the screen at `now`; those not heard of for a while are forgotten.
    fn watched(&mut self, who: IpAddr, now: Instant) {
        self.watching.retain(|(a, t)| *a != who && now.duration_since(*t) < WATCHING);
        self.watching.push((who, now));
    }

    /// The addresses watching at `now`.
    fn viewers(&self, now: Instant) -> usize {
        self.watching.iter().filter(|(_, t)| now.duration_since(*t) < WATCHING).count()
    }

    /// The address that has the controls at `now`.
    fn controller(&self, now: Instant) -> Option<IpAddr> {
        self.used.filter(|(_, t)| now.duration_since(*t) < CONTROLLING).map(|(a, _)| a)
    }
}
/// How long a poll waits for a frame newer than the browser's.
const POLL_WAIT: Duration = Duration::from_secs(2);

/// The screen for the browsers.
#[derive(Default)]
struct Frames {
    /// The number of the frame on screen: one more for every drawn frame that changed something.
    seq: u64,
    /// The recent frames' changes, oldest first. Kept only while a browser watches, and without gaps.
    recent: VecDeque<Arc<Delta>>,
    /// The words in `recent`.
    words: usize,
    /// The whole screen at a frame number, encoded when a browser needed it.
    whole: Option<Arc<Delta>>,
    /// A browser waits for the whole screen.
    want_whole: bool,
    /// The whole screen is with the encoder.
    whole_queued: bool,
    /// The words of the last whole screen: a browser that is behind gets the changes up to this much, as they cost
    /// the loop nothing more and the whole screen costs it a copy.
    whole_words: usize,
    /// When a browser last asked.
    asked: Option<Instant>,
}

/// Work for the encoder thread, in the order the loop drew.
enum Job {
    /// A drawn frame: the rectangles that changed, on screen as `(x, y, w, h)`, and their pixels, packed rectangle by
    /// rectangle, row by row.
    Frame(Vec<(usize, usize, usize, usize)>, Vec<u32>),
    /// A frame drawn while nobody watches: only its number counts.
    Skip,
    /// The whole screen as drawn last, `w` pixels a row.
    Whole(Vec<u32>, usize),
}

/// Run-length encodes pixels (0x00RRGGBB, the frame's): a word with the top bit set is a run of three or more (its
/// count, then the pixel), one without a literal stretch (its count, then the pixels, copied as they are). The
/// screen is mostly flat colour.
fn rle(p: &[u32], out: &mut Vec<u32>) {
    let n = p.len();
    let run_at = |i: usize| i + 2 < n && p[i] == p[i + 1] && p[i] == p[i + 2];
    let mut i = 0;
    while i < n {
        let start = i;
        while i < n && !run_at(i) {
            i += 1;
        }
        if i > start {
            out.push((i - start) as u32);
            out.extend_from_slice(&p[start..i]);
        }
        if i < n {
            let v = p[i];
            let mut j = i + 3;
            while j < n && p[j] == v {
                j += 1;
            }
            out.push(0x8000_0000 | (j - i) as u32);
            out.push(v);
            i = j;
        }
    }
}

/// `r` on a `w` x `h` screen, as `(x, y, w, h)`; `None` when none of it is on screen.
fn clamp(r: &Rect, w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let (x0, x1) = (r.x.clamp(0, w as i32) as usize, (r.x + r.w).clamp(0, w as i32) as usize);
    let (y0, y1) = (r.y.clamp(0, h as i32) as usize, (r.y + r.h).clamp(0, h as i32) as usize);
    (x0 < x1 && y0 < y1).then_some((x0, y0, x1 - x0, y1 - y0))
}

/// One rectangle `(x, y, w, h)` as `x y w h n` and n words: its pixels row by row, run-length encoded (a run or a
/// stretch never crosses a row, though the decoding allows it). Its first row starts `px`, the next ones `stride`
/// apart.
fn encode_rows(px: &[u32], stride: usize, (x, y, rw, rh): (usize, usize, usize, usize), out: &mut Vec<u32>) {
    out.extend_from_slice(&[x as u32, y as u32, rw as u32, rh as u32, 0]);
    let (n_at, start) = (out.len() - 1, out.len());
    for row in 0..rh {
        rle(&px[row * stride..row * stride + rw], out);
    }
    out[n_at] = (out.len() - start) as u32;
}

/// One rectangle of `frame` (`w` pixels a row), as `encode_rows`.
fn encode_rect(frame: &[u32], w: usize, r: &Rect, out: &mut Vec<u32>) {
    if let Some(c) = clamp(r, w, frame.len() / w.max(1)) {
        encode_rows(&frame[c.1 * w + c.0..], w, c, out);
    }
}

/// What the HTTP threads share with the meter loop: the screen out, the touches and commands in. Lives with the
/// loop - `--serve` runs its own, and `--live` serves the meter's screen from its start.
pub(super) struct Shared {
    /// The screen for the browsers, and its signal: a frame was encoded, or the whole screen.
    frames: Mutex<Frames>,
    changed: Condvar,
    /// The loop's work for the encoder thread, and its signal. The loop only copies pixels; the encoding is the
    /// encoder's, off the loop.
    jobs: Mutex<VecDeque<Job>>,
    job: Condvar,
    /// Pixel buffers back from the encoder, for the loop to fill again.
    spare: Mutex<Vec<Vec<u32>>>,
    /// The browser's finger steps, applied in order on the next turn, and its fingers that are down.
    touches: Mutex<Fingers>,
    /// Script lines from the page's command box, with where each answer goes.
    cmds: Mutex<Vec<(String, mpsc::Sender<String>)>>,
    /// The browser may control the meter - touches, commands, uploads: Remote control switches it, the curtain's tile
    /// or Settings > Network > Remote access (`--serve`
    /// keeps it on). The screen is shown either way.
    control: AtomicBool,
    /// What the encoder thread has done, for the loop's statistics: frames encoded, frames skipped (nobody watched),
    /// whole screens encoded, and its CPU time in nanoseconds as of its last job.
    encoded: AtomicU64,
    skipped: AtomicU64,
    wholes: AtomicU64,
    encoder_cpu_ns: AtomicU64,
    /// What `/trend.csv` reads: the core's reading memory, and the system clock's time of the core's time zero in Unix
    /// nanoseconds. The loop sets both every turn, so a clock set later (by NTP) shows at once.
    export: Mutex<Option<(Arc<Memory>, csv::Stamps)>>,
    /// Who watches and who has the controls, for the curtain.
    peers: Mutex<Peers>,
    /// The LXI identification (XML) discovery tools read at `/lxi/identification`; the loop keeps it current.
    lxi: Mutex<String>,
    /// The USB stick's root while one is in: `/files.json` lists it and `/files/...` sends its files.
    stick: Mutex<Option<std::path::PathBuf>>,
}

/// What the encoder thread has done so far (`Shared::encoder_load`).
#[derive(Clone, Copy, Default)]
pub(super) struct EncoderLoad {
    pub encoded: u64,
    pub skipped: u64,
    pub wholes: u64,
    pub cpu: Duration,
}

impl Shared {
    pub(super) fn new() -> Self {
        Self {
            frames: Mutex::new(Frames { whole_words: (W * H) as usize, ..Frames::default() }),
            changed: Condvar::new(),
            jobs: Mutex::new(VecDeque::new()),
            job: Condvar::new(),
            spare: Mutex::new(Vec::new()),
            touches: Mutex::new(Fingers::default()),
            cmds: Mutex::new(Vec::new()),
            control: AtomicBool::new(false),
            encoded: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            wholes: AtomicU64::new(0),
            encoder_cpu_ns: AtomicU64::new(0),
            export: Mutex::new(None),
            peers: Mutex::new(Peers::default()),
            lxi: Mutex::new(String::new()),
            stick: Mutex::new(None),
        }
    }

    /// The browsers watching the screen now, each address once.
    pub(super) fn viewers(&self) -> usize {
        lock(&self.peers).viewers(Instant::now())
    }

    /// The address of the browser that has the controls: it used the meter in the last seconds, and may.
    pub(super) fn controller(&self) -> Option<String> {
        if !self.control.load(Ordering::Relaxed) {
            return None;
        }
        lock(&self.peers).controller(Instant::now()).map(|a| a.to_string())
    }

    /// The loop's part of `/trend.csv`: the reading memory, the core's clock now, and the meter's offset from UTC
    /// (its stamps and the file's name are in the meter's own time).
    pub(super) fn set_export(&self, memory: Arc<Memory>, core_now_ns: u64, offset_min: i32) {
        let epoch_unix_ns = unix_ns() - i128::from(core_now_ns);
        *lock(&self.export) = Some((memory, csv::Stamps { epoch_unix_ns, offset_min }));
    }

    /// What the encoder thread has done so far.
    pub(super) fn encoder_load(&self) -> EncoderLoad {
        EncoderLoad {
            encoded: self.encoded.load(Ordering::Relaxed),
            skipped: self.skipped.load(Ordering::Relaxed),
            wholes: self.wholes.load(Ordering::Relaxed),
            cpu: Duration::from_nanos(self.encoder_cpu_ns.load(Ordering::Relaxed)),
        }
    }

    /// The LXI identification as the meter has it now.
    pub(super) fn set_lxi(&self, xml: String) {
        *lock(&self.lxi) = xml;
    }

    /// The USB stick's root as the meter has it now.
    pub(super) fn set_stick(&self, root: Option<std::path::PathBuf>) {
        *lock(&self.stick) = root;
    }

    /// Whether the browser may control the meter. Turned off, the browser's fingers that are down are cancelled: none
    /// stays down on the meter.
    pub(super) fn set_control(&self, on: bool) {
        if self.control.swap(on, Ordering::Relaxed) && !on {
            lock(&self.touches).cancel(None);
        }
    }

    /// A frame was drawn: `rects` changed in `frame` (`w` pixels a row). While a browser watches, their pixels are
    /// copied for the encoder; otherwise nobody pays for them.
    pub(super) fn drawn(&self, rects: &[Rect], frame: &[u32], w: usize) {
        if rects.is_empty() {
            return;
        }
        let watching = lock(&self.frames).asked.is_some_and(|t| t.elapsed() < WATCHING);
        let job = if watching && lock(&self.jobs).len() < JOBS_MAX {
            let h = frame.len() / w.max(1);
            let on_screen: Vec<_> = rects.iter().filter_map(|r| clamp(r, w, h)).collect();
            let mut px = lock(&self.spare).pop().unwrap_or_default();
            px.clear();
            for &(x, y, rw, rh) in &on_screen {
                for row in y..y + rh {
                    px.extend_from_slice(&frame[row * w + x..row * w + x + rw]);
                }
            }
            Job::Frame(on_screen, px)
        } else {
            Job::Skip
        };
        self.queue(job);
    }

    /// A browser waits for the whole screen: the loop hands it over with `whole`.
    pub(super) fn wants_whole(&self) -> bool {
        lock(&self.frames).want_whole
    }

    /// The whole screen as drawn last (`w` pixels a row), for the browsers that wait for it: copied for the encoder.
    pub(super) fn whole(&self, frame: &[u32], w: usize) {
        let mut px = lock(&self.spare).pop().unwrap_or_default();
        px.clear();
        px.extend_from_slice(frame);
        {
            let mut f = lock(&self.frames);
            f.want_whole = false;
            f.whole_queued = true;
        }
        self.queue(Job::Whole(px, w));
    }

    fn queue(&self, job: Job) {
        lock(&self.jobs).push_back(job);
        self.job.notify_one();
    }

    /// The encoder thread: encodes the loop's frames in order and numbers them, so a browser only ever sees encoded
    /// frames.
    fn encode_forever(&self) {
        loop {
            {
                let mut q = lock(&self.jobs);
                while q.is_empty() {
                    q = self.job.wait(q).unwrap_or_else(PoisonError::into_inner);
                }
            }
            self.work();
        }
    }

    /// Encodes the queued frames.
    fn work(&self) {
        loop {
            let job = lock(&self.jobs).pop_front();
            let Some(job) = job else { return };
            match job {
                Job::Skip => {
                    let mut f = lock(&self.frames);
                    f.seq += 1;
                    f.recent.clear();
                    f.words = 0;
                    self.skipped.fetch_add(1, Ordering::Relaxed);
                }
                Job::Frame(rects, px) => {
                    let mut enc = Vec::new();
                    let mut at = 0;
                    for &c in &rects {
                        encode_rows(&px[at..], c.2, c, &mut enc);
                        at += c.2 * c.3;
                    }
                    self.recycle(px);
                    let mut f = lock(&self.frames);
                    f.seq += 1;
                    f.words += enc.len();
                    let seq = f.seq;
                    f.recent.push_back(Delta::new(seq, enc));
                    while f.words > HISTORY_WORDS {
                        match f.recent.pop_front() {
                            Some(d) => f.words -= d.words.len(),
                            None => break,
                        }
                    }
                    self.encoded.fetch_add(1, Ordering::Relaxed);
                }
                Job::Whole(px, w) => {
                    let mut enc = Vec::new();
                    encode_rect(&px, w, &Rect::new(0, 0, w as i32, (px.len() / w.max(1)) as i32), &mut enc);
                    self.recycle(px);
                    let mut f = lock(&self.frames);
                    f.whole_words = enc.len();
                    f.whole = Some(Delta::new(f.seq, enc));
                    f.whole_queued = false;
                    self.wholes.fetch_add(1, Ordering::Relaxed);
                }
            }
            self.changed.notify_all();
            self.encoder_cpu_ns.store(crate::sys::thread_cpu().as_nanos() as u64, Ordering::Relaxed);
        }
    }

    fn recycle(&self, px: Vec<u32>) {
        let mut spare = lock(&self.spare);
        if spare.len() < SPARE_MAX {
            spare.push(px);
        }
    }

    /// The answer to a browser that has frame `since` (0: none): the changes after `since`, or the whole screen when
    /// they are not all kept or would be more than the whole screen. Waits for a frame newer than the browser's;
    /// `None` when none came in `POLL_WAIT`. The answer is deflated by the caller, outside the lock.
    fn since(&self, since: u64) -> Option<Answer> {
        let deadline = Instant::now() + POLL_WAIT;
        let mut f = lock(&self.frames);
        f.asked = Some(Instant::now());
        while f.seq == since {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            f = self.changed.wait_timeout(f, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        if since != 0 && since < f.seq && f.recent.front().is_some_and(|d| d.seq <= since + 1) {
            let missing: Vec<Arc<Delta>> = f.recent.iter().filter(|d| d.seq > since).cloned().collect();
            if missing.iter().map(|d| d.words.len()).sum::<usize>() <= f.whole_words {
                return Some(match <[Arc<Delta>; 1]>::try_from(missing) {
                    Ok([one]) => Answer::One(one),
                    Err(many) => Answer::Many(f.seq, many),
                });
            }
        }
        let now = f.seq;
        while !f.whole.as_ref().is_some_and(|d| d.seq >= now) {
            // once: the browsers that wait meanwhile get the same one
            if !f.whole_queued {
                f.want_whole = true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            f = self.changed.wait_timeout(f, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        f.whole.clone().map(Answer::One)
    }

    /// Every finger step since the last call, in order; a finger the page has not been heard of for [`STALE`] is
    /// cancelled (a tab closed or hidden with the finger down).
    pub(super) fn drain_touches(&self) -> Vec<Touch> {
        let mut f = lock(&self.touches);
        if let Some(before) = Instant::now().checked_sub(STALE) {
            f.cancel(Some(before));
        }
        std::mem::take(&mut f.steps)
    }

    /// Every command from the command box since the last call, with where its answer goes.
    pub(super) fn drain_cmds(&self) -> Vec<(String, mpsc::Sender<String>)> {
        lock(&self.cmds).drain(..).collect()
    }
}

/// How long a finger the browser holds down may go without a word before it is taken as lost.
const STALE: Duration = Duration::from_secs(10);

/// The browser's finger steps for the loop, and its fingers that are down with when each was last heard of and where.
#[derive(Debug, Default)]
struct Fingers {
    steps: Vec<Touch>,
    down: Vec<(u32, Instant, i32, i32)>,
}

impl Fingers {
    fn push(&mut self, t: Touch, now: Instant) {
        match t.phase {
            Phase::Down => {
                self.down.retain(|f| f.0 != t.id);
                self.down.push((t.id, now, t.x, t.y));
            }
            Phase::Move => {
                if let Some(f) = self.down.iter_mut().find(|f| f.0 == t.id) {
                    *f = (t.id, now, t.x, t.y);
                }
            }
            Phase::Up | Phase::Cancel => self.down.retain(|f| f.0 != t.id),
        }
        self.steps.push(t);
    }

    /// Cancels the fingers down and silent since `before`; all of them with `None`.
    fn cancel(&mut self, before: Option<Instant>) {
        let (gone, kept): (Vec<_>, Vec<_>) = self.down.drain(..).partition(|f| before.is_none_or(|b| f.1 < b));
        self.down = kept;
        for (id, _, x, y) in gone {
            self.steps.push(Touch::new(id, Phase::Cancel, x, y));
        }
    }
}

/// The page's finger steps: a line each, `STEP FINGER X Y` (down, move, up or cancel; 0 the mouse, 1 to 9 the
/// touches), as the browser's fingers. Lines it cannot read are left out.
fn parse_touches(body: &str) -> Vec<Touch> {
    body.lines()
        .filter_map(|line| {
            let w: Vec<&str> = line.split_whitespace().collect();
            let [step, id, x, y] = w[..] else { return None };
            let phase = match step {
                "down" => Phase::Down,
                "move" => Phase::Move,
                "up" => Phase::Up,
                "cancel" => Phase::Cancel,
                _ => return None,
            };
            let id: u32 = id.parse().ok().filter(|i| *i < 10)?;
            Some(Touch::new(REMOTE + id, phase, x.parse().ok()?, y.parse().ok()?))
        })
        .collect()
}

/// Binds `addr` and serves in background threads; `shared` connects them to the meter loop.
pub(super) fn start_server(addr: &str, shared: Arc<Shared>) -> Result<(), String> {
    let listener = TcpListener::bind(addr).map_err(|e| format!("{addr}: {e}"))?;
    let encoder = Arc::clone(&shared);
    thread::spawn(move || encoder.encode_forever());
    thread::spawn(move || {
        for stream in listener.incoming() {
            match stream {
                Ok(s) => {
                    let shared = Arc::clone(&shared);
                    thread::spawn(move || {
                        let _ = handle(shared, s);
                    });
                }
                Err(e) => warn!("serve: accept failed: {e}"),
            }
        }
    });
    Ok(())
}

/// Serves the meter on `addr` (default 127.0.0.1:8080) until killed. Like `--live`: the simulated front end (or the
/// hardware one with `--device`) measures for real, the clock runs, the trend fills; only the glass is the browser.
pub(super) fn serve(addr: Option<&str>, hw: HwOpts) {
    let addr = addr.unwrap_or("127.0.0.1:8080");
    let (hw_scpi, hw_vxi11) = (hw.scpi.clone(), hw.vxi11.clone());
    let shared = Arc::new(Shared::new());
    shared.set_control(true);
    if let Err(e) = start_server(addr, Arc::clone(&shared)) {
        error!("--serve {e}");
        std::process::exit(2);
    }
    info!("the meter in the browser at http://{addr}/");

    let mut app = make_app(hw, None, crate::app::Clock::System);
    app.timesync = Some(crate::timesync::TimeSync::start());
    app.timebase = Some(crate::timebase::Timebase::start(&crate::app::App::default_state_path(), &app.cal.in_force));
    let mut view = make_view(&mut app, false);
    // SCPI too, on this machine unless the command line says otherwise
    let mut scpi =
        crate::scpi::Scpi::new(crate::scpi::config(hw_scpi.as_deref(), hw_vxi11.as_deref(), false), &app, None);
    loop {
        app.measure();
        shared.set_export(app.meter.memory(), app.meter.now_ns(), app.utc_offset_min);
        let fingers = shared.drain_touches();
        if !fingers.is_empty() {
            view.touches(&mut app, &fingers);
        }
        for (line, reply) in shared.drain_cmds() {
            let answer = match script::line(&mut app, &mut view, &line) {
                Ok(()) => String::new(),
                Err(e) => e,
            };
            let _ = reply.send(answer);
        }
        scpi.turn(&mut app, Some((view.frame_words(), W as usize)));
        if app.frames % 20 == 1 {
            shared.set_lxi(app.lxi_identification());
            shared.set_stick(app.files_root());
        }
        let (rects, frame) = view.frame(&app);
        shared.drawn(&rects, frame, W as usize);
        if shared.wants_whole() {
            shared.whole(view.frame_words(), W as usize);
        }
        if app.take_shot() {
            app.save_shot(view.frame_words().to_vec(), W as usize);
        }
        app.remote_access.viewers = shared.viewers();
        app.remote_access.controller = shared.controller();
        // a list still gliding after a flick moves on faster
        thread::sleep(Duration::from_millis(if view.animating() { 20 } else { 50 }));
    }
}

/// One HTTP request. GET / the page, GET /frame?since=N the screen after frame N, POST /touch the fingers' steps (a
/// line each, `parse_touches`) in panel coordinates, POST /cmd one script line (the answer is its error, if any), POST
/// /update?name=FILE an update file - the meter then asks "Install this update?" on its screen, like for a file picked
/// on a stick -, GET /trend.csv the trend's readings. What uses the meter needs control on, and its own page.
fn handle(shared: Arc<Shared>, mut s: TcpStream) -> std::io::Result<()> {
    // A browser's frame polls come one after another on one connection (keep-alive), not a connection and a thread on
    // the meter for every frame; any other request is answered and the connection closed.
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    let peer = s.peer_addr().ok().map(|a| a.ip());
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let head_end = loop {
            let n = s.read(&mut tmp)?;
            if n == 0 {
                return Ok(());
            }
            buf.extend_from_slice(&tmp[..n]);
            match find(&buf, b"\r\n\r\n") {
                Some(i) => break i + 4,
                None if buf.len() > 65536 => {
                    return respond(&mut s, "431 Request Header Fields Too Large", "text/plain", b"")
                }
                None => {}
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let mut words = head.split_whitespace();
        let method = words.next().unwrap_or("").to_string();
        let target = words.next().unwrap_or("/").to_string();
        let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
        let control = shared.control.load(Ordering::Relaxed);
        // the screen is anyone's on the network; using the meter from the browser is the meter's choice
        if !control && (matches!(path, "/touch" | "/cmd" | "/update" | "/files.json") || path.starts_with("/files/")) {
            return respond(
                &mut s,
                "403 Forbidden",
                "text/plain",
                b"remote control is off: turn it on on the meter (the curtain, or Settings > Network)",
            );
        }
        // what uses the meter comes from its own page, not from a page elsewhere that a browser on the network was
        // made to send it (cross-site request forgery)
        if matches!(path, "/touch" | "/cmd" | "/update") && !same_origin(&head) {
            return respond(&mut s, "403 Forbidden", "text/plain", b"a request from another site's page is refused");
        }
        // who watches, and who has the controls (the curtain says)
        if let Some(who) = peer {
            let mut peers = lock(&shared.peers);
            match path {
                "/frame" => peers.watched(who, Instant::now()),
                "/touch" | "/cmd" | "/update" => peers.used = Some((who, Instant::now())),
                _ => {}
            }
        }
        // the page shows its controls (and takes the mouse as the touch screen) only while control is on
        let mode = format!("X-Remote-Control: {}\r\n", if control { "on" } else { "off" });
        let answer = match (method.as_str(), path) {
            ("GET", "/") | ("GET", "/index.html") => {
                respond(&mut s, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes())
            }
            ("GET", "/frame") => {
                let since = query_map(query).get("since").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                match shared.since(since) {
                    // nothing newer than the browser's frame for a while: it asks again
                    None => write!(s, "HTTP/1.1 304 Not Modified\r\n{mode}Connection: keep-alive\r\n\r\n")?,
                    Some(answer) => {
                        let bytes = answer.bytes();
                        write!(
                            s,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Encoding: deflate\r\nContent-Length: {}\r\n{mode}Cache-Control: no-store\r\nConnection: keep-alive\r\n\r\n",
                            bytes.len()
                        )?;
                        s.write_all(&bytes)?;
                    }
                }
                // the next poll comes on this connection
                buf.drain(..head_end);
                continue;
            }
            ("POST", "/touch") => {
                if content_length(&head) > SMALL_BODY {
                    return respond(&mut s, "413 Payload Too Large", "text/plain", b"too large");
                }
                let body = read_body(&mut s, &head, &buf[head_end..])?;
                let now = Instant::now();
                let mut f = lock(&shared.touches);
                for t in parse_touches(&String::from_utf8_lossy(&body)) {
                    f.push(t, now);
                }
                drop(f);
                respond(&mut s, "200 OK", "text/plain", b"ok")
            }
            ("POST", "/cmd") => {
                if content_length(&head) > SMALL_BODY {
                    return respond(&mut s, "413 Payload Too Large", "text/plain", b"too large");
                }
                let body = read_body(&mut s, &head, &buf[head_end..])?;
                let line = String::from_utf8_lossy(&body).trim().to_string();
                let (tx, rx) = mpsc::channel();
                lock(&shared.cmds).push((line, tx));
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
                lock(&shared.cmds).push((format!("install {}", path.display()), tx));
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
            // the meter's identity for LXI discovery tools: maker, model, serial, firmware, its addresses
            ("GET", "/lxi/identification") => {
                let xml = lock(&shared.lxi).clone();
                if xml.is_empty() {
                    respond(&mut s, "503 Service Unavailable", "text/plain", b"not ready")
                } else {
                    respond(&mut s, "200 OK", "text/xml; charset=utf-8", xml.as_bytes())
                }
            }
            ("GET", "/trend.csv") => {
                // the readings are open to anyone who sees the screen; streamed, a long trend never sits in memory
                // twice
                let export = lock(&shared.export).clone();
                let Some((memory, stamps)) = export else {
                    return respond(&mut s, "503 Service Unavailable", "text/plain", b"no readings yet");
                };
                let name = format!(
                    "opendm858-trend-{}.csv",
                    csv::timestamp_at(unix_ns(), stamps.offset_min)[..19].replace(':', "-")
                );
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/csv; charset=utf-8\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
                )?;
                let mut out = std::io::BufWriter::with_capacity(64 * 1024, &mut s);
                csv::write(&mut out, &memory, stamps)?;
                out.flush()
            }
            // the USB stick's folders, a folder at a time, and its files to download (streamed: a file of gigabytes
            // never sits in memory)
            ("GET", "/files.json") => {
                let Some(root) = lock(&shared.stick).clone() else {
                    return respond(&mut s, "404 Not Found", "text/plain", b"no USB stick");
                };
                let dir = query.split('&').find_map(|kv| kv.strip_prefix("dir=")).unwrap_or("");
                match pct_decode(dir).and_then(|d| stick_path(&root, &d)) {
                    Some(at) if at.is_dir() => {
                        respond(&mut s, "200 OK", "application/json", files_json(&root, &at).as_bytes())
                    }
                    _ => respond(&mut s, "404 Not Found", "text/plain", b"no such folder"),
                }
            }
            ("GET", p) if p.starts_with("/files/") => {
                let Some(root) = lock(&shared.stick).clone() else {
                    return respond(&mut s, "404 Not Found", "text/plain", b"no USB stick");
                };
                let Some(at) =
                    pct_decode(&p["/files/".len()..]).and_then(|r| stick_path(&root, &r)).filter(|a| a.is_file())
                else {
                    return respond(&mut s, "404 Not Found", "text/plain", b"no such file");
                };
                let mut file = std::fs::File::open(&at)?;
                let len = file.metadata()?.len();
                let name = at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {len}\r\nContent-Disposition: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                    attachment(&name)
                )?;
                std::io::copy(&mut file, &mut s).map(|_| ())
            }
            _ => respond(&mut s, "404 Not Found", "text/plain", b"not found"),
        };
        return answer;
    }
}

/// `%41` and the like as their bytes; none for a `%` without two hex digits or bytes that are no UTF-8.
fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// A path under the stick's root, `a/b/c.csv` as the page names it: none for `.`, `..` or a back slash in it, nor for
/// one that leads out of the root by a link.
fn stick_path(root: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
    let mut p = root.to_path_buf();
    for part in rel.split('/').filter(|c| !c.is_empty()) {
        if part == "." || part == ".." || part.contains('\\') || part.contains('\0') {
            return None;
        }
        p.push(part);
    }
    let (root, p) = (root.canonicalize().ok()?, p.canonicalize().ok()?);
    p.starts_with(&root).then_some(p)
}

/// A string as JSON writes it.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A folder of the stick as the page lists it: where it is from the root, and its entries - folders first, then
/// files, each newest first - with their sizes and times.
fn files_json(root: &std::path::Path, dir: &std::path::Path) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let rel = dir.strip_prefix(&root).map(|r| r.to_string_lossy().into_owned()).unwrap_or_default();
    use crate::app::stick_files::{Sort, SortBy};
    let (list, total) = crate::app::stick_files::list(dir, Sort { by: SortBy::Time, desc: true }).unwrap_or_default();
    let entries: Vec<String> = list
        .iter()
        .map(|e| {
            let t = e.modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            format!(
                "{{\"name\":{},\"dir\":{},\"size\":{},\"modified\":{t},\"count\":{}}}",
                json_str(&e.name),
                e.dir,
                e.size,
                e.count
            )
        })
        .collect();
    format!("{{\"dir\":{},\"total\":{total},\"entries\":[{}]}}", json_str(&rel), entries.join(","))
}

/// The Content-Disposition of a download: its name as ASCII, and as UTF-8 for a browser that reads that.
fn attachment(name: &str) -> String {
    let ascii: String =
        name.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' }).collect();
    let utf8: String = name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{utf8}")
}

/// The system clock now, in Unix nanoseconds.
fn unix_ns() -> i128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128)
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
/// A header's value (names are case-insensitive), the first of that name.
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (n, v) = l.split_once(':')?;
        n.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// Whether a request was sent from the meter's own page: a browser names the page's origin in `Origin` on every
/// POST, and a page elsewhere names its own - not the host the request went to. A request without one is no
/// browser's (curl, a script) and comes from whoever runs it. ("null", sent from a sandbox or a file, matches no host.)
fn same_origin(head: &str) -> bool {
    let Some(origin) = header(head, "origin") else { return true };
    let host = header(head, "host").unwrap_or("");
    origin.split_once("://").is_some_and(|(_, at)| !host.is_empty() && at.eq_ignore_ascii_case(host))
}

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

/// `x=1&y=2`, each value percent-decoded (an update's name can carry `%20`); one that does not decode as it came.
fn query_map(query: &str) -> std::collections::HashMap<String, String> {
    query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_string(), pct_decode(v).unwrap_or_else(|| v.to_string())))
        .collect()
}

/// The page. The screen is a canvas fed with the changed rectangles; while the meter allows control, the mouse and
/// the fingers are the touch screen in panel coordinates and the command box runs script lines, and otherwise the
/// page only shows the screen.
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
         touch-action: none; user-select: none; -webkit-user-drag: none; cursor: default; }
  .row { display: flex; gap: 8px; margin-top: 10px; flex-wrap: wrap; align-items: center; }
  button, input { background: #1c2128; color: #d7dde4; border: 1px solid #2a313b; border-radius: 6px;
                  padding: 8px 12px; font-size: 14px; }
  button { cursor: pointer; } button:hover { background: #262c35; }
  input { flex: 1; min-width: 260px; }
  #resp { font-size: 13px; color: #8fd18f; } #resp.err { color: #e88; }
  #st { color: #9ab; font-family: monospace; font-size: 12px; margin-top: 8px; }
  a.btn { background: #1c2128; color: #d7dde4; border: 1px solid #2a313b; border-radius: 6px; padding: 8px 12px;
          font-size: 14px; text-decoration: none; } a.btn:hover { background: #262c35; }
  #files { margin-top: 12px; } #files .fl { display: flex; gap: 12px; align-items: center; margin: 6px 0; }
  #files .where a { color: #9fc9f0; }
</style>
</head>
<body>
<h1>OpenDM858 - the meter's screen</h1>
<p class="sub" id="sub">View only: turn on <b>Remote control</b> on the meter (the curtain's tile, or Settings &gt;
Network) to use the mouse as its touch screen.</p>
<canvas id="scr" width="1024" height="600"></canvas>
<div id="st">connecting...</div>
<div class="row"><a class="btn" href="/trend.csv" download>Trend as CSV</a>
  <span class="sub">every reading the trend holds, with its time</span></div>
<div id="files"><span class="sub">USB stick: turn on <b>Remote control</b> on the meter to download its
  files.</span></div>
<div id="ctl" hidden>
<div class="row">
  <button data-cmd="input 1.2">input 1.2</button>
  <button data-cmd="input 0.05">input 0.05</button>
  <button data-cmd="input 0">input 0</button>
  <button data-cmd="key freq">FREQ</button>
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
</div>
<script>
const scr = document.getElementById('scr');
const ctx = scr.getContext('2d');
let img = null, seq = 0, control = false;
const sub = document.getElementById('sub');
const VIEW = sub.innerHTML;
const CONTROL = 'Click or tap the screen: the mouse is the touch screen, and on a touch screen two fingers pinch ' +
  'and pan the trend as on the meter. The command box runs script lines, e.g. <code>input 1.2</code>, ' +
  '<code>press DCV</code>, <code>key freq</code>, <code>theme candy</code>, <code>expect function DCV</code>.';
// the meter says with every frame whether it takes control from the browser (its Remote control switch)
function setControl(on) {
  if (on === control) return;
  control = on;
  document.getElementById('ctl').hidden = !on;
  files(on ? '' : null);
  sub.innerHTML = on ? CONTROL : VIEW;
  scr.style.cursor = on ? 'pointer' : 'default';
}
// a pixel 0x00RRGGBB as the canvas' bytes R, G, B, A (the little-endian word 0xAABBGGRR)
const rgba = v => 0xff000000 | (v & 0xff) << 16 | (v & 0xff00) | (v >> 16 & 0xff);
// The answer: width, height, the frame number (low, high), then rectangles `x y w h n` and n words of their pixels,
// row by row, run-length encoded: a word with the top bit set is a run (its count, then the pixel), one without
// starts a literal stretch (its count, then the pixels). Applied in order, they bring the screen to that frame.
function apply(a) {
  const w = a[0], h = a[1];
  if (!img || w !== scr.width || h !== scr.height) { scr.width = w; scr.height = h; img = ctx.createImageData(w, h); }
  const out = new Uint32Array(img.data.buffer);
  for (let i = 4; i < a.length;) {
    const x = a[i], y = a[i + 1], rw = a[i + 2], end = i + 5 + a[i + 4];
    i += 5;
    let o = y * w + x, col = 0;
    while (i < end) {
      const c = a[i++];
      if (c & 0x80000000) {
        const v = rgba(a[i++]);
        for (let k = c & 0x7fffffff; k > 0;) {
          const take = Math.min(k, rw - col);
          out.fill(v, o, o + take);
          o += take; col += take; k -= take;
          if (col === rw) { col = 0; o += w - rw; }
        }
      } else {
        for (const e = i + c; i < e;) {
          out[o++] = rgba(a[i++]);
          if (++col === rw) { col = 0; o += w - rw; }
        }
      }
    }
  }
  ctx.putImageData(img, 0, 0);
  return a[2] + a[3] * 4294967296;
}
// The status line, over the last second: the page's repaints (one an answer), the meter's frames an answer could not
// show one by one (it was behind and got several at once, or the whole screen), the data, the decoding.
const st = document.getElementById('st');
let stT = performance.now(), stMerged = 0, stBytes = 0, stAnswers = 0, stDecode = 0;
function stats() {
  const now = performance.now();
  if (now - stT < 1000) return;
  const s = (now - stT) / 1000, n = Math.max(stAnswers, 1);
  st.textContent = scr.width + 'x' + scr.height + '  ' + (stAnswers / s).toFixed(1) + ' fps' +
    (stMerged ? ' (' + stMerged + ' frames merged)' : '') + '  ' + (stBytes / n / 1024).toFixed(0) +
    ' KB a frame (' + (stBytes / s / 1048576).toFixed(2) + ' MB/s)  decode ' + (stDecode / n).toFixed(1) + ' ms  ' +
    (control ? 'remote control on' : 'view only') + '  ' + new Date().toLocaleTimeString();
  stT = now; stMerged = stBytes = stAnswers = stDecode = 0;
}
// The server answers as soon as a frame newer than ours is drawn (or after a while with 304: nothing new), with only
// what changed since ours - or the whole screen when we are new or too far behind.
async function tick() {
  try {
    const r = await fetch('/frame?since=' + seq);
    setControl(r.headers.get('X-Remote-Control') === 'on');
    if (r.status === 200) {
      const b = await r.arrayBuffer();
      const t = performance.now(), had = seq;
      seq = apply(new Uint32Array(b));
      stDecode += performance.now() - t;
      stAnswers++;
      // what crossed the network: the answers come deflated (the browser inflates them before we see them)
      stBytes += Number(r.headers.get('Content-Length')) || b.byteLength;
      if (had && seq - had > 1) stMerged += seq - had - 1;
    }
    stats();
    setTimeout(tick, 0);
  } catch (e) {
    st.textContent = 'no connection: ' + e;
    setTimeout(tick, 500);
  }
}
tick();
function at(e) {
  const r = scr.getBoundingClientRect();
  return [Math.round((e.clientX - r.left) * 1024 / r.width), Math.round((e.clientY - r.top) * 600 / r.height)];
}
// The fingers: the mouse is finger 0, each touch the lowest free one of 1 to 9. Their steps go out in order, one
// request at a time; what comes while one is on its way goes with the next, a finger's moves as its last place.
const touches = new Map(), where = new Map();
let queue = [], sending = false, mouse = false;
function step(kind, id, x, y) {
  if (!control) return;
  where.set(id, [x, y]);
  const last = queue.findLast(s => s.id === id);
  if (kind === 'move' && last && last.kind === 'move') { last.x = x; last.y = y; } else queue.push({ kind, id, x, y });
  send();
}
async function send() {
  if (sending || !queue.length) return;
  sending = true;
  const body = queue.map(s => s.kind + ' ' + s.id + ' ' + s.x + ' ' + s.y).join('\n');
  queue = [];
  try { await fetch('/touch', { method: 'POST', body }); } catch (e) {}
  sending = false;
  send();
}
function finger(kind, id, e) { const [x, y] = at(e); step(kind, id, x, y); }
scr.addEventListener('mousedown', e => { mouse = true; finger('down', 0, e); e.preventDefault(); });
window.addEventListener('mousemove', e => { if (mouse) finger('move', 0, e); });
window.addEventListener('mouseup', e => { if (mouse) { mouse = false; finger('up', 0, e); } });
scr.addEventListener('touchstart', e => {
  for (const t of e.changedTouches) {
    const used = new Set(touches.values());
    let id = 1;
    while (used.has(id)) id++;
    if (id > 9) continue;
    touches.set(t.identifier, id);
    finger('down', id, t);
  }
  e.preventDefault();
}, { passive: false });
scr.addEventListener('touchmove', e => {
  for (const t of e.changedTouches) if (touches.has(t.identifier)) finger('move', touches.get(t.identifier), t);
  e.preventDefault();
}, { passive: false });
function lift(kind) {
  return e => {
    for (const t of e.changedTouches) {
      if (!touches.has(t.identifier)) continue;
      finger(kind, touches.get(t.identifier), t);
      touches.delete(t.identifier);
    }
    e.preventDefault();
  };
}
scr.addEventListener('touchend', lift('up'), { passive: false });
scr.addEventListener('touchcancel', lift('cancel'), { passive: false });
// the page hidden or left with fingers down: they are cancelled where they were, none stays down on the meter
function cancelAll() {
  const ids = [...touches.values()].concat(mouse ? [0] : []);
  touches.clear();
  mouse = false;
  for (const id of ids) { const [x, y] = where.get(id) || [0, 0]; step('cancel', id, x, y); }
}
window.addEventListener('blur', cancelAll);
window.addEventListener('pagehide', cancelAll);
document.addEventListener('visibilitychange', () => { if (document.hidden) cancelAll(); });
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
// The USB stick's files, a folder at a time, while the meter takes control from the browser: a folder opens, a
// file downloads. `dir` is its path from the stick's root; null: control is off.
const box = document.getElementById('files');
const OFF = box.innerHTML;
const esc = t => t.replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
// as the meter writes sizes (app::bytes_text): SI, one decimal under 100 of the unit, none from 100, no trailing .0
const sizeText = b => {
  if (b < 1e3) return b + (b === 1 ? ' byte' : ' bytes');
  let v = b / 1e3, u = 'kB';
  for (const next of ['MB', 'GB', 'TB']) { if (Math.round(v * 10) < 9995) break; v /= 1e3; u = next; }
  return (v >= 99.95 || Math.round(v * 10) % 10 === 0 ? v.toFixed(0) : v.toFixed(1)) + ' ' + u;
};
async function files(dir) {
  if (dir === null) { box.innerHTML = OFF; return; }
  const r = await fetch('/files.json?dir=' + encodeURIComponent(dir)).catch(() => null);
  if (!r || !r.ok) { box.innerHTML = '<span class="sub">USB stick: ' + (r ? esc(await r.text()) : 'not reachable') + '</span>'; return; }
  const f = await r.json();
  const parts = f.dir ? f.dir.split('/') : [];
  const items = n => n + (n === 1 ? ' item' : ' items');
  let html = '<div class="sub where">USB stick' + parts.map((p, i) =>
    ' / <a href="." data-dir="' + esc(parts.slice(0, i + 1).join('/')) + '">' + esc(p) + '</a>').join('') +
    (parts.length ? ' &middot; <a href="." data-dir="' + esc(parts.slice(0, -1).join('/')) + '">up</a>' : '') + '</div>';
  for (const e of f.entries) {
    const path = (f.dir ? f.dir + '/' : '') + e.name;
    const when = e.modified ? new Date(e.modified * 1000).toLocaleString() : '';
    html += '<div class="fl">' + (e.dir
      ? '<a class="btn" href="." data-dir="' + esc(path) + '">' + esc(e.name) + '/</a><span class="sub">' + items(e.count) + '</span>'
      : '<a class="btn" href="/files/' + path.split('/').map(encodeURIComponent).join('/') + '" download>' + esc(e.name) +
        '</a><span class="sub">' + sizeText(e.size) + (when ? ', ' + esc(when) : '') + '</span>') + '</div>';
  }
  if (!f.entries.length) html += '<div class="sub">Nothing in this folder.</div>';
  if (f.total > f.entries.length) html += '<div class="sub">and ' + (f.total - f.entries.length) + ' more</div>';
  box.innerHTML = html;
}
box.addEventListener('click', e => {
  const a = e.target.closest('a[data-dir]');
  if (a) { e.preventDefault(); files(a.dataset.dir); }
});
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

#[cfg(test)]
mod tests {

    #[test]
    fn only_the_meters_own_page_and_no_browser_may_use_it() {
        let req = |extra: &str| format!("POST /touch HTTP/1.1\r\nHost: 192.0.2.10\r\n{extra}Content-Length: 0\r\n\r\n");
        assert!(same_origin(&req("")), "curl, a script: no browser");
        assert!(same_origin(&req("Origin: http://192.0.2.10\r\n")), "the meter's own page");
        assert!(same_origin(&req("origin: HTTP://192.0.2.10\r\n")), "names and schemes in any case");
        assert!(!same_origin(&req("Origin: http://evil.example\r\n")), "a page elsewhere");
        assert!(!same_origin(&req("Origin: null\r\n")), "a sandbox or a file");
        assert!(!same_origin(&req("Origin: http://192.0.2.10:8080\r\n")), "another port is another origin");
        let on_8080 = "POST /cmd HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nOrigin: http://127.0.0.1:8080\r\n\r\n";
        assert!(same_origin(on_8080), "the page served on a PC's port");
    }
    /// The stick's files over the network stay under its root: `..`, a back slash, a link out are refused; names
    /// come back as they are, percent-encoded or not.
    #[test]
    fn a_download_stays_on_the_stick() {
        let root = std::env::temp_dir().join(format!("opendm858-web-stick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("Open DM/logs")).unwrap();
        std::fs::write(root.join("Open DM/logs/a b.csv"), b"x").unwrap();
        assert_eq!(super::pct_decode("Open%20DM/logs/a%20b.csv").as_deref(), Some("Open DM/logs/a b.csv"));
        assert_eq!(super::pct_decode("100%"), None, "a % without its digits");
        let at = super::stick_path(&root, "Open DM/logs/a b.csv").unwrap();
        assert!(at.is_file());
        for bad in ["../etc/passwd", "Open DM/../../etc", "a\\b", "."] {
            assert_eq!(super::stick_path(&root, bad), None, "{bad}");
        }
        std::os::unix::fs::symlink("/etc", root.join("out")).unwrap();
        assert_eq!(super::stick_path(&root, "out/passwd"), None, "a link that leads out");
        let json = super::files_json(&root, &root.join("Open DM"));
        assert!(json.starts_with("{\"dir\":\"Open DM\",\"total\":1,"), "{json}");
        assert!(json.contains("\"name\":\"logs\",\"dir\":true"), "{json}");
        assert_eq!(super::json_str("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
        assert_eq!(
            super::attachment("Löwe \"1\".csv"),
            "attachment; filename=\"L_we _1_.csv\"; filename*=UTF-8''L%C3%B6we%20%221%22.csv"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    use super::*;

    #[test]
    fn the_page_sends_its_fingers_as_lines() {
        let got = parse_touches("down 1 512 300\nmove 1 520 301\nbogus\ndown 12 1 1\nup 0 3 4\ncancel 2 5 6 7\n");
        assert_eq!(
            got,
            [
                Touch::new(REMOTE + 1, Phase::Down, 512, 300),
                Touch::new(REMOTE + 1, Phase::Move, 520, 301),
                Touch::new(REMOTE, Phase::Up, 3, 4),
            ],
            "unreadable lines and fingers past 9 are left out"
        );
    }

    #[test]
    fn the_browsers_are_counted_by_address_and_the_one_that_acts_has_the_controls() {
        let (a, b): (IpAddr, IpAddr) = ("192.0.2.50".parse().unwrap(), "192.0.2.51".parse().unwrap());
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_millis(s * 100);
        let mut p = Peers::default();
        assert_eq!((p.viewers(t0), p.controller(t0)), (0, None));
        // two tabs of one address are one viewer; another address is another
        p.watched(a, at(0));
        p.watched(a, at(1));
        p.watched(b, at(2));
        assert_eq!(p.viewers(at(3)), 2);
        // one stops asking: gone three seconds after its last
        p.watched(b, at(20));
        assert_eq!(p.viewers(at(32)), 1);
        assert_eq!(p.viewers(at(51)), 0);
        assert!(p.watching.len() <= 2, "forgotten, not kept");
        // the one that touched last has the controls, for ten seconds
        p.used = Some((a, at(60)));
        assert_eq!(p.controller(at(61)), Some(a));
        p.used = Some((b, at(70)));
        assert_eq!(p.controller(at(100)), Some(b));
        assert_eq!(p.controller(at(171)), None);
        // the server names it only while control is allowed
        let shared = Shared::new();
        shared.peers.lock().unwrap().used = Some((a, Instant::now()));
        assert_eq!(shared.controller(), None, "control is off");
        shared.set_control(true);
        assert_eq!(shared.controller(), Some("192.0.2.50".into()));
        assert_eq!(shared.viewers(), 0);
    }

    #[test]
    fn a_finger_the_page_lost_or_left_down_is_cancelled() {
        let shared = Shared::new();
        shared.set_control(true);
        let t0 = Instant::now();
        {
            let mut f = shared.touches.lock().unwrap();
            f.push(Touch::new(REMOTE + 1, Phase::Down, 10, 20), t0);
            f.push(Touch::new(REMOTE + 2, Phase::Down, 30, 40), t0);
            f.push(Touch::new(REMOTE + 2, Phase::Up, 30, 40), t0);
        }
        assert_eq!(shared.drain_touches().len(), 3);
        // silent for longer than STALE: cancelled where it was last heard of
        shared.touches.lock().unwrap().cancel(Some(t0 + Duration::from_millis(1)));
        assert_eq!(shared.drain_touches(), [Touch::new(REMOTE + 1, Phase::Cancel, 10, 20)]);
        // control off: every finger down is cancelled, once
        shared.touches.lock().unwrap().push(Touch::new(REMOTE + 3, Phase::Down, 50, 60), Instant::now());
        shared.drain_touches();
        shared.set_control(false);
        shared.set_control(false);
        assert_eq!(shared.drain_touches(), [Touch::new(REMOTE + 3, Phase::Cancel, 50, 60)]);
    }

    /// The page's decoding, in Rust: applies an answer to `screen` and returns its frame number.
    fn apply(a: &[u32], screen: &mut [u32]) -> u64 {
        let w = a[0] as usize;
        let mut i = 4;
        while i < a.len() {
            let (x, y, rw) = (a[i] as usize, a[i + 1] as usize, a[i + 2] as usize);
            let end = i + 5 + a[i + 4] as usize;
            i += 5;
            let (mut o, mut col) = (y * w + x, 0);
            let mut put = |v: u32, o: &mut usize, col: &mut usize| {
                screen[*o] = v;
                *o += 1;
                *col += 1;
                if *col == rw {
                    *col = 0;
                    *o += w - rw;
                }
            };
            while i < end {
                let c = a[i];
                i += 1;
                if c & 0x8000_0000 != 0 {
                    let v = a[i];
                    i += 1;
                    for _ in 0..c & 0x7fff_ffff {
                        put(v, &mut o, &mut col);
                    }
                } else {
                    for _ in 0..c {
                        put(a[i], &mut o, &mut col);
                        i += 1;
                    }
                }
            }
        }
        a[2] as u64 | (a[3] as u64) << 32
    }

    /// An answer as the browser sees it: inflated, as words.
    fn words(a: &Answer) -> Vec<u32> {
        let bytes = miniz_oxide::inflate::decompress_to_vec_zlib(&a.bytes()).expect("a zlib stream");
        bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
    }

    fn noisy_frame(seed: u32) -> Vec<u32> {
        // flat areas, short runs and single pixels, like a screen
        (0..(W * H) as u32)
            .map(|i| if i % 97 < 60 { 0x10_2030 } else { (i.wrapping_mul(2654435761) ^ seed) % 5 })
            .collect()
    }

    #[test]
    fn a_rectangle_comes_back_as_it_was() {
        let w = W as usize;
        let frame = noisy_frame(7);
        let mut enc = vec![W as u32, H as u32, 9, 0];
        encode_rect(&frame, w, &Rect::new(-5, 3, 300, 40), &mut enc);
        encode_rect(&frame, w, &Rect::new(1000, 590, 50, 50), &mut enc);
        let mut screen = vec![u32::MAX; frame.len()];
        assert_eq!(apply(&enc, &mut screen), 9);
        for y in 0..H as usize {
            for x in 0..w {
                let inside = (x < 295 && (3..43).contains(&y)) || (x >= 1000 && y >= 590);
                assert_eq!(
                    screen[y * w + x],
                    if inside { frame[y * w + x] & 0xff_ffff } else { u32::MAX },
                    "({x},{y})"
                );
            }
        }
    }

    #[test]
    fn a_new_browser_gets_the_whole_screen_and_then_only_the_changes() {
        let w = W as usize;
        let sh = Shared::new();
        let mut frame = noisy_frame(1);
        sh.drawn(&[Rect::new(0, 0, W, H)], &frame, w);
        sh.whole(&frame, w);
        sh.work();
        let mut screen = vec![0u32; frame.len()];
        let seq = apply(&words(&sh.since(0).expect("the whole screen")), &mut screen);
        assert_eq!(seq, 1);
        assert_eq!(screen, frame);

        // the browser watches now: two frames with changes, and it catches up on both at once
        for (k, r) in [Rect::new(10, 10, 100, 20), Rect::new(500, 300, 7, 200)].iter().enumerate() {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    frame[y as usize * w + x as usize] = 0x00ab_cd00 + k as u32;
                }
            }
            sh.drawn(&[*r], &frame, w);
        }
        sh.work();
        let answer = words(&sh.since(1).expect("the changes"));
        assert!(answer.len() < 2000, "only the changes are sent, not the screen ({} words)", answer.len());
        assert_eq!(apply(&answer, &mut screen), 3);
        assert_eq!(screen, frame);
    }

    #[test]
    fn a_browser_far_behind_gets_the_whole_screen_not_megabytes_of_changes() {
        let w = W as usize;
        let sh = Shared::new();
        let mut frame = noisy_frame(5);
        sh.drawn(&[Rect::new(0, 0, W, H)], &frame, w);
        sh.whole(&frame, w);
        sh.work();
        let mut screen = vec![0u32; frame.len()];
        let first = apply(&words(&sh.since(0).unwrap()), &mut screen);
        // many frames that change most of the screen: their changes add up to far more than a screen
        for k in 0..12u32 {
            frame = noisy_frame(100 + k);
            sh.drawn(&[Rect::new(0, 0, W, H)], &frame, w);
            sh.work();
        }
        sh.whole(&frame, w);
        sh.work();
        let answer = sh.since(first).unwrap();
        assert!(matches!(answer, Answer::One(_)), "the whole screen, as one answer");
        assert_eq!(apply(&words(&answer), &mut screen), first + 12);
        assert_eq!(screen, frame);
    }

    #[test]
    fn a_browser_a_few_frames_behind_gets_the_changes_however_large() {
        let w = W as usize;
        let sh = Shared::new();
        let mut frame = noisy_frame(9);
        sh.drawn(&[Rect::new(0, 0, W, H)], &frame, w);
        sh.whole(&frame, w);
        sh.work();
        let mut screen = vec![0u32; frame.len()];
        let first = apply(&words(&sh.since(0).unwrap()), &mut screen);
        // four frames that each change a large, busy area: far more than a frame's worth, less than the screen
        let r = Rect::new(100, 100, 300, 200);
        for k in 0..4u32 {
            let next = noisy_frame(200 + k);
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    let i = y as usize * w + x as usize;
                    frame[i] = next[i];
                }
            }
            sh.drawn(&[r], &frame, w);
            sh.work();
        }
        let answer = sh.since(first).unwrap();
        assert!(matches!(answer, Answer::Many(..)), "the changes, not the whole screen");
        let words = words(&answer);
        assert!(words.len() > 1 << 16, "a large catch-up ({} words)", words.len());
        assert_eq!(apply(&words, &mut screen), first + 4);
        assert_eq!(screen, frame);
    }

    #[test]
    fn nobody_watching_keeps_nothing() {
        let w = W as usize;
        let sh = Shared::new();
        let frame = noisy_frame(3);
        for _ in 0..5 {
            sh.drawn(&[Rect::new(0, 0, 50, 50)], &frame, w);
        }
        sh.work();
        let f = sh.frames.lock().unwrap();
        assert_eq!((f.seq, f.recent.len(), f.words), (5, 0, 0));
    }
}
