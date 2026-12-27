// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The date's and the time's pickers (Settings > Date & time), as the design has them (design/demo/pickers.js): a
//! popup each over the settings - at its left what is set and its value large, the picker at its right, TYPE at its
//! foot's left (the keyboard, for a value typed), CANCEL and OK at its right. OK sets the clock; CANCEL, or a touch
//! outside the popup, leaves it.
//!
//! The date: a month's calendar, Monday first - today ringed, the picked day filled. The arrows step a month; the
//! month's name opens its year's months (the arrows then step a year), and a month there goes back to its days. The
//! years the clock takes: 2024, before the meter was made, to 2099.
//!
//! The time: a clock's dial of 24 hours - 1 to 12 on its outer ring, 00 and 13 to 23 on its inner one. A touch or a
//! drag picks the hour, and lifting the finger turns the dial to the minutes: 00 to 55 marked, every minute between
//! picked by where the finger is. The hour and the minute at the left are buttons: either brings its dial back.

use super::clock::{days_in, weekday_of, Civil};
use super::overlay::Overlay;
use super::App;
use crate::keyboard::KbTarget;

pub const FIRST_YEAR: i32 = 2024;
pub const LAST_YEAR: i32 = 2099;
/// The dial: its diameter; its outer ring's radius and its inner one's, to the labels' middles.
pub const DIAL: f32 = 288.0;
pub const OUTER: f32 = 116.0;
pub const INNER: f32 = 76.0;

/// The date picker: the day picked, the month on view, and whether the view is its year's months.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatePick {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub view_year: i32,
    pub view_month: u32,
    pub months: bool,
}

/// The time picker: the hour and the minute picked, and whether the dial shows the minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimePick {
    pub hour: u32,
    pub minute: u32,
    pub minutes: bool,
}

/// What a touch on a picker asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The date's: a day of the month on view; a month of the year on view; a month (or a year) back or on; the view
    /// between the month's days and the year's months.
    Day(u32),
    Month(u32),
    Step(i32),
    View,
    /// The time's: the hours' dial or the minutes'; a finger on the dial, from its middle (`lift`: it left it).
    Dial(bool),
    At {
        x: i16,
        y: i16,
        lift: bool,
    },
    /// The keyboard instead (TYPE), the clock set (OK), or left as it is (CANCEL).
    Type,
    Ok,
    Cancel,
}

impl DatePick {
    /// The picker on `c`'s day (a year outside those the clock takes: the nearest of them).
    pub fn on(c: &Civil) -> Self {
        let year = c.year.clamp(FIRST_YEAR, LAST_YEAR);
        let day = c.day.min(days_in(year, c.month));
        Self { year, month: c.month, day, view_year: year, view_month: c.month, months: false }
    }

    fn step(&mut self, by: i32) {
        if self.months {
            self.view_year = (self.view_year + by).clamp(FIRST_YEAR, LAST_YEAR);
        } else {
            let k = (self.view_year * 12 + self.view_month as i32 - 1 + by).clamp(FIRST_YEAR * 12, LAST_YEAR * 12 + 11);
            self.view_year = k.div_euclid(12);
            self.view_month = k.rem_euclid(12) as u32 + 1;
        }
    }

    /// Whether the arrows can go back, and on.
    pub fn can_step(&self) -> (bool, bool) {
        if self.months {
            (self.view_year > FIRST_YEAR, self.view_year < LAST_YEAR)
        } else {
            let k = self.view_year * 12 + self.view_month as i32 - 1;
            (k > FIRST_YEAR * 12, k < LAST_YEAR * 12 + 11)
        }
    }

    /// The month on view as its grid shows it: 42 places, a week a row, Monday first; a day's number in its place, 0
    /// where there is none.
    pub fn grid(&self) -> [u32; 42] {
        let first = weekday_of(self.view_year, self.view_month, 1) as usize;
        let mut g = [0u32; 42];
        for d in 0..days_in(self.view_year, self.view_month) as usize {
            g[first + d] = d as u32 + 1;
        }
        g
    }
}

impl TimePick {
    /// A finger on the dial at (`x`, `y`) from its middle: the hour there (the inner ring's where the finger is
    /// nearer the middle than halfway between the rings), or the minute.
    fn at(&mut self, x: f32, y: f32) {
        let deg = (x.atan2(-y).to_degrees() + 360.0) % 360.0;
        if self.minutes {
            self.minute = (deg / 6.0).round() as u32 % 60;
        } else {
            let i = (deg / 30.0).round() as u32 % 12;
            let inner = x.hypot(y) < (OUTER + INNER) / 2.0;
            self.hour = match (inner, i) {
                (true, 0) => 0,
                (true, i) => i + 12,
                (false, 0) => 12,
                (false, i) => i,
            };
        }
    }

    /// Where the picked value sits on the dial, from its middle: (x, y), y down.
    pub fn place(&self) -> (f32, f32) {
        let (r, deg) = if self.minutes {
            (OUTER, self.minute as f32 * 6.0)
        } else {
            (if self.hour == 0 || self.hour > 12 { INNER } else { OUTER }, (self.hour % 12) as f32 * 30.0)
        };
        let a = deg.to_radians();
        (r * a.sin(), -r * a.cos())
    }
}

impl App {
    /// The date picker, when it is open.
    pub fn date_pick(&self) -> Option<DatePick> {
        self.overlays.iter().rev().find_map(|o| match o {
            Overlay::DatePick(p) => Some(*p),
            _ => None,
        })
    }

    /// The time picker, when it is open.
    pub fn time_pick(&self) -> Option<TimePick> {
        self.overlays.iter().rev().find_map(|o| match o {
            Overlay::TimePick(p) => Some(*p),
            _ => None,
        })
    }

    /// Opens the date picker on the clock's day (a clock that lost its time: the day this firmware was made).
    pub(super) fn date_pick_open(&mut self) {
        let at = if self.clock_is_set() { self.local() } else { Civil::local(self.clock_floor(), self.utc_offset_min) };
        self.push_overlay(Overlay::DatePick(DatePick::on(&at)));
    }

    /// Opens the time picker on the clock's time (a clock that lost its time: noon), the hours' dial.
    pub(super) fn time_pick_open(&mut self) {
        let (hour, minute) = if self.clock_is_set() { (self.local().hour, self.local().minute) } else { (12, 0) };
        self.push_overlay(Overlay::TimePick(TimePick { hour, minute, minutes: false }));
    }

    /// A touch on the picker that is open.
    pub(super) fn pick(&mut self, p: Pick) -> Result<(), String> {
        let close = |app: &mut App| app.overlays.retain(|o| !matches!(o, Overlay::DatePick(_) | Overlay::TimePick(_)));
        if let Some(mut d) = self.date_pick() {
            match p {
                Pick::Day(n) if (1..=days_in(d.view_year, d.view_month)).contains(&n) => {
                    (d.year, d.month, d.day) = (d.view_year, d.view_month, n);
                }
                Pick::Month(m) if (1..=12).contains(&m) => (d.view_month, d.months) = (m, false),
                Pick::Step(by) => d.step(by),
                Pick::View => d.months = !d.months,
                Pick::Type => {
                    close(self);
                    return self.apply(super::Action::KbOpen(KbTarget::Date));
                }
                Pick::Ok => {
                    close(self);
                    return self.set_clock(Civil { year: d.year, month: d.month, day: d.day, ..self.local() });
                }
                Pick::Cancel => close(self),
                _ => {}
            }
            self.overlays.iter_mut().for_each(|o| {
                if let Overlay::DatePick(x) = o {
                    *x = d;
                }
            });
        } else if let Some(mut t) = self.time_pick() {
            match p {
                Pick::Dial(minutes) => t.minutes = minutes,
                Pick::At { x, y, lift } => {
                    t.at(f32::from(x), f32::from(y));
                    // (lifting the finger from the hours: the minutes)
                    if lift && !t.minutes {
                        t.minutes = true;
                    }
                }
                Pick::Type => {
                    close(self);
                    return self.apply(super::Action::KbOpen(KbTarget::Time));
                }
                Pick::Ok => {
                    close(self);
                    return self.set_time_of_day(t.hour, t.minute, 0);
                }
                Pick::Cancel => close(self),
                _ => {}
            }
            self.overlays.iter_mut().for_each(|o| {
                if let Overlay::TimePick(x) = o {
                    *x = t;
                }
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_month_lies_monday_first() {
        // December 2026 starts on a Tuesday; it has 31 days
        let d = DatePick { year: 2026, month: 12, day: 21, view_year: 2026, view_month: 12, months: false };
        let g = d.grid();
        assert_eq!((g[0], g[1], g[31]), (0, 1, 31));
        assert_eq!(g[32], 0);
    }

    #[test]
    fn the_arrows_stop_at_the_years_the_clock_takes() {
        let mut d = DatePick { year: 2024, month: 1, day: 1, view_year: 2024, view_month: 1, months: false };
        assert_eq!(d.can_step(), (false, true));
        d.step(-1);
        assert_eq!((d.view_year, d.view_month), (2024, 1));
        d.step(13);
        assert_eq!((d.view_year, d.view_month), (2025, 2));
        d.months = true;
        d.step(100);
        assert_eq!(d.view_year, LAST_YEAR);
    }

    #[test]
    fn the_dial_reads_the_finger() {
        let mut t = TimePick { hour: 0, minute: 0, minutes: false };
        // 3 o'clock on the outer ring, then on the inner one
        t.at(OUTER, 0.0);
        assert_eq!(t.hour, 3);
        t.at(INNER, 0.0);
        assert_eq!(t.hour, 15);
        // the top: 12 outside, 00 inside
        t.at(0.0, -OUTER);
        assert_eq!(t.hour, 12);
        t.at(0.0, -INNER);
        assert_eq!(t.hour, 0);
        // the minutes: 47 is at 282 degrees
        t.minutes = true;
        let a = 282f32.to_radians();
        t.at(OUTER * a.sin(), -OUTER * a.cos());
        assert_eq!(t.minute, 47);
        let (x, y) = t.place();
        assert!((x - OUTER * a.sin()).abs() < 0.01 && (y + OUTER * a.cos()).abs() < 0.01);
    }
}
