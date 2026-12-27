// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The calls to the kernel the meter makes in several places and std does not offer, each a safe function: a
//! descriptor made non-blocking and read without waiting, the clocks (a device's, a thread's), the CPU used, and the
//! room on a filesystem. The device-specific calls (the display's, the touch screen's, the buzzer's ioctls) stay with
//! their devices, each with what makes it sound.

use std::os::fd::RawFd;
use std::path::Path;
use std::time::Duration;

/// Has reads and writes of `fd` return at once rather than wait.
pub fn set_nonblocking(fd: RawFd) {
    // SAFETY: fcntl's F_GETFL and F_SETFL take and give flags as plain ints; a descriptor that is not open only
    // makes them fail, which leaves things as they were.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

/// What `fd` has to read now, into `buf`: the bytes read, 0 when there are none (nothing waiting, the end, an
/// error).
pub fn read_now(fd: RawFd, buf: &mut [u8]) -> usize {
    // SAFETY: the kernel writes at most `buf.len()` bytes into `buf`, which is valid and exclusively borrowed for
    // the call.
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
    usize::try_from(n).unwrap_or(0)
}

/// The time on `clock` now (a device's stamps, CLOCK_MONOTONIC, a thread's CPU time).
pub fn clock_now(clock: libc::clockid_t) -> Duration {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `ts` is a valid timespec for the call to fill; an unknown clock leaves it at zero.
    unsafe { libc::clock_gettime(clock, &mut ts) };
    Duration::new(u64::try_from(ts.tv_sec).unwrap_or(0), u32::try_from(ts.tv_nsec).unwrap_or(0).min(999_999_999))
}

/// The CPU time the calling thread has used.
pub fn thread_cpu() -> Duration {
    clock_now(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// The kernel's account of `who` (RUSAGE_SELF, RUSAGE_THREAD).
fn rusage(who: libc::c_int) -> libc::rusage {
    // SAFETY: rusage is plain data, all zero a valid value of it; the call fills it.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `ru` is a valid rusage for the call to fill.
    unsafe { libc::getrusage(who, &mut ru) };
    ru
}

/// The calling thread's context switches so far: voluntary (it waited) and forced (it was preempted), in the
/// kernel's own counters (a C `long`: they wrap on 32-bit, so take differences with `wrapping_sub`).
pub fn thread_switches() -> (libc::c_long, libc::c_long) {
    let ru = rusage(libc::RUSAGE_THREAD);
    (ru.ru_nvcsw, ru.ru_nivcsw)
}

/// The CPU time this process has used, user and system.
pub fn cpu_time() -> Duration {
    let ru = rusage(libc::RUSAGE_SELF);
    let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    tv(ru.ru_utime) + tv(ru.ru_stime)
}

/// The free and the total bytes of the filesystem at `path` (free: what an unprivileged writer may still use).
pub fn room(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs is plain data, all zero a valid value of it; the call fills it.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a C string and `st` a statvfs, both valid for the call.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let block = st.f_frsize as u64;
    Some((st.f_bavail as u64 * block, st.f_blocks as u64 * block))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clocks_run_and_a_filesystem_has_room() {
        let a = clock_now(libc::CLOCK_MONOTONIC);
        let b = clock_now(libc::CLOCK_MONOTONIC);
        assert!(b >= a && a > Duration::ZERO);
        let (free, total) = room(Path::new("/")).expect("the root's room");
        assert!(total > 0 && free <= total);
        assert_eq!(room(Path::new("/no/such/place")), None);
    }
}
