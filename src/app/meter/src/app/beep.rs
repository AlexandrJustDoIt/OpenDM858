// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The buzzer. The core's beeper decides when it sounds (continuity and a diode from each conversion), the app plays
//! the limit test's tunes; here a thread of its own switches the stock driver, /dev/ord_gpio_ctl, as they say. The
//! driver's ioctls may sleep - switching the PWM off waits out its period - so neither the core nor the screen calls
//! them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use opendm858_dmm::core::beeper::Sound;

use super::limit_sound::Note;

/// The beeper's switch (the curtain's Beeper, Utility > Beeper). Off, the buzzer stays silent whatever the core's
/// beeper says, and the limit test's tunes too: continuity, a diode and the limits are still judged, and nothing
/// sounds.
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

    /// A buzzer is behind the switch, and the switch is on.
    fn sounds(&self) -> bool {
        !self.is_off() && self.0.buzzer.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// A short beep in the tone set now, so a new tone is heard (nothing while the beeper is off).
    pub fn chirp(&self) {
        if self.sounds() {
            CHIRP.store(true, Ordering::Relaxed);
            wake();
        }
    }

    /// Plays `notes` once, each at its own pitch, over whatever sounds; then the buzzer does what the core's beeper
    /// asks again, in the tone set (nothing while the beeper is off).
    pub fn play(&self, notes: &[Note]) {
        if self.sounds() {
            *TUNE.lock().unwrap_or_else(|e| e.into_inner()) = notes.to_vec();
            wake();
        }
    }
}

/// What the buzzer's thread hears: the core's beeper's on or off, or a word that wakes it for a chirp or a tune.
#[derive(Clone, Copy, Debug)]
enum Word {
    Set(bool),
    Wake,
}

/// The buzzer's thread's ear, while there is one: chirps and tunes wake it here.
static WAKE: Mutex<Option<std::sync::mpsc::Sender<Word>>> = Mutex::new(None);
/// A tune asked for ([`Mute::play`]), for the thread to play.
static TUNE: Mutex<Vec<Note>> = Mutex::new(Vec::new());

fn wake() {
    if let Some(tx) = WAKE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = tx.send(Word::Wake);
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
/// OpenDM858's own: the beeper's tone in Hz, 0 for the stock's 2 kHz (src/kernel/sunxi/modules/ord_gpio_ctl). A driver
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
    let (tx, rx) = std::sync::mpsc::channel::<Word>();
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
            // what the core's beeper asks for, and what the buzzer does
            let (mut want, mut on) = (false, false);
            let mut tone = u32::MAX;
            // the newest word counts: a beep's end and the next one's start may come together
            let newest = |want: &mut bool, words: &mut dyn Iterator<Item = Word>| {
                for w in words {
                    if let Word::Set(w) = w {
                        *want = w;
                    }
                }
            };
            while let Ok(first) = rx.recv() {
                newest(&mut want, &mut std::iter::once(first).chain(rx.try_iter()));
                // the tone set, before the next beep
                let hz = TONE_HZ.load(Ordering::Relaxed);
                if hz != tone {
                    ioctl(FREQ, libc::c_ulong::from(hz));
                    tone = hz;
                }
                // a tune of the limit test, over whatever sounds: each note at its pitch, then the tone again and the
                // words that came meanwhile
                let tune = std::mem::take(&mut *TUNE.lock().unwrap_or_else(|e| e.into_inner()));
                if !tune.is_empty() {
                    for n in &tune {
                        ioctl(FREQ, libc::c_ulong::from(n.hz));
                        ioctl(SWITCH, 1);
                        std::thread::sleep(std::time::Duration::from_millis(u64::from(n.ms)));
                        ioctl(SWITCH, 0);
                        std::thread::sleep(std::time::Duration::from_millis(u64::from(n.rest_ms)));
                    }
                    on = false;
                    ioctl(FREQ, libc::c_ulong::from(tone));
                    newest(&mut want, &mut rx.try_iter());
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
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx.clone());
    // SAFETY: the handler only switches the buzzer off and exits (async-signal-safe calls)
    unsafe {
        libc::signal(libc::SIGTERM, silence_and_exit as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, silence_and_exit as *const () as libc::sighandler_t);
    }
    Some(Box::new(move |on| {
        let _ = tx.send(Word::Set(on));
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

    /// A tone is heard when it is picked, and a limit test's tune when it is due: each waits for the buzzer's thread,
    /// which a word of its own wakes - the core's words stay as they were - and neither while the beeper is off.
    #[test]
    fn a_chirp_and_a_tune_wait_for_the_thread_only_while_the_beeper_is_on() {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let mute = Mute::default();
        let _sound = mute.gate(Box::new(move |on| h.lock().unwrap().push(on)));
        let notes = [Note { hz: 2000, ms: 60, rest_ms: 15 }];
        mute.chirp();
        mute.play(&notes);
        assert!(CHIRP.swap(false, Ordering::Relaxed), "the pulse is asked for");
        assert_eq!(std::mem::take(&mut *TUNE.lock().unwrap()), notes, "and the tune");
        assert!(heard.lock().unwrap().is_empty(), "the core's words are left alone");
        mute.set(false);
        heard.lock().unwrap().clear();
        mute.chirp();
        mute.play(&notes);
        assert!(!CHIRP.load(Ordering::Relaxed), "off: no pulse");
        assert!(TUNE.lock().unwrap().is_empty(), "and no tune");
        // a switch with no buzzer behind it (the simulated meter) plays nothing
        Mute::default().play(&notes);
        assert!(TUNE.lock().unwrap().is_empty());
    }
}
