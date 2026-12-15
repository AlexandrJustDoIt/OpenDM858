// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The buzzer. The core's beeper decides when it sounds (continuity and a diode from each conversion, the limits from
//! each reading); here a thread of its own switches the stock driver, /dev/ord_gpio_ctl, as it says. The driver's
//! ioctls may sleep - switching the PWM off waits out its period - so neither the core nor the screen calls them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use opendm858_dmm::core::beeper::Sound;

/// The beeper's switch (the curtain's Beeper, Utility > Beeper). Off, the buzzer stays silent whatever the core's
/// beeper says: continuity, a diode and the limits are still judged, and nothing sounds.
#[derive(Clone, Default)]
pub struct Mute(Arc<Muted>);

#[derive(Default)]
struct Muted {
    off: AtomicBool,
    /// the buzzer behind the switch, to silence it at once when it is switched off while it sounds
    buzzer: Mutex<Option<Arc<Mutex<Sound>>>>,
}

impl Mute {
    /// `sound` behind this switch: what the core's beeper tells it reaches the buzzer only while the switch is on.
    pub fn gate(&self, sound: Sound) -> Sound {
        let buzzer = Arc::new(Mutex::new(sound));
        *self.0.buzzer.lock().unwrap_or_else(|e| e.into_inner()) = Some(buzzer.clone());
        let me = self.clone();
        Box::new(move |on| {
            let on = on && !me.is_off();
            (buzzer.lock().unwrap_or_else(|e| e.into_inner()))(on)
        })
    }

    /// The beeper on or off. Switched off while it sounds, it stops at once; switched on, it sounds from the next
    /// beep.
    pub fn set(&self, on: bool) {
        self.0.off.store(!on, Ordering::Relaxed);
        if !on {
            if let Some(buzzer) = self.0.buzzer.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                (buzzer.lock().unwrap_or_else(|e| e.into_inner()))(false);
            }
        }
    }

    fn is_off(&self) -> bool {
        self.0.off.load(Ordering::Relaxed)
    }

    /// A short beep in the tone set now, so a new tone is heard (nothing while the beeper is off).
    pub fn chirp(&self) {
        if self.is_off() {
            return;
        }
        if let Some(buzzer) = self.0.buzzer.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            CHIRP.store(true, Ordering::Relaxed);
            // (a word to wake the buzzer's thread; silent is what it is told)
            (buzzer.lock().unwrap_or_else(|e| e.into_inner()))(false);
        }
    }
}

/// The buzzer's tone in Hz, for its thread to set before its next beep; 0, the stock's 2 kHz.
static TONE_HZ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// A short beep asked for ([`Mute::chirp`]).
static CHIRP: AtomicBool = AtomicBool::new(false);

/// The buzzer's tone from its next beep: `hz` (the driver keeps 50 Hz to 20 kHz), or 0 for the stock's 2 kHz.
pub fn set_tone(hz: u32) {
    TONE_HZ.store(hz, Ordering::Relaxed);
}

/// The stock ioctls: the beeper's state (the driver switches nothing while it is off), the beeper on or off, a
/// 100 ms test pulse.
#[cfg(target_os = "linux")]
const STATE_SET: libc::c_ulong = 0x4004_7804;
#[cfg(target_os = "linux")]
const SWITCH: libc::c_ulong = 0x4004_7808;
#[cfg(target_os = "linux")]
const TEST: libc::c_ulong = 0x7807;
/// OpenDM858's own: the beeper's tone in Hz, 0 for the stock's 2 kHz (kernel/sunxi/modules/ord_gpio_ctl). A driver
/// without it takes it as one of the stock's other ioctls, and does nothing.
#[cfg(target_os = "linux")]
const FREQ: libc::c_ulong = 0x4004_7809;

/// The driver's file while the buzzer thread holds it, for the signal handler; -1 when there is none.
#[cfg(target_os = "linux")]
static DEVICE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// SIGTERM, SIGINT: the buzzer off, then the exit the signal would have made. The driver keeps the PWM as it was
/// told, so an app stopped while it sounded left it sounding.
#[cfg(target_os = "linux")]
extern "C" fn silence_and_exit(signal: libc::c_int) {
    let fd = DEVICE.load(std::sync::atomic::Ordering::Relaxed);
    // SAFETY: ioctl and _exit are async-signal-safe; the driver reads the argument as a value
    unsafe {
        if fd >= 0 {
            libc::ioctl(fd, SWITCH as _, 0 as libc::c_ulong);
        }
        libc::_exit(128 + signal);
    }
}

/// The buzzer: a thread that switches /dev/ord_gpio_ctl as the core's beeper says; `None` without the driver. It
/// starts off, and a SIGTERM or SIGINT leaves it off.
#[cfg(target_os = "linux")]
pub fn buzzer() -> Option<Sound> {
    use std::os::unix::io::AsRawFd;
    let dev = std::fs::OpenOptions::new().read(true).write(true).open("/dev/ord_gpio_ctl").ok()?;
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let fd = dev.as_raw_fd();
    let ioctl = move |cmd: libc::c_ulong, arg: libc::c_ulong| {
        // SAFETY: the driver reads `arg` as an int value, nothing through it; `dev` stays open for the thread's life
        unsafe { libc::ioctl(dev.as_raw_fd(), cmd as _, arg) }
    };
    std::thread::Builder::new()
        .name("buzzer".into())
        .spawn(move || {
            super::meter::fifo(30, "the buzzer");
            ioctl(STATE_SET, 1);
            // whatever an app before this one left on
            ioctl(SWITCH, 0);
            let mut on = false;
            let mut tone = u32::MAX;
            while let Ok(mut want) = rx.recv() {
                // the newest word counts: a beep's end and the next one's start may come together
                while let Ok(w) = rx.try_recv() {
                    want = w;
                }
                // the tone set, before the next beep
                let hz = TONE_HZ.load(Ordering::Relaxed);
                if hz != tone {
                    ioctl(FREQ, libc::c_ulong::from(hz));
                    tone = hz;
                }
                if want != on {
                    ioctl(SWITCH, libc::c_ulong::from(want));
                    on = want;
                }
                if CHIRP.swap(false, Ordering::Relaxed) && !on {
                    ioctl(TEST, 0);
                }
            }
            DEVICE.store(-1, std::sync::atomic::Ordering::Relaxed);
            ioctl(SWITCH, 0);
        })
        .ok()?;
    DEVICE.store(fd, std::sync::atomic::Ordering::Relaxed);
    // SAFETY: the handler only switches the buzzer off and exits (async-signal-safe calls)
    unsafe {
        libc::signal(libc::SIGTERM, silence_and_exit as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, silence_and_exit as *const () as libc::sighandler_t);
    }
    Some(Box::new(move |on| {
        let _ = tx.send(on);
    }))
}

/// No buzzer off the meter.
#[cfg(not(target_os = "linux"))]
pub fn buzzer() -> Option<Sound> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_keeps_the_buzzer_silent_and_stops_it_at_once() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let mute = Mute::default();
        let mut sound = mute.gate(Box::new(move |on| h.lock().unwrap().push(on)));
        let take = || std::mem::take(&mut *heard.lock().unwrap());
        // on: as the core's beeper says
        sound(true);
        sound(false);
        assert_eq!(take(), [true, false]);
        // switched off while it sounds: silent at once, and what the beeper says after that is silence
        sound(true);
        mute.set(false);
        assert_eq!(take(), [true, false]);
        sound(false);
        sound(true);
        assert_eq!(take(), [false, false]);
        // on again: from the next beep
        mute.set(true);
        assert!(take().is_empty());
        sound(true);
        assert_eq!(take(), [true]);
        // a switch with no buzzer behind it (the simulated meter) is a state and nothing more
        let none = Mute::default();
        none.set(false);
        none.set(true);
    }

    /// A tone is heard when it is picked: a chirp wakes the buzzer with a silent word (its thread then pulses it) -
    /// not while the beeper is off.
    #[test]
    fn a_chirp_wakes_the_buzzer_only_while_the_beeper_is_on() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let mute = Mute::default();
        let _sound = mute.gate(Box::new(move |on| h.lock().unwrap().push(on)));
        mute.chirp();
        assert_eq!(*heard.lock().unwrap(), [false], "a silent word wakes it");
        assert!(CHIRP.swap(false, Ordering::Relaxed), "and the pulse is asked for");
        mute.set(false);
        heard.lock().unwrap().clear();
        mute.chirp();
        assert!(!CHIRP.load(Ordering::Relaxed), "off: no pulse");
        assert!(heard.lock().unwrap().is_empty());
    }
}
