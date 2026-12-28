// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Overload and autorange from one table. A range overloads above its full scale times the smaller of its documented
//! overrange and its converter's ceiling; autorange moves up when a reading overloads (straight to the smallest range
//! that fits it) and down when the reading fits a smaller range. "Fits" is the full scale, or 90 % of the overload
//! point where that is lower (ranges without overrange), so a reading that made autorange move up never makes it move
//! back down: there is no range a reading bounces between. Like Keysight's 120 % / 10 % on decade ranges.

use opendm858_hal::dm858::range;

use crate::settings::{Function, Rate};

/// The ranges a function has (0 for those with a fixed range).
pub fn count(f: Function) -> u8 {
    range::range_count(f.wire()) as u8
}

/// A range's full scale in base units.
pub fn full_scale(f: Function, r: u8) -> f64 {
    range::full_scale(f.wire(), r as i8)
}

/// The full scale of a reading of `f` on range `r`: a power range's watts (hal::dm858::range::reading_full_scale).
pub fn reading_full_scale(f: Function, r: u8) -> f64 {
    range::reading_full_scale(f.wire(), r as i8)
}

/// One count of the read-out on range `r` at `rate`: the range's decade over the counts of the digits it shows, so a
/// range that is not a power of ten takes the decade above it (docs/resolution.md). Continuity and the diode read
/// their fixed 1 kOhm and 2 V; not a number where a function has no range to count on (the counters, a sensor).
pub fn resolution(f: Function, r: u8, rate: Rate) -> f64 {
    let fs = match f {
        Function::Cont => 1000.0,
        Function::Diode => 2.0,
        Function::Freq | Function::Period | Function::Sensor => return f64::NAN,
        _ => reading_full_scale(f, r),
    };
    if fs <= 0.0 {
        return f64::NAN;
    }
    let decade = (fs.log10() - 1e-9).ceil() as i32;
    let counts = i32::from(rate.shown_halves(f).saturating_sub(1) / 2);
    10f64.powi(decade - counts)
}

/// Where range `r`'s readings overload, in their own unit: the overload point; the power functions' in watts, where
/// their amps overload at the volts' 40 V (their range is the amps').
pub fn reading_overload_at(f: Function, r: u8) -> f64 {
    if f.is_power() {
        reading_full_scale(f, r) * range::overrange(f.wire(), r as i8)
    } else {
        overload_at(f, r)
    }
}

/// The most a limit or a null of `f` takes, either way (with REL on a limit is a difference): a fifth past its largest
/// reading. A user's sensor reads in a unit of its own: any number.
pub fn limit_to(f: Function) -> f64 {
    let most = match f {
        Function::Freq => 1e6,
        Function::Period => 1.0,
        Function::Cont => 1000.0,
        Function::Diode => 2.0,
        Function::Sensor => 1e9,
        _ => reading_full_scale(f, auto_top(f)),
    };
    1.2 * most
}

/// The reading above which range `r` overloads. Continuity, diode and sensor have no range table and the counters'
/// range is the input amplitude, not the reading: none of them has an overload point on the reading, the front end
/// flags theirs.
pub fn overload_at(f: Function, r: u8) -> f64 {
    if count(f) == 0 || matches!(f, Function::Freq | Function::Period) {
        return f64::INFINITY;
    }
    let w = f.wire();
    full_scale(f, r) * range::overrange(w, r as i8).min(range::ceiling(w, r as i8))
}

/// The largest reading range `r` takes when autorange moves down to it.
pub fn fit(f: Function, r: u8) -> f64 {
    full_scale(f, r).min(0.9 * overload_at(f, r))
}

/// A reading of `v` overloads range `r`.
pub fn overloads(f: Function, r: u8, v: f64) -> bool {
    v.is_nan() || v.abs() > overload_at(f, r)
}

/// The reading a range set by hand shows up to: where its converter is measured linear past its overload point - the
/// DC volt ranges to 10 V to 140 % (`range::shown_to`) - else its overload point. Autorange keeps to the overload
/// point; between the two a reading is outside the data sheet.
pub fn shown_to(f: Function, r: u8) -> f64 {
    if count(f) == 0 || matches!(f, Function::Freq | Function::Period) {
        return f64::INFINITY;
    }
    full_scale(f, r) * range::shown_to(f.wire(), r as i8)
}

/// A reading of `v` is past what range `r` shows, set by hand (`shown_to`).
pub fn overloads_shown(f: Function, r: u8, v: f64) -> bool {
    v.is_nan() || v.abs() > shown_to(f, r)
}

/// How much of a converter's end the peaks may take for autorange to go down to a range: they may grow.
pub const PEAK_ROOM: f64 = 0.8;

/// The lowest range whose converter takes a current that goes `peak` from zero, with room to spare; 0 for a conversion
/// without one.
pub fn takes(f: Function, peak: Option<f64>) -> u8 {
    let top = auto_top(f);
    let fits = |r: u8, p: f64| p <= PEAK_ROOM * range::peak_to(f.wire(), r as i8);
    peak.map_or(0, |p| (0..top).find(|&r| fits(r, p)).unwrap_or(top))
}

/// The lowest current range on the 9 mOhm shunt, which takes all the jack does; under it the small shunts.
pub const BIG_SHUNT: u8 = 4;

/// The highest range autorange takes: a function's top - for the current functions and power the range a search starts
/// on, so a large current never meets the small shunts.
pub fn auto_top(f: Function) -> u8 {
    count(f).saturating_sub(1)
}

/// The range autorange moves to from `r` after a reading of `v` there (`saturated`: the converter's code was at its
/// rail, so the value says only "too much"). Frequency and period stay: theirs is the input's amplitude, not the
/// reading, and the front end says when to leave it (`ConvFlags::RANGE_UP`, `RANGE_DOWN`).
pub fn autorange(f: Function, r: u8, v: f64, saturated: bool) -> u8 {
    let n = count(f);
    if n <= 1 {
        return 0;
    }
    let top = auto_top(f);
    let r = r.min(top);
    if matches!(f, Function::Freq | Function::Period) {
        return r;
    }
    let a = v.abs();
    if saturated || !a.is_finite() {
        return (r + 1).min(top);
    }
    if a > overload_at(f, r) {
        return (r + 1..=top).find(|&i| a <= fit(f, i)).unwrap_or(top);
    }
    (0..=r).find(|&i| a <= fit(f, i)).unwrap_or(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGED: [Function; 8] = [
        Function::Dcv,
        Function::Acv,
        Function::Dci,
        Function::Aci,
        Function::Ohm2,
        Function::Ohm4,
        Function::Cap,
        Function::Freq,
    ];

    /// A reading's overload point is in its own unit: watts for power, whose range is the amps'.
    #[test]
    fn a_power_reading_overloads_in_watts() {
        assert!((reading_overload_at(Function::DcPower, 3) - 4.8).abs() < 1e-12, "120 mA at 40 V");
        assert!((reading_overload_at(Function::AcPower, 6) - 400.0).abs() < 1e-9, "10 A at 40 V, no overrange");
        assert!((overload_at(Function::DcPower, 3) - 0.12).abs() < 1e-12, "the range's own: the amps'");
        assert_eq!(reading_overload_at(Function::Dcv, 1), overload_at(Function::Dcv, 1));
    }

    /// Readings from a millionth of the smallest full scale to twice the largest, in fine steps.
    fn grid(f: Function) -> Vec<f64> {
        let lo = full_scale(f, 0) * 1e-6;
        let hi = full_scale(f, count(f) - 1) * 2.0;
        let mut v = Vec::new();
        let mut x = lo;
        while x < hi {
            v.push(x);
            v.push(-x);
            x *= 1.013;
        }
        v
    }

    #[test]
    fn autorange_settles_in_one_move_and_never_on_an_overload() {
        for f in RANGED {
            let top = count(f) - 1;
            for v in grid(f) {
                for r in 0..=top {
                    let t = autorange(f, r, v, false);
                    if f == Function::Freq {
                        assert_eq!(t, r);
                        continue;
                    }
                    assert_eq!(autorange(f, t, v, false), t, "{f:?}: {v} from range {r} goes to {t} and moves on");
                    assert!(t == top || !overloads(f, t, v), "{f:?}: {v} lands on range {t}, which overloads");
                }
            }
        }
    }

    #[test]
    fn decade_ranges_switch_at_120_and_10_percent() {
        // 1 V range: up above 1.2 V; the 10 V range comes back down below 1 V (10 % of itself)
        assert_eq!(autorange(Function::Dcv, 1, 1.19, false), 1);
        assert_eq!(autorange(Function::Dcv, 1, 1.21, false), 2);
        assert_eq!(autorange(Function::Dcv, 2, 1.1, false), 2, "between 100 and 120 % of the range below: stays");
        assert_eq!(autorange(Function::Dcv, 2, 0.99, false), 1);
        assert_eq!(autorange(Function::Dcv, 4, 0.05, false), 0, "straight down to the smallest that fits");
        assert_eq!(autorange(Function::Dcv, 0, 5.0, false), 2, "straight up to the smallest that fits");
        assert_eq!(autorange(Function::Dcv, 1, f64::INFINITY, true), 2, "a saturated code goes one up");
    }

    #[test]
    fn ranges_without_overrange_do_not_bounce() {
        // 3 A has no overrange: 3.1 A goes to 10 A, and comes back only below 90 % of 3 A
        assert!(overloads(Function::Dci, 5, 3.1));
        assert_eq!(autorange(Function::Dci, 5, 3.1, false), 6);
        assert_eq!(autorange(Function::Dci, 6, 3.1, false), 6);
        assert_eq!(autorange(Function::Dci, 6, 2.6, false), 5);
        // AC volts overload at the data sheet's 120 % - AD2's rail on a sine is past it, at about 147 %
        assert!(overloads(Function::Acv, 1, 1.21) && !overloads(Function::Acv, 1, 1.19));
        assert_eq!(autorange(Function::Acv, 2, 1.04, false), 2, "1.04 V is over 1 V's full scale: it stays on 10 V");
        assert_eq!(autorange(Function::Acv, 2, 0.99, false), 1);
    }

    /// The peaks a current's range takes: AD2's end, 2.5 times AC current's full scale and three times that for power
    /// from 1 A up, less the room.
    #[test]
    fn a_range_takes_a_currents_peaks_with_room() {
        let aci = |p| takes(Function::Aci, Some(p));
        assert_eq!([aci(0.0), aci(0.19), aci(0.21), aci(1.9), aci(2.1)], [0, 3, 4, 4, 5]);
        assert_eq!([0.19, 0.21, 5.9, 6.1, 100.0].map(|p| takes(Function::DcPower, Some(p))), [3, 4, 4, 5, 6]);
        assert_eq!((takes(Function::Dci, Some(9.0)), takes(Function::Aci, None)), (0, 0), "nothing to go by");
    }

    #[test]
    fn fixed_and_counter_functions_stay() {
        assert_eq!(autorange(Function::Cont, 0, 5.0, false), 0);
        assert_eq!(autorange(Function::Freq, 3, 1e6, false), 3);
        assert!(!overloads(Function::Freq, 0, 1e6) && !overloads(Function::Cont, 0, 5e3), "the front end flags theirs");
        assert!(overloads(Function::Dcv, 0, f64::NAN), "no number is no reading within the range");
    }

    #[test]
    fn a_count_is_the_decade_over_the_rates_counts() {
        let near = |a: f64, b: f64| (a / b - 1.0).abs() < 1e-9;
        assert!(near(resolution(Function::Dcv, 0, Rate::Slow), 1e-6), "100 mV at 5.5 digits reads to a microvolt");
        assert!(
            near(resolution(Function::Dcv, 0, Rate::Medium), 1e-5)
                && near(resolution(Function::Dcv, 0, Rate::Fast), 1e-5)
        );
        assert!(near(resolution(Function::Acv, 4, Rate::Slow), 0.01), "750 V takes the 1000 V decade");
        assert!(
            near(resolution(Function::Dci, 5, Rate::Slow), 1e-4)
                && near(resolution(Function::Ohm2, 6, Rate::Slow), 1e3)
        );
        assert!(
            near(resolution(Function::Dci, 6, Rate::Medium), 1e-4)
                && near(resolution(Function::Aci, 0, Rate::Fast), 1e-9),
            "a current reads to 5.5 digits at every rate"
        );
        assert!(near(resolution(Function::Cap, 0, Rate::Slow), 1e-13), "capacitance is 4.5 digits at any rate");
        assert!(
            near(resolution(Function::Cont, 0, Rate::Fast), 0.1)
                && near(resolution(Function::Diode, 0, Rate::Fast), 1e-3)
        );
        assert!(
            resolution(Function::Freq, 0, Rate::Slow).is_nan() && resolution(Function::Sensor, 0, Rate::Slow).is_nan()
        );
    }

    #[test]
    fn the_overload_points_are_the_documented_overrange() {
        // 20 % over range everywhere but DCV 1000 V, ACV 750 V and 3 A/10 A (the data sheet)
        for f in RANGED {
            for r in 0..count(f) {
                let w = f.wire();
                let documented = full_scale(f, r) * range::overrange(w, r as i8);
                let at = overload_at(f, r);
                match f {
                    Function::Freq => assert!(at.is_infinite()),
                    _ => assert_eq!(at, documented, "{f:?} range {r}"),
                }
            }
        }
        assert_eq!(overload_at(Function::Dcv, 4), 1000.0);
        assert_eq!(overload_at(Function::Dcv, 3), 120.0);
    }
}
