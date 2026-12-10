// SPDX-License-Identifier: GPL-2.0-or-later

//! Remote control by a SCPI client (VXI-11 or the socket, `crate::remote`): the REMOTE and LOCKOUT states that lock
//! the front panel and the touch screen while the measurement and the screen keep running, the way back to LOCAL,
//! and what the SCPI engine needs from the meter (the raw readings, one beep, the continuity threshold).

use std::collections::VecDeque;

use opendm858_dmm::Reading;

use super::{Action, App};

/// The raw readings kept for SCPI (READ?/FETCh? take them, before the display smoothing).
pub const RAW_LOG: usize = 512;

/// Who controls the meter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteMode {
    /// The front panel and the touch screen.
    Local,
    /// A SCPI client; LOCAL (the REMOTE box, the BACK key, the web page) hands the controls back.
    Remote,
    /// A SCPI client that locked LOCAL out (SYST:RWL, a VXI-11 lock): only it can give the controls back.
    Lockout,
}

impl RemoteMode {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Lockout => "lockout",
        }
    }
}

/// The continuity thresholds the THR list of the top bar offers (ohm); the one set by hand joins them.
pub const CONT_THRESHOLD_CHOICES: [f64; 4] = [1.0, 10.0, 100.0, 1000.0];

/// The THR list: the choices and the threshold set now, ascending, each once.
pub fn cont_threshold_list(current: f64) -> Vec<f64> {
    let mut v: Vec<f64> = CONT_THRESHOLD_CHOICES.to_vec();
    if current.is_finite() && !v.iter().any(|&c| (c - current).abs() < 1e-9) {
        v.push(current);
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    v
}

/// An ohm value as the THR list shows it: `1 Ω`, `2.5 Ω`, `1 kΩ`.
pub fn ohm_text(ohm: f64) -> String {
    let trim = |v: f64| {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    if ohm >= 1000.0 {
        format!("{} k\u{3a9}", trim(ohm / 1000.0))
    } else {
        format!("{} \u{3a9}", trim(ohm))
    }
}

/// The continuity beep-hold choices in ms: every new contact beeps at least this long, so a quick touch of the
/// probes is heard (0 = the beep lasts exactly as long as the contact, as the stock).
pub const CONT_HOLD_STEPS: [u32; 5] = [0, 100, 200, 300, 500];

/// The beep hold as the menu shows it.
pub fn cont_hold_label(ms: u32) -> String {
    if ms == 0 {
        "Off".to_string()
    } else {
        format!("{ms} ms")
    }
}

impl App {
    /// A SCPI client takes the controls (`lockout`: LOCAL locked out too). What is open over the screen closes, so
    /// the reading shows.
    pub fn go_remote(&mut self, lockout: bool) {
        let mode = if lockout { RemoteMode::Lockout } else { RemoteMode::Remote };
        if self.remote == mode || (self.remote == RemoteMode::Lockout && !lockout) {
            return;
        }
        if self.remote == RemoteMode::Local {
            self.close_overlays();
            self.screen = super::Screen::Main;
        }
        self.remote = mode;
    }

    /// The controls back to the front panel; refused while LOCAL is locked out.
    pub fn go_local(&mut self) -> Result<(), String> {
        if self.remote == RemoteMode::Lockout {
            return Err("local is locked out by the SCPI client".into());
        }
        self.remote = RemoteMode::Local;
        self.remote_text = None;
        Ok(())
    }

    /// The SCPI client gives the controls back (SYST:LOC, its VXI-11 unlock), lockout or not.
    pub fn release_remote(&mut self) {
        self.remote = RemoteMode::Local;
        self.remote_text = None;
    }

    /// Runs `a` for the SCPI client: past the remote lock that keeps the panel's and the screen's actions out.
    pub fn run_remote(&mut self, a: Action) {
        self.remote_bypass = true;
        self.run(a);
        self.remote_bypass = false;
    }

    /// An action of the panel or the screen while a SCPI client controls the meter: only LOCAL (and what changes
    /// nothing) gets through; the rest is refused with a note. BACK is LOCAL then.
    pub(super) fn remote_filter(&mut self, a: Action) -> Option<Action> {
        if self.remote == RemoteMode::Local || self.remote_bypass {
            return Some(a);
        }
        match a {
            Action::GoLocal | Action::Back => Some(Action::GoLocal),
            Action::Nop => Some(a),
            _ => {
                self.toast = if self.remote == RemoteMode::Lockout {
                    "REMOTE: local locked out by the SCPI client".into()
                } else {
                    "REMOTE: tap REMOTE or press BACK for local".into()
                };
                None
            }
        }
    }

    /// One short beep (SYST:BEEP), whatever the beeper setting says.
    pub fn beep_once(&mut self) {
        #[cfg(target_os = "linux")]
        {
            const ORD_GPIO_IOC_BEEPER_STATE_SET: libc::c_ulong = 0x4004_7804;
            const ORD_GPIO_IOC_BEEPER_TEST: libc::c_ulong = 0x7807;
            if let Some(fd) = self.ord_fd() {
                if !self.ord_state_enabled {
                    Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_STATE_SET, 1);
                    self.ord_state_enabled = true;
                }
                Self::ord_ioctl_fd(fd, ORD_GPIO_IOC_BEEPER_TEST, 0);
            }
        }
    }

    /// Sets the continuity threshold (ohm) and keeps it.
    pub fn set_cont_threshold(&mut self, ohm: f64) {
        self.cont_threshold = ohm;
        self.save_state();
    }

    /// Writes the settings now (a SCPI command changed one directly).
    pub fn persist(&self) {
        self.save_state();
    }

    /// A raw reading for SCPI, numbered so a client takes each one once.
    pub(super) fn log_raw(&mut self, r: Reading) {
        self.raw_seq += 1;
        self.raw_log.push_back((self.raw_seq, r));
        while self.raw_log.len() > RAW_LOG {
            self.raw_log.pop_front();
        }
    }

    /// One raw continuity sample: contact at or under the threshold (released over 1.1x it, or at OL, so the beep
    /// does not chatter at the edge). A new contact starts the beep hold. Every raw sample comes here, before the
    /// display smoothing, so a touch of a few milliseconds is seen.
    pub(super) fn cont_sample(&mut self, raw: f64, overload: bool, now: std::time::Instant) -> bool {
        let thr = self.cont_threshold;
        let limit = if self.cont_contact { thr * 1.1 + 0.05 } else { thr };
        let contact = !overload && raw.is_finite() && raw <= limit;
        let edge = contact && !self.cont_contact;
        if edge {
            self.cont_until = Some(now + std::time::Duration::from_millis(self.cont_hold_ms as u64));
        }
        self.cont_contact = contact;
        edge
    }

    /// The continuity beep is wanted: the probes touch, or the hold of the last touch runs.
    pub(super) fn cont_beep_wanted(&self, now: std::time::Instant) -> bool {
        self.cont_contact || self.cont_until.is_some_and(|t| now < t)
    }

    /// The probes are apart but the hold of the last touch still runs (its reading stays on screen).
    pub(super) fn cont_holding(&self, now: std::time::Instant) -> bool {
        !self.cont_contact && self.cont_until.is_some_and(|t| now < t)
    }
}

/// A fresh raw log.
pub(super) fn raw_log() -> VecDeque<(u64, Reading)> {
    VecDeque::with_capacity(RAW_LOG)
}
