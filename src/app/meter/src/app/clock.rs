// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The time the meter runs on: the system clock, or a simulated one for the test scripts.
//!
//! The display smoothing and the trend work in milliseconds. On the system clock a script's result would depend on how
//! fast the machine runs it; on the simulated clock every measurement takes the same fixed step, and every run gives
//! the same readings and the same pictures.
//!
//! The wall clock is here too ([`Clock::unix_ns`]): UTC inside, as chronyd and the RTC keep it, and local on the
//! screen and in files by the meter's one setting, its offset from UTC ([`Civil`]; no zone database: summer time is a
//! change of the offset by hand). It can be set by hand ([`set_system_clock`]) for a meter that is never on a network.

use std::time::{Duration, Instant};

/// When a simulated clock starts on the wall: 2026-01-15 09:30:00 UTC, a Thursday.
pub const SIM_EPOCH_S: i64 = 1_768_469_400;

#[derive(Clone, Copy, Debug)]
pub enum Clock {
    /// The system's monotonic clock: the running meter and the REPL.
    System,
    /// Time that moves by `step` at each measurement ([`Clock::tick`]): the test scripts. Its wall clock stood at
    /// `wall_ns` (since 1970) when it started.
    Sim { start: Instant, elapsed: Duration, step: Duration, wall_ns: i128 },
}

impl Clock {
    /// A simulated clock that starts now and moves by `step` at each measurement.
    pub fn sim(step: Duration) -> Self {
        Clock::Sim {
            start: Instant::now(),
            elapsed: Duration::ZERO,
            step,
            wall_ns: i128::from(SIM_EPOCH_S) * 1_000_000_000,
        }
    }

    pub fn is_sim(&self) -> bool {
        matches!(self, Clock::Sim { .. })
    }

    /// Puts a simulated clock's wall time at `unix_ns` now (a script that sets the clock, or loses it); the system's
    /// is not this type's to set. False for the system clock.
    pub fn set_sim_wall(&mut self, unix_ns: i128) -> bool {
        match self {
            Clock::System => false,
            Clock::Sim { elapsed, wall_ns, .. } => {
                *wall_ns = unix_ns - elapsed.as_nanos() as i128;
                true
            }
        }
    }

    /// The wall clock has a time: it is not before `built` (seconds since 1970, when this firmware was made) - a
    /// meter whose RTC lost power starts in 1970. A simulated clock is held to its own start instead.
    pub fn is_set(&self, built: i64) -> bool {
        let floor = if self.is_sim() { SIM_EPOCH_S } else { built };
        self.unix_ns() >= i128::from(floor) * 1_000_000_000
    }

    pub fn now(&self) -> Instant {
        match self {
            Clock::System => Instant::now(),
            Clock::Sim { start, elapsed, .. } => *start + *elapsed,
        }
    }

    /// The wall clock: nanoseconds since 1970 (UTC). The system's; a simulated clock's starts at [`SIM_EPOCH_S`] and
    /// moves with it, so a script's pictures and files say the same time in every run.
    pub fn unix_ns(&self) -> i128 {
        match self {
            Clock::System => {
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128)
            }
            Clock::Sim { elapsed, wall_ns, .. } => *wall_ns + elapsed.as_nanos() as i128,
        }
    }

    /// One measurement's time: a simulated clock moves forward by its step; the system clock moves by itself.
    pub fn tick(&mut self) {
        if let Clock::Sim { elapsed, step, .. } = self {
            *elapsed += *step;
        }
    }
}

/// A moment as the calendar and the clock write it. Made from seconds since 1970 with the meter's offset already
/// added ([`Civil::local`]), so its fields are local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 0 Monday .. 6 Sunday
    pub weekday: u32,
}

pub(crate) const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The days from 1970-01-01 to a date of the Gregorian calendar (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (i64::from(month) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The day of the week of a date: 0 Monday .. 6 Sunday (1970-01-01 was a Thursday).
pub fn weekday_of(year: i32, month: u32, day: u32) -> u32 {
    (days_from_civil(year, month, day) + 3).rem_euclid(7) as u32
}

/// The days of a month.
pub fn days_in(year: i32, month: u32) -> u32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

impl Civil {
    /// `unix_s` on the wall clock, `offset_min` minutes east of UTC.
    pub fn local(unix_s: i64, offset_min: i32) -> Civil {
        let t = unix_s + i64::from(offset_min) * 60;
        let (days, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
        // the date of a day count (Howard Hinnant's `civil_from_days`)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Civil {
            year,
            month,
            day,
            hour: (s / 3600) as u32,
            minute: (s / 60 % 60) as u32,
            second: (s % 60) as u32,
            // 1970-01-01 was a Thursday
            weekday: (days + 3).rem_euclid(7) as u32,
        }
    }

    /// The moment this local time is, in seconds since 1970, `offset_min` minutes east of UTC.
    pub fn unix_s(&self, offset_min: i32) -> i64 {
        days_from_civil(self.year, self.month, self.day) * 86_400
            + i64::from(self.hour) * 3600
            + i64::from(self.minute) * 60
            + i64::from(self.second)
            - i64::from(offset_min) * 60
    }

    /// `2026-01-15`
    pub fn date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// `09:30:05`
    pub fn time(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    /// `09:30`
    pub fn hour_minute(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// `Dec`
    pub fn month_short(&self) -> &'static str {
        &MONTHS[(self.month as usize + 11) % 12][..3]
    }

    /// `Thursday, 15 Jan`: today's date as Date & time says it - the weekday, then the date as every screen says it
    pub fn long_date(&self) -> String {
        format!("{}, {}", DAYS[self.weekday as usize % 7], self.day_text(self.year, false))
    }

    /// The date as every screen says it: `21 Dec`, `21 Dec, 15:29` with its time; the year only when it is not
    /// `this_year`: `21 Dec 2025, 15:29`.
    pub fn day_text(&self, this_year: i32, time: bool) -> String {
        let day = day_words(self.year, self.month, self.day, this_year);
        if time {
            format!("{day}, {}", self.hour_minute())
        } else {
            day
        }
    }

    /// `2026-01-15_093005`: a file's name.
    pub fn stamp(&self) -> String {
        format!("{}_{:02}{:02}{:02}", self.date(), self.hour, self.minute, self.second)
    }
}

/// A date as every screen says it: `1 Mar`, `1 Mar 2027` when it is not `this_year`.
pub fn day_words(year: i32, month: u32, day: u32, this_year: i32) -> String {
    let m = &MONTHS[(month as usize + 11) % 12][..3];
    if year == this_year {
        format!("{day} {m}")
    } else {
        format!("{day} {m} {year}")
    }
}

/// A date as typed, `2026-01-15`: the year, the month and the day, if that day is one of the calendar's this century.
pub fn parse_date(text: &str) -> Option<(i32, u32, u32)> {
    let mut parts = text.trim().split('-');
    let (y, m, d) =
        (parts.next()?.parse::<i32>().ok()?, parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
    (parts.next().is_none() && (2000..2100).contains(&y) && (1..=12).contains(&m) && d >= 1 && d <= days_in(y, m))
        .then_some((y, m, d))
}

/// A time of day as typed, `14:05` or `14:05:30`.
pub fn parse_time(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.trim().split(':');
    let (h, m) = (parts.next()?.parse::<u32>().ok()?, parts.next()?.parse::<u32>().ok()?);
    let s = match parts.next() {
        Some(s) => s.parse::<u32>().ok()?,
        None => 0,
    };
    (parts.next().is_none() && h < 24 && m < 60 && s < 60).then_some((h, m, s))
}

/// An offset from UTC as typed - `+2`, `-5:30`, `+02:00`, `0` - in minutes east: a quarter of an hour at the finest,
/// from twelve hours west to fourteen east, as the world's zones lie.
pub fn parse_offset(text: &str) -> Option<i32> {
    let t = text.trim();
    let (sign, rest) = match t.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, t.strip_prefix('+').unwrap_or(t)),
    };
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?),
        None => (rest.parse::<i32>().ok()?, 0),
    };
    let min = sign * (h * 60 + m);
    (h >= 0 && (0..60).contains(&m) && m % 15 == 0 && (-12 * 60..=14 * 60).contains(&min)).then_some(min)
}

/// An offset as the meter writes it: `+02:00`, `-05:30`, `+00:00`.
pub fn offset_text(offset_min: i32) -> String {
    format!("{}{:02}:{:02}", if offset_min < 0 { '-' } else { '+' }, offset_min.abs() / 60, offset_min.abs() % 60)
}

/// Sets the system clock to `unix_s` (UTC) and writes it to the RTC the system starts from, `rtc0` (the RX8010:
/// docs/components/RTC.md), so the time is there after a power cut.
#[cfg(target_os = "linux")]
pub fn set_system_clock(unix_s: i64) -> Result<(), String> {
    use std::os::unix::io::AsRawFd;
    // (the seconds in the field's own width, which is the C library's to say: where it is 32 bits, no later time
    // is set than those hold)
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    if std::mem::size_of_val(&ts.tv_sec) < 8 && unix_s > i64::from(i32::MAX) {
        return Err("the clock: this time is more than it holds".into());
    }
    ts.tv_sec = unix_s as _;
    // SAFETY: `ts` is a valid timespec for the call's duration
    if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &ts) } != 0 {
        return Err(format!("the clock: {}", std::io::Error::last_os_error()));
    }
    // the kernel's struct rtc_time: nine ints, UTC, months from 0 and years from 1900
    #[repr(C)]
    struct RtcTime([libc::c_int; 9]);
    const RTC_SET_TIME: libc::c_ulong = 0x4024_700a;
    let c = Civil::local(unix_s, 0);
    let t = RtcTime([
        c.second as libc::c_int,
        c.minute as libc::c_int,
        c.hour as libc::c_int,
        c.day as libc::c_int,
        c.month as libc::c_int - 1,
        c.year - 1900,
        0,
        0,
        0,
    ]);
    let rtc = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/rtc0")
        .map_err(|e| format!("the clock is set, its RTC is not: /dev/rtc0: {e}"))?;
    // SAFETY: the driver reads one struct rtc_time through the pointer, which is valid for the call
    if unsafe { libc::ioctl(rtc.as_raw_fd(), RTC_SET_TIME as _, &t as *const RtcTime) } != 0 {
        return Err(format!("the clock is set, its RTC is not: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// No system clock of ours off the meter.
#[cfg(not(target_os = "linux"))]
pub fn set_system_clock(_unix_s: i64) -> Result<(), String> {
    Err("the clock: only on the meter".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_simulated_clock_moves_one_step_per_tick() {
        let mut c = Clock::sim(Duration::from_millis(100));
        let t0 = c.now();
        assert_eq!(c.now(), t0);
        c.tick();
        c.tick();
        assert_eq!(c.now().duration_since(t0), Duration::from_millis(200));
    }

    #[test]
    fn a_simulated_clock_tells_the_same_time_of_day_in_every_run() {
        let mut c = Clock::sim(Duration::from_millis(500));
        assert_eq!(c.unix_ns(), i128::from(SIM_EPOCH_S) * 1_000_000_000);
        assert_eq!(SIM_EPOCH_S % 86_400, 9 * 3600 + 30 * 60, "half past nine");
        assert_eq!((SIM_EPOCH_S / 86_400 + 4) % 7, 4, "a Thursday (1970 began on one)");
        c.tick();
        assert_eq!(c.unix_ns(), i128::from(SIM_EPOCH_S) * 1_000_000_000 + 500_000_000);
        assert!(Clock::System.unix_ns() > i128::from(SIM_EPOCH_S) * 1_000_000_000 - 86_400 * 400 * 1_000_000_000);
        // set by a script, and lost: it tells that time from then on
        assert!(c.is_set(0) && c.is_sim() && !Clock::System.is_sim());
        assert!(c.set_sim_wall(5_000_000_000));
        c.tick();
        assert_eq!(c.unix_ns(), 5_500_000_000);
        assert!(!c.is_set(0), "before its own start: not set");
        assert!(!Clock::System.set_sim_wall(0));
        // the system's is held to when the firmware was made
        assert!(Clock::System.is_set(SIM_EPOCH_S - 86_400 * 400) && !Clock::System.is_set(i64::MAX / 2_000_000_000));
    }

    #[test]
    fn the_calendar_goes_there_and_back() {
        let c = Civil::local(SIM_EPOCH_S, 0);
        assert_eq!((c.year, c.month, c.day, c.hour, c.minute, c.second, c.weekday), (2026, 1, 15, 9, 30, 0, 3));
        assert_eq!((c.date(), c.time(), c.hour_minute()), ("2026-01-15".into(), "09:30:00".into(), "09:30".into()));
        assert_eq!((c.long_date(), c.stamp()), ("Thursday, 15 Jan".into(), "2026-01-15_093000".into()));
        assert_eq!(c.unix_s(0), SIM_EPOCH_S);
        // local: two hours east is two hours later on the clock, and the same moment
        let east = Civil::local(SIM_EPOCH_S, 120);
        assert_eq!((east.hour, east.unix_s(120)), (11, SIM_EPOCH_S));
        // across midnight and the year, west of UTC
        let eve = Civil::local(1_767_225_600 + 3600, -5 * 60 - 30);
        assert_eq!(
            (eve.date(), eve.time(), eve.weekday),
            ("2025-12-31".into(), "19:30:00".into(), 2),
            "1 January 2026 01:00 UTC"
        );
        // every day of forty years, and the leap days among them
        let mut day = days_from_civil(2000, 1, 1);
        for year in 2000..2040 {
            for month in 1..=12 {
                for d in 1..=days_in(year, month) {
                    let c = Civil::local(day * 86_400 + 43_200, 0);
                    assert_eq!((c.year, c.month, c.day), (year, month, d));
                    assert_eq!(c.unix_s(0), day * 86_400 + 43_200);
                    day += 1;
                }
            }
        }
        assert_eq!((days_in(2024, 2), days_in(2026, 2), days_in(2000, 2), days_in(2100, 2)), (29, 28, 29, 28));
        assert_eq!(Civil::local(0, 0).weekday, 3, "1970 began on a Thursday");
    }

    #[test]
    fn what_is_typed_for_the_clock_is_read_strictly() {
        assert_eq!(parse_date("2026-03-01"), Some((2026, 3, 1)));
        assert_eq!(parse_date(" 2024-2-29 "), Some((2024, 2, 29)));
        for bad in [
            "2026-02-29",
            "2026-13-01",
            "2026-00-10",
            "1999-01-01",
            "2026-01",
            "2026-01-15-3",
            "15-01-2026",
            "",
            "2026.01.15",
        ] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
        assert_eq!(parse_time("14:05"), Some((14, 5, 0)));
        assert_eq!(parse_time("0:00:59"), Some((0, 0, 59)));
        for bad in ["24:00", "12:60", "12:00:60", "12", "12:00:00:00", "", "1405"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert_eq!(
            [parse_offset("+2"), parse_offset("-5:30"), parse_offset("+02:00"), parse_offset("0"), parse_offset("14")],
            [Some(120), Some(-330), Some(120), Some(0), Some(840)]
        );
        for bad in ["+2:10", "-13", "+15", "2:60", "", "+", "east", "--2"] {
            assert_eq!(parse_offset(bad), None, "{bad}");
        }
        assert_eq!([offset_text(120), offset_text(-330), offset_text(0)], ["+02:00", "-05:30", "+00:00"]);
        for min in (-720..=840).step_by(15) {
            assert_eq!(parse_offset(&offset_text(min)), Some(min));
        }
    }
}
