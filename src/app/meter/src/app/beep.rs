// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The buzzer. The core's beeper decides when it sounds (continuity and a diode from each conversion), the app plays
//! the limit test's tunes; here a thread of its own switches the buzzer's PWM as they say, so that neither the core
//! nor the screen waits for it.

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

/// The buzzer's tone from its next beep: `hz` (50 Hz to 20 kHz), or 0 for the stock's 2 kHz.
pub fn set_tone(hz: u32) {
    TONE_HZ.store(hz, Ordering::Relaxed);
}

/// A tone's period in ns: `hz` from 50 Hz to 20 kHz, or 0 for the stock's 2 kHz.
fn period_ns(hz: u32) -> u64 {
    1_000_000_000 / u64::from(if hz == 0 { 2_000 } else { hz.clamp(50, 20_000) })
}

/// What the PWM's files are given, in this order, for the buzzer on or off in a tone: the stock's duty cycle, 90 %, at
/// every tone. The kernel takes no period shorter than the duty cycle, so that one is 0 while the period changes.
fn writes(period_ns: u64, on: bool) -> [(File, u64); 4] {
    let duty_ns = if on { period_ns * 9 / 10 } else { 0 };
    [(File::DutyCycle, 0), (File::Period, period_ns), (File::DutyCycle, duty_ns), (File::Enable, on.into())]
}

/// A file of a PWM channel in the kernel's sysfs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum File {
    Period,
    DutyCycle,
    Enable,
}

/// The buzzer's PWM, channel 6 of the SoC's controller, through the kernel's sysfs.
#[cfg(target_os = "linux")]
struct Pwm {
    period: std::fs::File,
    duty_cycle: std::fs::File,
    enable: std::fs::File,
    period_ns: u64,
    on: bool,
}

#[cfg(target_os = "linux")]
impl Pwm {
    /// `None` where there is no such controller: anywhere but on the meter.
    fn open() -> Option<Pwm> {
        // the controller's one chip: its number depends on what else the kernel found
        let chip = std::fs::read_dir("/sys/bus/platform/devices/1c23400.pwm/pwm").ok()?.flatten().next()?.path();
        let channel = chip.join("pwm6");
        // an app before this one leaves it there
        if !channel.exists() {
            std::fs::write(chip.join("export"), "6").ok()?;
        }
        let file = |name: &str| std::fs::OpenOptions::new().write(true).open(channel.join(name)).ok();
        let pwm = Pwm {
            period: file("period")?,
            duty_cycle: file("duty_cycle")?,
            enable: file("enable")?,
            period_ns: period_ns(0),
            on: false,
        };
        // off, whatever an app before this one left on; then its pulses high: after a reset the controller's are low
        pwm.apply();
        std::fs::write(channel.join("polarity"), "normal").ok()?;
        Some(pwm)
    }

    /// The tone ([`period_ns`]), at once while it sounds.
    fn tone(&mut self, hz: u32) {
        self.period_ns = period_ns(hz);
        self.apply();
    }

    fn switch(&mut self, on: bool) {
        self.on = on;
        self.apply();
    }

    fn apply(&self) {
        use std::os::unix::fs::FileExt;
        for (file, value) in writes(self.period_ns, self.on) {
            let file = match file {
                File::Period => &self.period,
                File::DutyCycle => &self.duty_cycle,
                File::Enable => &self.enable,
            };
            let _ = file.write_all_at(value.to_string().as_bytes(), 0);
        }
    }
}

/// The PWM's enable file while the buzzer's thread holds it, for the signal handler; -1 when there is none.
#[cfg(target_os = "linux")]
static ENABLE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// SIGTERM, SIGINT: the buzzer off, then the exit the signal would have made. The PWM runs on by itself, so an app
/// stopped while it sounds would leave it sounding.
#[cfg(target_os = "linux")]
extern "C" fn silence_and_exit(signal: libc::c_int) {
    let fd = ENABLE.load(std::sync::atomic::Ordering::Relaxed);
    // SAFETY: write and _exit are async-signal-safe; the byte written is a constant
    unsafe {
        if fd >= 0 {
            libc::write(fd, b"0".as_ptr().cast(), 1);
        }
        libc::_exit(128 + signal);
    }
}

/// The buzzer: a thread that switches its PWM as the core's beeper says; `None` without the PWM. It starts off, and a
/// SIGTERM or SIGINT leaves it off.
#[cfg(target_os = "linux")]
pub fn buzzer() -> Option<Sound> {
    use std::os::unix::io::AsRawFd;
    use std::thread::sleep;
    use std::time::Duration;
    let mut pwm = Pwm::open()?;
    let (tx, rx) = std::sync::mpsc::channel::<Word>();
    let fd = pwm.enable.as_raw_fd();
    std::thread::Builder::new()
        .name("buzzer".into())
        .spawn(move || {
            super::meter::fifo(30, "the buzzer");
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
                    pwm.tone(hz);
                    tone = hz;
                }
                // a tune of the limit test, over whatever sounds: each note at its pitch, then the tone again and the
                // words that came meanwhile
                let tune = std::mem::take(&mut *TUNE.lock().unwrap_or_else(|e| e.into_inner()));
                if !tune.is_empty() {
                    for n in &tune {
                        pwm.tone(n.hz);
                        pwm.switch(true);
                        sleep(Duration::from_millis(u64::from(n.ms)));
                        pwm.switch(false);
                        sleep(Duration::from_millis(u64::from(n.rest_ms)));
                    }
                    on = false;
                    pwm.tone(tone);
                    newest(&mut want, &mut rx.try_iter());
                }
                if want != on {
                    pwm.switch(want);
                    on = want;
                }
                if CHIRP.swap(false, Ordering::Relaxed) && !on {
                    pwm.switch(true);
                    sleep(Duration::from_millis(100));
                    pwm.switch(false);
                }
            }
            ENABLE.store(-1, std::sync::atomic::Ordering::Relaxed);
            pwm.switch(false);
        })
        .ok()?;
    ENABLE.store(fd, std::sync::atomic::Ordering::Relaxed);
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

    /// The stock's tone is 2 kHz at 450 of 500 us. A tone set while another sounds may have a period shorter than that
    /// one's duty cycle, which the kernel refuses: the duty cycle is 0 first.
    #[test]
    fn the_pwm_gets_the_stocks_duty_cycle_at_every_tone() {
        use File::{DutyCycle, Enable, Period};
        assert_eq!(writes(period_ns(0), true), [(DutyCycle, 0), (Period, 500_000), (DutyCycle, 450_000), (Enable, 1)]);
        assert_eq!(writes(period_ns(0), false), [(DutyCycle, 0), (Period, 500_000), (DutyCycle, 0), (Enable, 0)]);
        assert_eq!(writes(period_ns(2_700), true)[2], (DutyCycle, 333_333));
        assert_eq!((period_ns(1), period_ns(1_000_000)), (20_000_000, 50_000), "50 Hz to 20 kHz");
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
