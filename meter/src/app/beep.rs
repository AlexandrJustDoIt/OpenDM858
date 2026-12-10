// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The buzzer. The core's beeper decides when it sounds (continuity and a diode from each conversion, the limits from
//! each reading); here a thread of its own switches the stock driver, /dev/ord_gpio_ctl, as it says. The driver's
//! ioctls may sleep - switching the PWM off waits out its period - so neither the core nor the screen calls them.

use opendm858_dmm::core::beeper::Sound;

/// The stock ioctls: the beeper's state (the driver switches nothing while it is off), the beeper on or off.
#[cfg(target_os = "linux")]
const STATE_SET: libc::c_ulong = 0x4004_7804;
#[cfg(target_os = "linux")]
const SWITCH: libc::c_ulong = 0x4004_7808;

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
            while let Ok(mut want) = rx.recv() {
                // the newest word counts: a beep's end and the next one's start may come together
                while let Ok(w) = rx.try_recv() {
                    want = w;
                }
                if want != on {
                    ioctl(SWITCH, libc::c_ulong::from(want));
                    on = want;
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
