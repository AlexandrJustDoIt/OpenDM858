// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The touch screen: the events of every /dev/input/event device, turned into presses, moves and releases.


const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0x00;
const BTN_TOUCH: u16 = 0x14a;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const ABS_MT_SLOT: u16 = 0x2f;
/// Where a touch that a pinch interrupts is let go: off the screen, so it is no tap on whatever it started on.
pub(crate) const NOWHERE: i32 = -10_000;

/// One step of a touch, reported once a whole evdev frame (up to SYN_REPORT) has arrived: the tracking id comes
/// before the position, so a press is known only with its coordinates at the end of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Touch {
    Down(i32, i32),
    Move(i32, i32),
    Up(i32, i32),
    /// Two fingers came down; (x, y) is between them.
    PinchStart(i32, i32),
    /// The fingers' distance against the start, in permille (2000: twice as far apart), (x, y) between them.
    Pinch(i32, i32, i32),
}

/// One finger of a multi-touch screen (an evdev slot).
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    active: bool,
    x: i32,
    y: i32,
}

/// An evdev event as `poll_touches` reads it (the PC build's stand-in for `libc::input_event`).
#[cfg(not(target_os = "linux"))]
struct Event {
    type_: u16,
    code: u16,
    value: i32,
}

pub(crate) struct TouchInput {
    fds: Vec<i32>,
    bufs: Vec<Vec<u8>>,
    x: i32,
    y: i32,
    down: bool,
    touch_active: bool,
    /// The contact as last reported, and where.
    reported: Option<(i32, i32)>,
    /// The multi-touch slots (two fingers), the one the events speak of, and whether the device uses slots at all.
    slots: [Slot; 2],
    slot: usize,
    slotted: bool,
    /// A pinch runs: the fingers' distance at its start and the scale last reported (permille); single-finger events
    /// wait until every finger is lifted after it.
    pinch: Option<(f32, i32)>,
    after_pinch: bool,
}

impl TouchInput {
    /// No device: for the tests.
    #[cfg(test)]
    fn open_none() -> Self {
        Self::with_fds(Vec::new())
    }

    pub(crate) fn open() -> Self {
        #[allow(unused_mut)]
        let mut fds = Vec::new();
        #[cfg(target_os = "linux")]
        {
        let mut paths: Vec<_> = std::fs::read_dir("/dev/input")
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with("event")).unwrap_or(false))
            .collect();
        paths.sort();
        for p in paths {
            if let Ok(f) = std::fs::OpenOptions::new().read(true).open(&p) {
                use std::os::unix::io::AsRawFd;
                let fd = f.as_raw_fd();
                unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFL);
                    if flags >= 0 {
                        libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                    }
                }
                std::mem::forget(f); // keep fd open for process lifetime
                eprintln!("opendm858: touch input {}", p.display());
                fds.push(fd);
            }
        }
        }
        Self::with_fds(fds)
    }

    fn with_fds(fds: Vec<i32>) -> Self {
        Self {
            bufs: vec![Vec::new(); fds.len()],
            fds,
            x: crate::ui::layout::W / 2,
            y: crate::ui::layout::H / 2,
            down: false,
            touch_active: false,
            reported: None,
            slots: [Slot::default(); 2],
            slot: 0,
            slotted: false,
            pinch: None,
            after_pinch: false,
        }
    }

    /// Every touch step since the last call, in order.
    pub(crate) fn poll_touches(&mut self) -> Vec<Touch> {
        let mut out = Vec::new();
        for ev in self.read_events() {
            self.event(ev.type_, ev.code, ev.value, &mut out);
        }
        out
    }

    /// One evdev event; a frame's touch steps go to `out` at its SYN_REPORT.
    fn event(&mut self, type_: u16, code: u16, value: i32, out: &mut Vec<Touch>) {
        match type_ {
            EV_ABS => match code {
                ABS_MT_SLOT => {
                    self.slotted = true;
                    self.slot = usize::try_from(value).unwrap_or(usize::MAX);
                }
                // ABS_X/ABS_Y are the driver's pointer emulation: always the FIRST finger, sent after the slots. They
                // belong to the single-finger path only - written into the slot last addressed (the second finger's)
                // they made it jump onto the first one in every frame, and the pinch's distance with it.
                ABS_MT_POSITION_X => {
                    let v = value.clamp(0, crate::ui::layout::W - 1);
                    if let Some(s) = self.slots.get_mut(self.slot) {
                        s.x = v;
                    }
                    if !self.slotted || self.slot == 0 {
                        self.x = v;
                    }
                }
                ABS_MT_POSITION_Y => {
                    let v = value.clamp(0, crate::ui::layout::H - 1);
                    if let Some(s) = self.slots.get_mut(self.slot) {
                        s.y = v;
                    }
                    if !self.slotted || self.slot == 0 {
                        self.y = v;
                    }
                }
                ABS_X => self.x = value.clamp(0, crate::ui::layout::W - 1),
                ABS_Y => self.y = value.clamp(0, crate::ui::layout::H - 1),
                // either a lifted slot or BTN_TOUCH 0 ends the contact, as in `poll`
                ABS_MT_TRACKING_ID => {
                    if let Some(s) = self.slots.get_mut(self.slot) {
                        s.active = value != -1;
                    }
                    if !self.slotted {
                        (self.touch_active, self.down) = (value != -1, value != -1);
                    }
                }
                _ => {}
            },
            EV_KEY if code == BTN_TOUCH => (self.touch_active, self.down) = (value != 0, value != 0),
            EV_SYN if code == SYN_REPORT => self.frame(out),
            _ => {}
        }
    }

    /// The end of an evdev frame: one finger is a touch as ever, two a pinch.
    fn frame(&mut self, out: &mut Vec<Touch>) {
        let fingers: Vec<Slot> = self.slots.iter().copied().filter(|s| s.active).collect();
        if self.slotted && fingers.len() >= 2 {
            let (a, b) = (fingers[0], fingers[1]);
            let d = (((a.x - b.x) as f32).powi(2) + ((a.y - b.y) as f32).powi(2)).sqrt().max(1.0);
            let (cx, cy) = ((a.x + b.x) / 2, (a.y + b.y) / 2);
            match self.pinch {
                None => {
                    // the first finger's touch is let go off the screen: no tap, no double tap, nothing it started on
                    if self.reported.take().is_some() {
                        out.push(Touch::Move(NOWHERE, NOWHERE));
                        out.push(Touch::Up(NOWHERE, NOWHERE));
                    }
                    out.push(Touch::PinchStart(cx, cy));
                    self.pinch = Some((d, 1000));
                }
                Some((d0, last)) => {
                    let scale = (d / d0 * 1000.0).round() as i32;
                    // the fingers jitter: a change of 1 % or more is worth a frame
                    if (scale - last).abs() >= 10 {
                        out.push(Touch::Pinch(cx, cy, scale));
                        self.pinch = Some((d0, scale));
                    }
                }
            }
            self.after_pinch = true;
            return;
        }
        self.pinch = None;
        let contact = if self.slotted { !fingers.is_empty() } else { self.down || self.touch_active };
        if self.after_pinch {
            // a finger left from the pinch is no tap: wait until all are lifted
            if !contact {
                self.after_pinch = false;
            }
            return;
        }
        let at = match (self.slotted, fingers.first()) {
            (true, Some(f)) => (f.x, f.y),
            _ => (self.x, self.y),
        };
        match (self.reported, contact) {
            (None, true) => out.push(Touch::Down(at.0, at.1)),
            (Some(p), true) if p != at => out.push(Touch::Move(at.0, at.1)),
            (Some(_), false) => out.push(Touch::Up(at.0, at.1)),
            _ => {}
        }
        self.reported = contact.then_some(at);
    }

    /// The whole evdev events waiting on every device (none on a PC).
    #[cfg(not(target_os = "linux"))]
    fn read_events(&mut self) -> Vec<Event> {
        Vec::new()
    }

    /// The whole evdev events waiting on every device.
    #[cfg(target_os = "linux")]
    fn read_events(&mut self) -> Vec<libc::input_event> {
        let evsz = std::mem::size_of::<libc::input_event>();
        let mut tmp = [0u8; 256 * 24];
        let mut out = Vec::new();
        for i in 0..self.fds.len() {
            loop {
                let n = unsafe { libc::read(self.fds[i], tmp.as_mut_ptr() as *mut _, tmp.len()) };
                if n <= 0 {
                    break;
                }
                self.bufs[i].extend_from_slice(&tmp[..n as usize]);
            }
            while self.bufs[i].len() >= evsz {
                out.push(unsafe { std::ptr::read_unaligned(self.bufs[i].as_ptr() as *const libc::input_event) });
                self.bufs[i].drain(..evsz);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(t: &mut TouchInput, evs: &[(u16, u16, i32)]) -> Vec<Touch> {
        let mut out = Vec::new();
        for &(ty, code, v) in evs {
            t.event(ty, code, v, &mut out);
        }
        out
    }

    const SYN: (u16, u16, i32) = (EV_SYN, SYN_REPORT, 0);

    #[test]
    fn one_finger_is_a_touch_and_two_a_pinch() {
        let mut t = TouchInput::open_none();
        // one finger down and moved, slot 0
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_SLOT, 0), (EV_ABS, ABS_MT_TRACKING_ID, 1), (EV_ABS, ABS_MT_POSITION_X, 400), (EV_ABS, ABS_MT_POSITION_Y, 300), SYN]);
        assert_eq!(out, vec![Touch::Down(400, 300)]);
        // the second finger: the first one's touch is let go off the screen, the pinch starts at 200 px apart
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_SLOT, 1), (EV_ABS, ABS_MT_TRACKING_ID, 2), (EV_ABS, ABS_MT_POSITION_X, 600), (EV_ABS, ABS_MT_POSITION_Y, 300), SYN]);
        assert_eq!(out, vec![Touch::Move(NOWHERE, NOWHERE), Touch::Up(NOWHERE, NOWHERE), Touch::PinchStart(500, 300)]);
        // spread to 320 px apart: 1.6 times, around the middle
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_POSITION_X, 720), SYN]);
        assert_eq!(out, vec![Touch::Pinch(560, 300, 1600)]);
        // a pixel of jitter is no frame; closed to 160 px: 0.8
        assert!(feed(&mut t, &[(EV_ABS, ABS_MT_POSITION_X, 721), SYN]).is_empty());
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_POSITION_X, 560), SYN]);
        assert_eq!(out, vec![Touch::Pinch(480, 300, 800)]);
        // one finger lifted: nothing (no tap), the other lifted: still nothing
        assert!(feed(&mut t, &[(EV_ABS, ABS_MT_TRACKING_ID, -1), SYN]).is_empty());
        assert!(feed(&mut t, &[(EV_ABS, ABS_MT_SLOT, 0), (EV_ABS, ABS_MT_TRACKING_ID, -1), SYN]).is_empty());
        // and a fresh touch is a touch again
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_TRACKING_ID, 3), (EV_ABS, ABS_MT_POSITION_X, 10), (EV_ABS, ABS_MT_POSITION_Y, 20), SYN]);
        assert_eq!(out, vec![Touch::Down(10, 20)]);
    }

    #[test]
    fn the_pointer_emulation_does_not_move_the_second_finger() {
        // what the FT5422 sends: the slots, then ABS_X/ABS_Y of the first finger, then SYN
        let mut t = TouchInput::open_none();
        feed(&mut t, &[(EV_ABS, ABS_MT_SLOT, 0), (EV_ABS, ABS_MT_TRACKING_ID, 1), (EV_ABS, ABS_MT_POSITION_X, 400), (EV_ABS, ABS_MT_POSITION_Y, 300), (EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_X, 400), (EV_ABS, ABS_Y, 300), SYN]);
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_SLOT, 1), (EV_ABS, ABS_MT_TRACKING_ID, 2), (EV_ABS, ABS_MT_POSITION_X, 600), (EV_ABS, ABS_MT_POSITION_Y, 300), (EV_ABS, ABS_X, 400), (EV_ABS, ABS_Y, 300), SYN]);
        assert_eq!(out.last(), Some(&Touch::PinchStart(500, 300)));
        // the second finger moves out; the emulation keeps repeating the first one's place
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_POSITION_X, 800), (EV_ABS, ABS_X, 400), (EV_ABS, ABS_Y, 300), SYN]);
        assert_eq!(out, vec![Touch::Pinch(600, 300, 2000)], "400 px apart against 200: twice, zoom in");
        let out = feed(&mut t, &[(EV_ABS, ABS_MT_POSITION_X, 500), (EV_ABS, ABS_X, 400), (EV_ABS, ABS_Y, 300), SYN]);
        assert_eq!(out, vec![Touch::Pinch(450, 300, 500)], "100 px apart: half, zoom out");
    }

    #[test]
    fn a_device_without_slots_still_taps() {
        let mut t = TouchInput::open_none();
        let out = feed(&mut t, &[(EV_KEY, BTN_TOUCH, 1), (EV_ABS, ABS_X, 50), (EV_ABS, ABS_Y, 60), SYN, (EV_KEY, BTN_TOUCH, 0), SYN]);
        assert_eq!(out, vec![Touch::Down(50, 60), Touch::Up(50, 60)]);
    }
}
