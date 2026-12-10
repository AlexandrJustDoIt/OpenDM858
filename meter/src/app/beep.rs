// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The buzzer. The core's beeper decides when it sounds (continuity and a diode from each conversion, the limits from
//! each reading); here a thread of its own switches the stock driver, /dev/ord_gpio_ctl, as it says. The driver's
//! ioctls may sleep - switching the PWM off waits out its period - so neither the core nor the screen calls them.

use opendm858_dmm::core::beeper::Sound;

/// The buzzer: a thread that switches /dev/ord_gpio_ctl as the core's beeper says; `None` without the driver.
#[cfg(target_os = "linux")]
pub fn buzzer() -> Option<Sound> {
    use std::os::unix::io::AsRawFd;
    // the stock ioctls: the beeper's state (the driver switches nothing while it is off), the beeper on or off
    const STATE_SET: libc::c_ulong = 0x4004_7804;
    const SWITCH: libc::c_ulong = 0x4004_7808;
    let dev = std::fs::OpenOptions::new().read(true).write(true).open("/dev/ord_gpio_ctl").ok()?;
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let ioctl = move |cmd: libc::c_ulong, arg: libc::c_ulong| {
        // SAFETY: the driver reads `arg` as an int value, nothing through it; `dev` stays open for the thread's life
        unsafe { libc::ioctl(dev.as_raw_fd(), cmd as _, arg) }
    };
    std::thread::Builder::new()
        .name("buzzer".into())
        .spawn(move || {
            super::meter::fifo(30, "the buzzer");
            ioctl(STATE_SET, 1);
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
            ioctl(SWITCH, 0);
        })
        .ok()?;
    Some(Box::new(move |on| {
        let _ = tx.send(on);
    }))
}

/// No buzzer off the meter.
#[cfg(not(target_os = "linux"))]
pub fn buzzer() -> Option<Sound> {
    None
}
