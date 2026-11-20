// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Display backlight brightness control via `/dev/disp` (stock-compatible).
//!
//! Stock `CBrightness::BrightnessSet(int percent)` on DM858:
//! - scales `percent` (1..100) to backlight value: `v = clamp(percent * 2.5, 5.0, 255.0)`
//! - opens `/dev/disp` (O_RDWR) and issues `ioctl(fd, 0x00000102, &args)`
//!   where `args` is a 4-word array: `[0, v as u32, 0, 0]` (screen/arg0 = 0)
//! - closes fd
//!
//! This matches captures of stock `blueDamsel` during touchscreen brightness changes
//! (100→1→100, ~5–11% steps) which produced repeated `/dev/disp` ioctls `_IOC(0,0x01,0x02,0x00)`.

/// Stock-equivalent scaling: percent (typically 1..100) -> backlight raw value (5..250 for 2..100, min 5).
pub fn scale_percent(percent: i32) -> u32 {
    let v = (percent as f64) * 2.5;
    let v = if v < 5.0 { 5.0 } else if v > 255.0 { 255.0 } else { v };
    v as u32
}

/// Apply display brightness (1..100 percent) using stock-like `/dev/disp` ioctl 0x102.
/// Best-effort: returns Err if `/dev/disp` is unavailable or ioctl fails.
#[cfg(target_os = "linux")]
pub fn set_brightness_percent(percent: i32) -> std::io::Result<()> {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;

    let val = scale_percent(percent);
    // Stock passes pointer to 4 unsigned-long/32-bit args on stack: [0, brightness, ?, ?/canary].
    // Use 4 u32 words; args[0]=0, args[1]=brightness value.
    let mut args: [libc::c_ulong; 4] = [0, val as libc::c_ulong, 0, 0];
    let f = OpenOptions::new().read(true).write(true).open("/dev/disp")?;
    let fd = f.as_raw_fd();
    const DISP_IOCTL_SET_BRIGHTNESS: libc::c_ulong = 0x0000_0102;
    let ret = unsafe { libc::ioctl(fd, DISP_IOCTL_SET_BRIGHTNESS as _, &mut args as *mut _ as *mut libc::c_void) };
    if ret < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
pub fn set_brightness_percent(_percent: i32) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "brightness control is only supported on Linux"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_matches_stock() {
        assert_eq!(scale_percent(1), 5);
        assert_eq!(scale_percent(2), 5);
        assert_eq!(scale_percent(10), 25);
        assert_eq!(scale_percent(50), 125);
        assert_eq!(scale_percent(100), 250);
        assert_eq!(scale_percent(120), 255);
        assert_eq!(scale_percent(0), 5);
    }
}
