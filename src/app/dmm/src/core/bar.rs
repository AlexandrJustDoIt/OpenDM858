// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The bargraph's value: the conversions as they come, faster than the readings made of them, for a screen that takes
//! one a frame. A reading is an overload when any conversion of its block is (an open probe in continuity), so a
//! contact shorter than two blocks never makes a reading the bar could show - while the beeper, hearing each
//! conversion, sounds. Between two takes the slot keeps the conversion to show: the newest, but a value over an
//! overload, and in continuity the lowest - a contact the beeper heard shows on the bar at the next frame, however
//! short it was.

use std::sync::Mutex;

use crate::settings::Function;

/// A conversion for the bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub function: Function,
    /// the range it was taken on
    pub range: u8,
    /// the value in SI units, as converted (no calculation)
    pub value: f64,
    /// over the range, saturated, or no number
    pub overload: bool,
}

/// The conversion to show at the next frame; the core's thread offers, the screen takes.
#[derive(Debug, Default)]
pub struct BarSlot(Mutex<Option<Bar>>);

impl BarSlot {
    /// A conversion the acquisition took.
    pub fn offer(&self, new: Bar) {
        let mut slot = self.lock();
        if !slot.is_some_and(|old| keeps(old, new)) {
            *slot = Some(new);
        }
    }

    /// The conversion to show since the last take.
    pub fn take(&self) -> Option<Bar> {
        self.lock().take()
    }

    /// Nothing to show: another function.
    pub fn clear(&self) {
        *self.lock() = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Bar>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// `old` stays in the slot over `new`: a value over an overload; in continuity the lower.
fn keeps(old: Bar, new: Bar) -> bool {
    if old.function != new.function {
        return false;
    }
    if new.overload {
        return !old.overload;
    }
    !old.overload && new.function == Function::Cont && old.value <= new.value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(function: Function, value: f64, overload: bool) -> Bar {
        Bar { function, range: 0, value, overload }
    }

    #[test]
    fn the_newest_conversion_is_shown() {
        let s = BarSlot::default();
        s.offer(bar(Function::Dcv, 1.0, false));
        s.offer(bar(Function::Dcv, -2.0, false));
        assert_eq!(s.take(), Some(bar(Function::Dcv, -2.0, false)));
        assert_eq!(s.take(), None, "taken");
    }

    #[test]
    fn a_value_between_overloads_is_not_lost() {
        let s = BarSlot::default();
        s.offer(bar(Function::Cont, f64::INFINITY, true));
        s.offer(bar(Function::Cont, 3.1, false));
        s.offer(bar(Function::Cont, f64::INFINITY, true));
        s.offer(bar(Function::Cont, f64::INFINITY, true));
        assert_eq!(s.take(), Some(bar(Function::Cont, 3.1, false)));
        s.offer(bar(Function::Cont, f64::INFINITY, true));
        assert_eq!(s.take().map(|b| b.overload), Some(true), "only overloads since: an overload");
    }

    #[test]
    fn continuity_shows_its_lowest_conversion() {
        let s = BarSlot::default();
        for v in [800.0, 350.0, 2.0, 1.5, 40.0, 900.0] {
            s.offer(bar(Function::Cont, v, false));
        }
        assert_eq!(s.take().map(|b| b.value), Some(1.5));
        // elsewhere the newest
        for v in [0.8, 0.35, 0.002] {
            s.offer(bar(Function::Dcv, v, false));
        }
        s.offer(bar(Function::Dcv, 0.9, false));
        assert_eq!(s.take().map(|b| b.value), Some(0.9));
    }

    #[test]
    fn another_function_replaces_what_is_kept() {
        let s = BarSlot::default();
        s.offer(bar(Function::Cont, 1.0, false));
        s.offer(bar(Function::Dcv, 5.0, true));
        assert_eq!(s.take(), Some(bar(Function::Dcv, 5.0, true)));
        s.offer(bar(Function::Cont, 1.0, false));
        s.clear();
        assert_eq!(s.take(), None);
    }
}
