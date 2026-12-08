// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The touch screen: the events of every /dev/input/event device, turned into taps.

use crate::screen;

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

pub(crate) struct TouchInput {
    fds: Vec<i32>,
    bufs: Vec<Vec<u8>>,
    x: i32,
    y: i32,
    down: bool,
    touch_active: bool,
    tap: Option<(i32, i32)>,
}

impl TouchInput {
    pub(crate) fn open() -> Self {
        let mut fds = Vec::new();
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
        Self {
            bufs: vec![Vec::new(); fds.len()],
            fds,
            x: screen::W / 2,
            y: screen::H / 2,
            down: false,
            touch_active: false,
            tap: None,
        }
    }

    pub(crate) fn poll(&mut self) -> Option<(i32, i32)> {
        self.tap = None;
        let evsz = std::mem::size_of::<libc::input_event>();
        let mut tmp = [0u8; 256 * 24];
        for i in 0..self.fds.len() {
            loop {
                let n = unsafe { libc::read(self.fds[i], tmp.as_mut_ptr() as *mut _, tmp.len()) };
                if n <= 0 {
                    break;
                }
                self.bufs[i].extend_from_slice(&tmp[..n as usize]);
            }
            while self.bufs[i].len() >= evsz {
                let ev = unsafe { std::ptr::read_unaligned(self.bufs[i].as_ptr() as *const libc::input_event) };
                self.bufs[i].drain(..evsz);
                match ev.type_ as u16 {
                    EV_ABS => match ev.code as u16 {
                        ABS_MT_POSITION_X | ABS_X => self.x = ev.value.clamp(0, screen::W - 1),
                        ABS_MT_POSITION_Y | ABS_Y => self.y = ev.value.clamp(0, screen::H - 1),
                        ABS_MT_TRACKING_ID => {
                            if ev.value == -1 {
                                if self.touch_active {
                                    self.tap = Some((self.x, self.y));
                                }
                                self.touch_active = false;
                                self.down = false;
                            } else {
                                self.touch_active = true;
                                self.down = true;
                            }
                        }
                        _ => {}
                    },
                    EV_KEY => {
                        if ev.code as u16 == BTN_TOUCH {
                            if ev.value != 0 {
                                self.down = true;
                                self.touch_active = true;
                            } else {
                                if self.down || self.touch_active {
                                    self.tap = Some((self.x, self.y));
                                }
                                self.down = false;
                                self.touch_active = false;
                            }
                        }
                    }
                    EV_SYN => {
                        if ev.code as u16 == SYN_REPORT {
                            // state committed; tap already recorded on release if any
                        }
                    }
                    _ => {}
                }
            }
            // drop oversized partial buffer defensively
            if self.bufs[i].len() > evsz * 64 {
                self.bufs[i].clear();
            }
        }
        self.tap
    }
}
