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

/// One step of a touch, reported once a whole evdev frame (up to SYN_REPORT) has arrived: the tracking id comes
/// before the position, so a press is known only with its coordinates at the end of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Touch {
    Down(i32, i32),
    Move(i32, i32),
    Up(i32, i32),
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
}

impl TouchInput {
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
        Self {
            bufs: vec![Vec::new(); fds.len()],
            fds,
            x: crate::ui::layout::W / 2,
            y: crate::ui::layout::H / 2,
            down: false,
            touch_active: false,
            reported: None,
        }
    }

    /// Every touch step since the last call, in order.
    pub(crate) fn poll_touches(&mut self) -> Vec<Touch> {
        let mut out = Vec::new();
        for ev in self.read_events() {
            match ev.type_ {
                EV_ABS => match ev.code {
                    ABS_MT_POSITION_X | ABS_X => self.x = ev.value.clamp(0, crate::ui::layout::W - 1),
                    ABS_MT_POSITION_Y | ABS_Y => self.y = ev.value.clamp(0, crate::ui::layout::H - 1),
                    // either a lifted slot or BTN_TOUCH 0 ends the contact, as in `poll`
                    ABS_MT_TRACKING_ID => (self.touch_active, self.down) = (ev.value != -1, ev.value != -1),
                    _ => {}
                },
                EV_KEY if ev.code == BTN_TOUCH => (self.touch_active, self.down) = (ev.value != 0, ev.value != 0),
                EV_SYN if ev.code == SYN_REPORT => {
                    let contact = self.down || self.touch_active;
                    let at = (self.x, self.y);
                    match (self.reported, contact) {
                        (None, true) => out.push(Touch::Down(at.0, at.1)),
                        (Some(p), true) if p != at => out.push(Touch::Move(at.0, at.1)),
                        (Some(_), false) => out.push(Touch::Up(at.0, at.1)),
                        _ => {}
                    }
                    self.reported = contact.then_some(at);
                }
                _ => {}
            }
        }
        out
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
