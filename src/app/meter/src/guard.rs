// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The guard: it takes the current off the small shunts when the program no longer can. The current ranges up to 100 mA
//! put small shunts into the current's way with the power relay, and the relays stay as they were set last, also when
//! the program that set them is gone: whatever current the circuit gives then goes through those shunts, with nobody
//! there to move the range.
//!
//! So the meter runs as two processes. The first, the guard, starts the second - the whole program - and waits. The
//! program's measuring thread tells it the relays' byte: before it sets them ([`Told`]), and four times a second while
//! it runs ([`beat`]). When the program has ended, however it did, or has said nothing for [`SILENCE`], the guard stops
//! what is left of it and lets the power relay go: the current takes R21, the 9 mOhm shunt of the ranges from 1 A up.
//! A program that crashed or hung is then started again; one that was told to stop, or ended by itself, is not.
//! A program that has set no relay yet may be silent for as long as it likes.

use std::io::{PipeReader, PipeWriter, Read, Write};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use log::{error, warn};
use opendm858_hal::dm858::frontend::FrontEndError;
use opendm858_hal::dm858::stock_hw::{Shift595, Sysfs595, POWER_RELAY};

/// A program that says nothing for this long hangs: its measuring thread turns at least 50 times a second.
const SILENCE: Duration = Duration::from_secs(10);
/// How often the measuring thread says that it is there.
const BEAT: Duration = Duration::from_millis(250);
/// The time a program that was stopped has to go; after it the relay is let go all the same.
const TO_GO: Duration = Duration::from_secs(1);
/// The wait before the program is started again; it doubles, up to the second, while the program does not last
/// [`LASTED`].
const AGAIN: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(30));
const LASTED: Duration = Duration::from_secs(60);

/// The program's end of the pipe to its guard; none in a program that runs without one.
static PIPE: OnceLock<PipeWriter> = OnceLock::new();
/// The relays' byte, as the program set it last.
static RELAYS: AtomicU8 = AtomicU8::new(0);
/// The guard was told to stop.
static STOP: AtomicBool = AtomicBool::new(false);

/// The relays' register, each byte told to the guard before it is set.
pub struct Told<R>(pub R);

impl<R: Shift595> Shift595 for Told<R> {
    fn write_byte(&mut self, byte: u8) -> Result<(), FrontEndError> {
        RELAYS.store(byte, Ordering::Relaxed);
        tell();
        self.0.write_byte(byte)
    }
}

/// What the measuring thread calls every turn: it tells the guard that the program measures.
pub fn beat() -> impl FnMut() + Send {
    let mut last: Option<Instant> = None;
    move || {
        if last.is_none_or(|t| t.elapsed() >= BEAT) {
            last = Some(Instant::now());
            tell();
        }
    }
}

/// Tells the guard the relays' byte, without waiting: a guard that is gone or does not read holds up no measurement.
fn tell() {
    if let Some(mut pipe) = PIPE.get() {
        let _ = pipe.write(&[RELAYS.load(Ordering::Relaxed)]);
    }
}

/// Runs `write` with the guard told all along that the program is there: a silent one it would stop, and an update that
/// is cut off in the middle leaves the meter without a system to start.
pub fn while_writing<T>(write: impl FnOnce() -> T) -> T {
    std::thread::scope(|s| {
        let (written, waits) = std::sync::mpsc::channel::<()>();
        s.spawn(move || {
            while waits.recv_timeout(BEAT) == Err(RecvTimeoutError::Timeout) {
                tell();
            }
        });
        let out = write();
        drop(written);
        out
    })
}

/// Splits the process in two. It returns in the program's: at the first start with nothing, after a crash with what
/// happened. In the guard's it does not return: that process ends with the program. Only for a process with a single
/// thread, so before anything starts another.
pub fn stand_by() -> Option<String> {
    let signals = on_stop(told_to_stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
    let (mut how, mut wait) = (None, AGAIN.0);
    loop {
        let split = std::io::pipe().and_then(|ends| {
            // SAFETY: a single thread, so the child has the whole of the process and may go on with it
            match unsafe { libc::fork() } {
                -1 => Err(std::io::Error::last_os_error()),
                pid => Ok((pid, ends)),
            }
        });
        let (pid, (from_program, to_guard)) = match split {
            Ok(s) => s,
            Err(e) => {
                warn!("the meter runs without its guard: {e}");
                default(&signals);
                return how;
            }
        };
        if pid == 0 {
            drop(from_program);
            default(&signals);
            crate::sys::set_nonblocking(to_guard.as_raw_fd());
            let _ = PIPE.set(to_guard);
            return how;
        }
        drop(to_guard);
        let started = Instant::now();
        match watch(pid, from_program, SILENCE, let_go) {
            End::Stopped(code) => std::process::exit(code),
            End::Died(what) => {
                if started.elapsed() >= LASTED {
                    wait = AGAIN.0;
                }
                error!("the program {what}: starting it again in {} s", wait.as_secs());
                pause(wait);
                wait = (wait * 2).min(AGAIN.1);
                how = Some(what);
            }
        }
    }
}

/// How the program ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// By itself or because it was told to, with the exit code to pass on.
    Stopped(i32),
    /// In the middle of its work: what happened, as a sentence goes on after "the program".
    Died(String),
}

/// Until the program `pid` is gone: listens to what it tells, stops it when it falls silent for `silence` or the guard
/// is told to stop, and lets the power relay go with `let_go`, which gets the relays' byte.
fn watch(pid: libc::pid_t, mut pipe: PipeReader, silence: Duration, let_go: impl FnOnce(u8)) -> End {
    let (mut relays, mut heard, mut silent) = (None, Instant::now(), false);
    loop {
        if STOP.load(Ordering::Relaxed) {
            signal(pid, libc::SIGTERM);
            break;
        }
        if relays.is_none() {
            heard = Instant::now();
        }
        if readable(&pipe, silence.saturating_sub(heard.elapsed())) {
            let mut said = [0; 64];
            match pipe.read(&mut said) {
                Ok(0) => break, // its end is shut: the program is gone
                Ok(n) => (relays, heard) = (Some(said[n - 1]), Instant::now()),
                Err(_) => {}
            }
        } else if relays.is_some() && heard.elapsed() >= silence {
            silent = true;
            break;
        }
    }
    let mut status = if silent { None } else { gone(pid, TO_GO) };
    if status.is_none() {
        signal(pid, libc::SIGKILL);
        status = gone(pid, TO_GO);
    }
    // (a program stuck in the kernel is not gone yet, but no longer sets a relay either)
    relays.map(let_go);
    let status = status.or_else(|| gone(pid, Duration::MAX));
    if silent {
        return End::Died("stopped answering".into());
    }
    status.map_or(End::Stopped(1), end)
}

/// What the program's `status` says of its end.
fn end(status: libc::c_int) -> End {
    if libc::WIFEXITED(status) {
        return End::Stopped(libc::WEXITSTATUS(status));
    }
    match libc::WTERMSIG(status) {
        s @ (libc::SIGTERM | libc::SIGINT | libc::SIGHUP) => End::Stopped(128 + s),
        s => End::Died(format!("crashed (signal {s})")),
    }
}

/// Lets the power relay go, the other relays left as the program had them last, `byte`. Always written: the program may
/// have ended between telling a byte and setting it.
fn let_go(byte: u8) {
    match Sysfs595::new_default().and_then(|mut r| r.write_byte(byte & !POWER_RELAY)) {
        Ok(()) if byte & POWER_RELAY != 0 => warn!("the current is off the small shunts: the power relay let go"),
        Ok(()) => {}
        Err(e) => error!("the relays could not be set, the current may still go through the small shunts: {e:?}"),
    }
}

extern "C" fn told_to_stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// `handler` for the signals that stop a program, those that whoever started it had ignored left so: the ones taken.
fn on_stop(handler: libc::sighandler_t) -> Vec<libc::c_int> {
    let mut taken = vec![libc::SIGTERM, libc::SIGINT];
    taken.retain(|&s| {
        // SAFETY: the handler only stores to an atomic
        let ignored = unsafe { libc::signal(s, handler) } == libc::SIG_IGN;
        if ignored {
            // SAFETY: back to what it was
            unsafe { libc::signal(s, libc::SIG_IGN) };
        }
        !ignored
    });
    taken
}

/// `signals` end the process again, as for any program.
fn default(signals: &[libc::c_int]) {
    for &s in signals {
        // SAFETY: the default action, no handler of ours
        unsafe { libc::signal(s, libc::SIG_DFL) };
    }
}

fn signal(pid: libc::pid_t, what: libc::c_int) {
    // SAFETY: plain ints; our own child, not waited for yet, so the number is still its
    unsafe { libc::kill(pid, what) };
}

/// The child's status once it is gone, waited for up to `most`.
fn gone(pid: libc::pid_t, most: Duration) -> Option<libc::c_int> {
    let from = Instant::now();
    let mut status = 0;
    loop {
        // SAFETY: `status` is an int for the call to fill
        match unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } {
            0 if from.elapsed() < most => std::thread::sleep(Duration::from_millis(10)),
            p => return (p == pid).then_some(status),
        }
    }
}

/// Whether `pipe` has something to read, or its other end is shut, within `most`; sooner no on a signal.
fn readable(pipe: &PipeReader, most: Duration) -> bool {
    let mut p = libc::pollfd { fd: pipe.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one pollfd, valid for the call to fill
    unsafe { libc::poll(&mut p, 1, most.as_millis() as libc::c_int + 1) > 0 }
}

/// Waits for `d`; told to stop meanwhile, the guard ends: there is no program to stop.
fn pause(d: Duration) {
    let from = Instant::now();
    while from.elapsed() < d {
        if STOP.load(Ordering::Relaxed) {
            std::process::exit(128 + libc::SIGTERM);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// What the guard makes of a shell that runs `script` with the pipe as its output, and the byte it lets the relay
    /// go from.
    fn of(script: &str) -> (End, Option<u8>) {
        let (from_program, to_guard) = std::io::pipe().unwrap();
        let mut child = Command::new("sh").args(["-c", script]).stdout(to_guard).spawn().unwrap();
        let mut let_go = None;
        let end = watch(child.id() as libc::pid_t, from_program, Duration::from_millis(300), |b| let_go = Some(b));
        // (the guard has waited for it already)
        let _ = child.wait();
        (end, let_go)
    }

    /// A program that ends by itself passes its exit code on, one that is told to stop is not started again; a crash
    /// is, and so is a program that says nothing any more - which is stopped first. The relay goes every time.
    #[test]
    fn a_crash_and_silence_start_the_program_again() {
        let died = |what: &str| End::Died(what.into());
        assert_eq!(of("printf '\\056'; exit 0"), (End::Stopped(0), Some(0x2e)));
        assert_eq!(of("printf '\\056\\006'; exit 3"), (End::Stopped(3), Some(0x06)), "the last byte");
        assert_eq!(of("printf '\\056'; kill -TERM $$"), (End::Stopped(143), Some(0x2e)));
        assert_eq!(of("printf '\\056'; kill -ABRT $$"), (died("crashed (signal 6)"), Some(0x2e)));
        assert_eq!(of("printf '\\056'; kill -KILL $$"), (died("crashed (signal 9)"), Some(0x2e)));
        let from = Instant::now();
        assert_eq!(of("printf '\\056'; exec sleep 60"), (died("stopped answering"), Some(0x2e)));
        assert!(from.elapsed() < Duration::from_secs(5), "stopped, not waited for: {:?}", from.elapsed());
    }

    /// Before the program has set a relay nothing is let go, and silence is no hang: a front end that does not come up
    /// leaves a program that never measures.
    #[test]
    fn without_a_relay_set_silence_is_no_hang() {
        assert_eq!(of("sleep 1; exit 5"), (End::Stopped(5), None));
    }

    /// The relays' byte is told before it is set.
    #[test]
    fn the_program_tells_its_relays() {
        struct Seen(Vec<(u8, u8)>);
        impl Shift595 for Seen {
            fn write_byte(&mut self, byte: u8) -> Result<(), FrontEndError> {
                self.0.push((byte, RELAYS.load(Ordering::Relaxed)));
                Ok(())
            }
        }
        let mut relays = Told(Seen(Vec::new()));
        for byte in [0x2e, 0x06] {
            relays.write_byte(byte).unwrap();
        }
        assert_eq!(relays.0 .0, [(0x2e, 0x2e), (0x06, 0x06)]);
        assert_eq!(0x2e & !POWER_RELAY, 0x26, "the power relay alone let go");
    }
}
