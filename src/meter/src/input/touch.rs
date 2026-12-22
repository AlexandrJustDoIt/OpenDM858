// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The touch screen: fingers from the touchscreen's evdev device.
//!
//! The FT5422 reports multi-touch protocol B: `ABS_MT_SLOT` picks a slot, a slot's `ABS_MT_TRACKING_ID` is its finger
//! (-1 when it lifts) and its `ABS_MT_POSITION_X/Y` where; values stay until they change, and `SYN_REPORT` closes a
//! frame. The kernel's single-pointer emulation (`BTN_TOUCH`, `ABS_X/Y`) of such a device is ignored - it is what
//! merged two fingers into one jumping point. A frame's steps come out lifts first, then moves, then landings, so a
//! finger lifting and another landing in one frame read as such. `SYN_DROPPED` (the kernel's buffer overran) cancels
//! every finger; one still down is ignored until it lifts. A device without slots gives one finger from `BTN_TOUCH` and
//! `ABS_X/Y`. Fingers are numbered from `16 * device`; the remote page's are [`REMOTE`] + n.
//!
//! Each step carries its age when it was read: the device stamps its events (on the monotonic clock where it can), and
//! the steps a poll finds - a frame's drawing lets several gather - keep the time between them. Slint takes a flick's
//! speed from those times (`ui::SlintView::touches`); timed by their delivery, a burst read as a jump.
//!
//! `OPEN_DM_TOUCH_LOG=1` logs every step; `OPEN_DM_TOUCH_TRACE=path` appends them as `t_ms id phase x y` lines (a
//! trace the gesture tests can replay).

use std::io::Write;
use std::time::Duration;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0x00;
const SYN_DROPPED: u16 = 0x03;
const BTN_TOUCH: u16 = 0x14a;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;

/// The slots a multi-touch device may use (the FT5422's driver reads ten).
const SLOTS: usize = 10;
/// The first finger id of the remote page's fingers.
pub(crate) const REMOTE: u32 = 64;

/// What a finger did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Down,
    Move,
    Up,
    /// Lost: the device dropped events, or the remote page let go. Never a tap.
    Cancel,
}

impl Phase {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Down => "down",
            Self::Move => "move",
            Self::Up => "up",
            Self::Cancel => "cancel",
        }
    }
}

/// One step of one finger, at panel pixels; how long before it was read the finger was there, where the device says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Touch {
    pub id: u32,
    pub phase: Phase,
    pub x: i32,
    pub y: i32,
    pub age: Option<Duration>,
}

impl Touch {
    pub(crate) fn new(id: u32, phase: Phase, x: i32, y: i32) -> Self {
        Self { id, phase, x, y, age: None }
    }
}

/// A slot as the device left it, and as last reported.
#[derive(Clone, Copy, Debug)]
struct Slot {
    /// the finger's tracking id, -1 for none
    id: i32,
    x: i32,
    y: i32,
    /// the tracking id and position last reported, while it is down
    reported: Option<(i32, i32, i32)>,
}

impl Default for Slot {
    fn default() -> Self {
        Self { id: -1, x: 0, y: 0, reported: None }
    }
}

/// One device's events, turned into finger steps.
#[derive(Debug)]
struct Decoder {
    /// multi-touch protocol B; else one contact from BTN_TOUCH and ABS_X/Y
    mt: bool,
    /// the first finger id of this device
    base: u32,
    /// the slot the next ABS_MT_* values are for; `None` for one beyond [`SLOTS`]
    slot: Option<usize>,
    slots: [Slot; SLOTS],
    /// events dropped: ignore all until the next SYN_REPORT
    dropped: bool,
    /// the age of the event it takes next, which a SYN_REPORT gives its frame's steps
    age: Option<Duration>,
}

impl Decoder {
    fn new(mt: bool, base: u32, slot: i32) -> Self {
        let slot = usize::try_from(slot).ok().filter(|&s| s < SLOTS);
        Self { mt, base, slot: Some(slot.unwrap_or(0)), slots: [Slot::default(); SLOTS], dropped: false, age: None }
    }

    /// Takes one event; a SYN_REPORT appends the frame's steps to `out`.
    fn event(&mut self, ty: u16, code: u16, value: i32, out: &mut Vec<Touch>) {
        if ty == EV_SYN && code == SYN_DROPPED {
            for (i, s) in self.slots.iter_mut().enumerate() {
                if let Some((_, x, y)) = s.reported {
                    out.push(Touch::new(self.base + i as u32, Phase::Cancel, x, y));
                }
                // what the device holds now is unknown: a finger still down waits for its lift
                *s = Slot::default();
            }
            self.dropped = true;
            return;
        }
        if ty == EV_SYN && code == SYN_REPORT {
            if self.dropped {
                self.dropped = false;
            } else {
                let from = out.len();
                self.frame(out);
                for t in &mut out[from..] {
                    t.age = self.age;
                }
            }
            return;
        }
        if self.dropped {
            return;
        }
        let (w, h) = (crate::ui::layout::W, crate::ui::layout::H);
        if self.mt {
            if ty != EV_ABS {
                return;
            }
            if code == ABS_MT_SLOT {
                self.slot = usize::try_from(value).ok().filter(|&s| s < SLOTS);
                return;
            }
            let Some(s) = self.slot.map(|i| &mut self.slots[i]) else { return };
            match code {
                ABS_MT_TRACKING_ID => s.id = value.max(-1),
                ABS_MT_POSITION_X => s.x = value.clamp(0, w - 1),
                ABS_MT_POSITION_Y => s.y = value.clamp(0, h - 1),
                _ => {}
            }
        } else {
            let s = &mut self.slots[0];
            match (ty, code) {
                (EV_KEY, BTN_TOUCH) => s.id = if value != 0 { 0 } else { -1 },
                (EV_ABS, ABS_X) => s.x = value.clamp(0, w - 1),
                (EV_ABS, ABS_Y) => s.y = value.clamp(0, h - 1),
                _ => {}
            }
        }
    }

    /// A frame's steps: lifts, then moves, then landings.
    fn frame(&mut self, out: &mut Vec<Touch>) {
        let id = |i: usize| self.base + i as u32;
        for (i, s) in self.slots.iter().enumerate() {
            if let Some((rid, x, y)) = s.reported {
                if s.id != rid {
                    out.push(Touch::new(id(i), Phase::Up, x, y));
                }
            }
        }
        for (i, s) in self.slots.iter().enumerate() {
            if let Some((rid, x, y)) = s.reported {
                if s.id == rid && (s.x, s.y) != (x, y) {
                    out.push(Touch::new(id(i), Phase::Move, s.x, s.y));
                }
            }
        }
        for (i, s) in self.slots.iter().enumerate() {
            if s.id >= 0 && s.reported.is_none_or(|(rid, _, _)| rid != s.id) {
                out.push(Touch::new(id(i), Phase::Down, s.x, s.y));
            }
        }
        for s in &mut self.slots {
            s.reported = (s.id >= 0).then_some((s.id, s.x, s.y));
        }
    }
}

/// `_IOC(_IOC_READ, 'E', nr, size)`: the evdev read ioctls, the same on ARM and x86.
const fn eviocg(nr: u32, size: u32) -> u32 {
    (2 << 30) | (size << 16) | ((b'E' as u32) << 8) | nr
}

/// `_IOW('E', 0xa0, int)`: the clock a device stamps its events with.
const EVIOCSCLOCKID: u32 = (1 << 30) | (4 << 16) | ((b'E' as u32) << 8) | 0xa0;

/// Has the device stamp its events on the monotonic clock, which does not jump as the wall clock does; the clock it
/// stamps them on.
fn stamp_on_monotonic(fd: i32) -> libc::clockid_t {
    let clock: libc::c_int = libc::CLOCK_MONOTONIC;
    // SAFETY: EVIOCSCLOCKID reads one int through the pointer, which is valid for the call
    let r = unsafe { libc::ioctl(fd, EVIOCSCLOCKID as _, &clock as *const libc::c_int) };
    if r < 0 {
        libc::CLOCK_REALTIME
    } else {
        libc::CLOCK_MONOTONIC
    }
}

/// An event's stamp, from its first bytes: seconds and microseconds, a C `long` each (`struct input_event` on 32-bit
/// and 64-bit Linux alike); none where the device leaves it empty.
fn stamp(raw: &[u8]) -> Option<Duration> {
    let long = std::mem::size_of::<libc::c_ulong>();
    let at = |i: usize| -> u64 {
        match raw[i * long..(i + 1) * long] {
            [a, b, c, d] => u64::from(u32::from_ne_bytes([a, b, c, d])),
            ref b => u64::from_ne_bytes(b.try_into().unwrap_or([0; 8])),
        }
    };
    let (sec, usec) = (at(0), at(1).min(999_999));
    (sec > 0 || usec > 0).then(|| Duration::new(sec, usec as u32 * 1000))
}

/// What an input device is to us: `Some(true)` multi-touch, `Some(false)` one contact, `None` not a touch screen.
fn kind(fd: i32) -> Option<bool> {
    let mut abs = [0u8; 8];
    // SAFETY: EVIOCGBIT writes at most the length the request carries (abs.len()) into `abs`
    let r = unsafe { libc::ioctl(fd, eviocg(0x20 + EV_ABS as u32, abs.len() as u32) as _, abs.as_mut_ptr()) };
    if r < 0 {
        return None;
    }
    let has = |code: u16| abs[code as usize / 8] & (1 << (code % 8)) != 0;
    if has(ABS_MT_SLOT) {
        Some(true)
    } else if has(ABS_X) && has(ABS_Y) {
        Some(false)
    } else {
        None
    }
}

/// The slot a multi-touch device is at now (its ABS_MT_SLOT value).
fn current_slot(fd: i32) -> i32 {
    let mut info = [0i32; 6];
    // SAFETY: EVIOCGABS writes one struct input_absinfo, six ints (the 24 bytes the request carries), into `info`
    let r = unsafe { libc::ioctl(fd, eviocg(0x40 + ABS_MT_SLOT as u32, 24) as _, info.as_mut_ptr()) };
    if r < 0 { 0 } else { info[0] }
}

/// A device's name, for the log.
fn name(fd: i32) -> String {
    let mut buf = [0u8; 64];
    // SAFETY: EVIOCGNAME writes at most the length the request carries (buf.len()) into `buf`
    let r = unsafe { libc::ioctl(fd, eviocg(0x06, buf.len() as u32) as _, buf.as_mut_ptr()) };
    if r <= 0 {
        return String::new();
    }
    String::from_utf8_lossy(&buf[..r as usize]).trim_end_matches('\0').to_string()
}

pub(crate) struct TouchInput {
    fds: Vec<i32>,
    /// the clock each device stamps its events on
    clocks: Vec<libc::clockid_t>,
    bufs: Vec<Vec<u8>>,
    decoders: Vec<Decoder>,
    log: bool,
    trace: Option<std::fs::File>,
    start: std::time::Instant,
}

impl TouchInput {
    /// Opens the touch screens among the input devices (by their axes: the front panel's power key is not one).
    pub(crate) fn open() -> Self {
        let mut paths: Vec<_> = std::fs::read_dir("/dev/input")
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("event")))
            .collect();
        paths.sort();
        let (mut fds, mut clocks, mut decoders) = (Vec::new(), Vec::new(), Vec::new());
        for p in paths {
            let Ok(f) = std::fs::OpenOptions::new().read(true).open(&p) else { continue };
            use std::os::unix::io::{AsRawFd, IntoRawFd};
            // (a device that is no touch screen is closed as its file drops; a touch screen's stays open)
            let Some(mt) = kind(f.as_raw_fd()) else { continue };
            let fd = f.into_raw_fd();
            crate::sys::set_nonblocking(fd);
            let base = 16 * decoders.len() as u32;
            let slot = if mt { current_slot(fd) } else { 0 };
            info!(
                "touch input {} ({}, {})",
                p.display(),
                name(fd),
                if mt { "multi-touch" } else { "one contact" }
            );
            fds.push(fd);
            clocks.push(stamp_on_monotonic(fd));
            decoders.push(Decoder::new(mt, base, slot));
        }
        let trace = std::env::var_os("OPEN_DM_TOUCH_TRACE")
            .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        Self {
            bufs: vec![Vec::new(); fds.len()],
            fds,
            clocks,
            decoders,
            log: std::env::var_os("OPEN_DM_TOUCH_LOG").is_some(),
            trace,
            start: std::time::Instant::now(),
        }
    }

    /// Every finger step since the last call, in order.
    pub(crate) fn poll_touches(&mut self) -> Vec<Touch> {
        let mut out = Vec::new();
        for i in 0..self.fds.len() {
            let events = self.read_events(i);
            // (after the read: every event it found is older than now)
            let now = crate::sys::clock_now(self.clocks[i]);
            for (ev, at) in events {
                self.decoders[i].age = at.map(|at| now.saturating_sub(at));
                self.decoders[i].event(ev.type_, ev.code, ev.value, &mut out);
            }
        }
        if (self.log || self.trace.is_some()) && !out.is_empty() {
            let ms = self.start.elapsed().as_millis();
            for t in &out {
                let line = format!("{ms} {} {} {} {}", t.id, t.phase.word(), t.x, t.y);
                if self.log {
                    info!("touch {line}");
                }
                if let Some(f) = &mut self.trace {
                    let _ = writeln!(f, "{line}");
                }
            }
        }
        out
    }

    /// The whole evdev events waiting on device `i`, with their stamps.
    fn read_events(&mut self, i: usize) -> Vec<(libc::input_event, Option<Duration>)> {
        let evsz = std::mem::size_of::<libc::input_event>();
        let mut tmp = [0u8; 256 * 24];
        loop {
            let n = crate::sys::read_now(self.fds[i], &mut tmp);
            if n == 0 {
                break;
            }
            self.bufs[i].extend_from_slice(&tmp[..n]);
        }
        let mut out = Vec::new();
        while self.bufs[i].len() >= evsz {
            // SAFETY: the buffer holds a whole input_event's bytes (checked above), plain data read unaligned
            let ev = unsafe { std::ptr::read_unaligned(self.bufs[i].as_ptr() as *const libc::input_event) };
            out.push((ev, stamp(&self.bufs[i][..evsz])));
            self.bufs[i].drain(..evsz);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Feeds `events` (type, code, value) and returns the steps.
    fn feed(d: &mut Decoder, events: &[(u16, u16, i32)]) -> Vec<Touch> {
        let mut out = Vec::new();
        for &(t, c, v) in events {
            d.event(t, c, v, &mut out);
        }
        out
    }

    const SYN: (u16, u16, i32) = (EV_SYN, SYN_REPORT, 0);
    fn slot(s: i32) -> (u16, u16, i32) {
        (EV_ABS, ABS_MT_SLOT, s)
    }
    fn id(i: i32) -> (u16, u16, i32) {
        (EV_ABS, ABS_MT_TRACKING_ID, i)
    }
    fn x(v: i32) -> (u16, u16, i32) {
        (EV_ABS, ABS_MT_POSITION_X, v)
    }
    fn y(v: i32) -> (u16, u16, i32) {
        (EV_ABS, ABS_MT_POSITION_Y, v)
    }
    fn t(id: u32, phase: Phase, x: i32, y: i32) -> Touch {
        Touch::new(id, phase, x, y)
    }

    /// A frame's steps carry the age of its SYN_REPORT; the stamp comes out of an event's first bytes, two C longs.
    #[test]
    fn a_frame_s_steps_carry_its_age() {
        let mut d = Decoder::new(true, 0, 0);
        d.age = Some(Duration::from_millis(24));
        let out = feed(&mut d, &[slot(0), id(7), x(100), y(200), SYN]);
        assert_eq!(out, [Touch { age: Some(Duration::from_millis(24)), ..t(0, Phase::Down, 100, 200) }]);
        let long = std::mem::size_of::<libc::c_ulong>();
        let mut raw = vec![0u8; 2 * long + 8];
        raw[..long].copy_from_slice(&12u64.to_ne_bytes()[..long]);
        raw[long..2 * long].copy_from_slice(&345_678u64.to_ne_bytes()[..long]);
        if cfg!(target_endian = "little") {
            assert_eq!(stamp(&raw), Some(Duration::new(12, 345_678_000)));
        }
        assert_eq!(stamp(&[0; 24]), None, "no stamp");
    }

    #[test]
    fn one_finger_lands_moves_and_lifts() {
        let mut d = Decoder::new(true, 0, 0);
        assert_eq!(feed(&mut d, &[slot(0), id(7), x(100), y(200), SYN]), [t(0, Phase::Down, 100, 200)]);
        assert_eq!(feed(&mut d, &[x(110), SYN]), [t(0, Phase::Move, 110, 200)]);
        assert_eq!(feed(&mut d, &[SYN]), [], "nothing changed: nothing reported");
        assert_eq!(feed(&mut d, &[id(-1), SYN]), [t(0, Phase::Up, 110, 200)]);
    }

    #[test]
    fn two_fingers_stay_apart_and_lift_one_at_a_time() {
        let mut d = Decoder::new(true, 0, 0);
        feed(&mut d, &[slot(0), id(7), x(100), y(200), SYN]);
        assert_eq!(feed(&mut d, &[slot(1), id(8), x(500), y(300), SYN]), [t(1, Phase::Down, 500, 300)]);
        // the device reports only what changed: slot 1 moves, slot 0 keeps its place
        assert_eq!(feed(&mut d, &[x(520), SYN]), [t(1, Phase::Move, 520, 300)]);
        assert_eq!(feed(&mut d, &[slot(0), id(-1), SYN]), [t(0, Phase::Up, 100, 200)], "only the lifted one");
        assert_eq!(feed(&mut d, &[slot(1), y(310), SYN]), [t(1, Phase::Move, 520, 310)]);
        assert_eq!(feed(&mut d, &[id(-1), SYN]), [t(1, Phase::Up, 520, 310)]);
    }

    #[test]
    fn the_single_pointer_emulation_is_ignored_on_a_multi_touch_device() {
        let mut d = Decoder::new(true, 0, 0);
        feed(&mut d, &[slot(0), id(7), x(100), y(200), SYN]);
        let out = feed(&mut d, &[(EV_ABS, ABS_X, 900), (EV_ABS, ABS_Y, 10), (EV_KEY, BTN_TOUCH, 0), SYN]);
        assert_eq!(out, [], "BTN_TOUCH 0 and ABS_X/Y do not move or lift a finger");
    }

    #[test]
    fn lifts_come_before_landings_and_a_reused_slot_is_a_new_finger() {
        let mut d = Decoder::new(true, 0, 0);
        feed(&mut d, &[slot(0), id(7), x(100), y(200), slot(1), id(8), x(300), y(200), SYN]);
        // in one frame: slot 1 lifts, slot 0's finger lifts and a new one lands in the same slot
        let out = feed(&mut d, &[slot(1), id(-1), slot(0), id(9), x(700), y(400), SYN]);
        assert_eq!(out, [t(0, Phase::Up, 100, 200), t(1, Phase::Up, 300, 200), t(0, Phase::Down, 700, 400)]);
    }

    #[test]
    fn a_dropped_frame_cancels_every_finger_until_they_lift() {
        let mut d = Decoder::new(true, 0, 0);
        feed(&mut d, &[slot(0), id(7), x(100), y(200), slot(1), id(8), x(300), y(200), SYN]);
        let out = feed(&mut d, &[(EV_SYN, SYN_DROPPED, 0), x(999), id(-1), SYN]);
        assert_eq!(out, [t(0, Phase::Cancel, 100, 200), t(1, Phase::Cancel, 300, 200)]);
        // a finger still down after the drop sends only positions: ignored; a new landing is seen
        assert_eq!(feed(&mut d, &[slot(0), x(120), SYN]), []);
        assert_eq!(feed(&mut d, &[slot(2), id(11), x(50), y(60), SYN]), [t(2, Phase::Down, 50, 60)]);
    }

    #[test]
    fn slots_past_ten_are_ignored() {
        let mut d = Decoder::new(true, 0, 0);
        assert_eq!(feed(&mut d, &[slot(12), id(7), x(100), y(200), SYN]), []);
        assert_eq!(feed(&mut d, &[slot(9), id(8), x(5), y(6), SYN]), [t(9, Phase::Down, 5, 6)]);
    }

    #[test]
    fn a_device_without_slots_gives_one_finger_numbered_from_its_base() {
        let mut d = Decoder::new(false, 16, 0);
        let down = feed(&mut d, &[(EV_ABS, ABS_X, 40), (EV_ABS, ABS_Y, 50), (EV_KEY, BTN_TOUCH, 1), SYN]);
        assert_eq!(down, [t(16, Phase::Down, 40, 50)]);
        assert_eq!(feed(&mut d, &[(EV_ABS, ABS_X, 45), SYN]), [t(16, Phase::Move, 45, 50)]);
        assert_eq!(feed(&mut d, &[(EV_KEY, BTN_TOUCH, 0), SYN]), [t(16, Phase::Up, 45, 50)]);
    }

    #[test]
    fn positions_are_kept_on_the_panel() {
        let mut d = Decoder::new(true, 0, 0);
        let out = feed(&mut d, &[slot(0), id(1), x(5000), y(-3), SYN]);
        assert_eq!(out, [t(0, Phase::Down, crate::ui::layout::W - 1, 0)]);
    }

    #[test]
    fn the_evdev_ioctls_are_numbered_as_the_kernel_numbers_them() {
        // EVIOCGNAME(64) = 0x80404506, EVIOCGBIT(EV_ABS, 8) = 0x80084523, EVIOCGABS(ABS_MT_SLOT) = 0x8018456f
        assert_eq!(eviocg(0x06, 64), 0x8040_4506);
        assert_eq!(eviocg(0x20 + EV_ABS as u32, 8), 0x8008_4523);
        assert_eq!(eviocg(0x40 + ABS_MT_SLOT as u32, 24), 0x8018_456f);
    }
}
