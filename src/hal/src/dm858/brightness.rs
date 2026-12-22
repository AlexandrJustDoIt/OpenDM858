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
//!
//! On the OpenDM858 kernel the backlight is PWM0 under the mainline `pwm-backlight` driver
//! (`/sys/class/backlight/backlight`), and `/dev/disp` must be left alone: the BSP display driver
//! there has no PWM of its own, so its brightness ioctl only makes the display engine darken the
//! picture (its "smart backlight") - the screen goes black while the backlight stays as it was.
//!
//! The backlight itself goes dark near full duty: on the unit 98 % lights the panel and 99.9 % and
//! 100 % do not (2026-12-09, PWM0 at 25 kHz written by hand: 941, 959 and 960 active cycles of
//! 960). The stock firmware never goes past 98 % either (its 250 of 255, plus one, over 256). Since
//! `pwm-backlight` always runs its top level at 100 %, the levels stop below it ([`level_for`]).

/// Stock-equivalent scaling: percent (typically 1..100) -> backlight raw value (5..250 for 2..100, min 5).
pub fn scale_percent(percent: i32) -> u32 {
    let v = (percent as f64) * 2.5;
    let v = v.clamp(5.0, 255.0);
    v as u32
}

/// The highest backlight duty that lights the panel, in percent (see the module notes).
pub const MAX_DUTY_PERCENT: u32 = 98;

/// The level of a `pwm-backlight` with levels 0..=`max` (level `n` is `n`/`max` duty) for
/// `percent`: 100 is the highest level at or below [`MAX_DUTY_PERCENT`], and the levels in between
/// are rounded; never 0, which switches the backlight off.
pub fn level_for(percent: i32, max: u32) -> u32 {
    let top = (max * MAX_DUTY_PERCENT / 100).max(1);
    let level = (percent.clamp(0, 100) as u32 * top + 50) / 100;
    level.clamp(1, top)
}

/// Apply display brightness (1..100 percent): on the backlight `pwm-backlight` drives when the
/// kernel has one, else with the stock `/dev/disp` ioctl 0x102.
/// Best-effort: returns Err if neither is there or the write fails.
#[cfg(target_os = "linux")]
pub fn set_brightness_percent(percent: i32) -> std::io::Result<()> {
    match pwm_backlight() {
        Some(dir) => {
            let max: u32 = std::fs::read_to_string(dir.join("max_brightness"))?
                .trim()
                .parse()
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            std::fs::write(dir.join("brightness"), level_for(percent, max).to_string())
        }
        None => set_disp_brightness(percent),
    }
}

/// `/sys/class/backlight/<name>` of the backlight the `pwm-backlight` driver drives, if any.
#[cfg(target_os = "linux")]
fn pwm_backlight() -> Option<std::path::PathBuf> {
    let driven_by_pwm = |dir: &std::path::Path| {
        std::fs::read_link(dir.join("device/driver")).is_ok_and(|d| d.file_name().is_some_and(|n| n == "pwm-backlight"))
    };
    std::fs::read_dir("/sys/class/backlight").ok()?.flatten().map(|e| e.path()).find(|p| driven_by_pwm(p))
}

/// The stock kernel's way: `/dev/disp` ioctl 0x102 with the stock scaling.
#[cfg(target_os = "linux")]
fn set_disp_brightness(percent: i32) -> std::io::Result<()> {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;

    let val = scale_percent(percent);
    // Stock passes pointer to 4 unsigned-long/32-bit args on stack: [0, brightness, ?, ?/canary].
    // Use 4 u32 words; args[0]=0, args[1]=brightness value.
    let mut args: [libc::c_ulong; 4] = [0, val as libc::c_ulong, 0, 0];
    let f = OpenOptions::new().read(true).write(true).open("/dev/disp")?;
    let fd = f.as_raw_fd();
    const DISP_IOCTL_SET_BRIGHTNESS: libc::c_ulong = 0x0000_0102;
    // SAFETY: the disp driver copies at most four unsigned longs from the pointer; `args` holds four, valid for the
    // call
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

    #[test]
    fn a_level_stays_between_dark_and_too_bright() {
        // the board's eleven levels (0..=10): 100 % is level 9 (90 % duty), not 10 (100 %, dark)
        assert_eq!(level_for(100, 10), 9);
        assert_eq!(level_for(250, 10), 9);
        assert_eq!(level_for(50, 10), 5);
        assert_eq!(level_for(1, 10), 1);
        assert_eq!(level_for(0, 10), 1);
        // finer levels reach 98 %
        assert_eq!(level_for(100, 100), 98);
        assert_eq!(level_for(100, 255), 249);
        assert_eq!(level_for(50, 255), 125);
        for max in [1, 2, 10, 100, 255] {
            for p in 0..=100 {
                let l = level_for(p, max);
                assert!(l >= 1 && l <= max, "{p} % of {max}: {l}");
                assert!(max < 2 || l * 100 <= max * MAX_DUTY_PERCENT, "{p} % of {max}: {l}");
            }
        }
    }
}
