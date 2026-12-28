// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The reading memory as CSV, oldest first, one row a reading - for a spreadsheet or a script:
//!
//! `seq,time_s,timestamp,value,unit,function,range,status`
//!
//! - `seq`: the reading's number. A jump is readings gone: overwritten while the export ran, or lost (`status`).
//! - `time_s`: seconds since the export's first reading, on the core's clock.
//! - `timestamp`: the meter's local time with its offset from UTC, ISO 8601 with milliseconds
//!   (`2026-12-11T11:30:00.250+02:00`; `Z` at UTC), from the system clock - real once the meter has the time.
//! - `value`: the measured value as SCPI writes it, without REL or the read-out's calculations - in dB or dBm where the
//!   meter measured those (`unit` says); empty for an overload and a reading without a number (`status` says which).
//! - `unit`, `function` (the stock's names), `range` (its full scale in the unit; empty where the function has
//!   none), `status` (the reading's flags, joined by `|`). A user's sensor's unit is as it was typed, in double
//!   quotes (theirs doubled) where it holds a comma, a quote or a line's end (RFC 4180).

use std::io::{self, Write};

use super::format::DECIMALS;
use super::math::Quantity;
use super::memory::Memory;
use super::ranges;
use super::reading::{Reading, Status};
use crate::reading::{scpi_number, Unit};

/// The first line.
pub const HEADER: &str = "seq,time_s,timestamp,value,unit,function,range,status\n";

/// The flags a reading's row names. A pass of the limit test is none of them: an empty status means that all was well.
const FLAGS: [(Status, &str); 18] = [
    (Status::OVERLOAD, "OVERLOAD"),
    (Status::SATURATED, "SATURATED"),
    (Status::NO_SIGNAL, "NO_SIGNAL"),
    (Status::UNCAL, "UNCAL"),
    (Status::EXTRAPOLATED, "EXTRAPOLATED"),
    (Status::FILTER_FILLING, "FILTER_FILLING"),
    (Status::FILTER_RESET, "FILTER_RESET"),
    (Status::GAP, "GAP"),
    (Status::LOST, "LOST"),
    (Status::LIMIT_LO, "LIMIT_LO"),
    (Status::LIMIT_HI, "LIMIT_HI"),
    (Status::RANGE_SET, "RANGE_SET"),
    (Status::PEAKS_OVER, "PEAKS_OVER"),
    (Status::SETTLING, "SETTLING"),
    (Status::UNSTEADY, "UNSTEADY"),
    (Status::SENSE_OPEN, "SENSE_OPEN"),
    (Status::UNDERRANGE, "UNDERRANGE"),
    (Status::OFF_RANGE, "OFF_RANGE"),
];

/// How the readings' times become stamps: the system clock's time of the core's time zero, in Unix nanoseconds, and
/// the offset from UTC the stamps are written in ([`timestamp_at`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamps {
    pub epoch_unix_ns: i128,
    pub offset_min: i32,
}

/// Writes the readings the memory holds now, header first, and returns the rows written.
pub fn write<W: Write>(out: &mut W, memory: &Memory, stamps: Stamps) -> io::Result<u64> {
    out.write_all(HEADER.as_bytes())?;
    let span = memory.span();
    let mut first = None;
    let mut rows = 0;
    for r in memory.range(span.first, span.total) {
        let t0 = *first.get_or_insert(r.t_ns);
        row(out, memory, &r, t0, stamps)?;
        rows += 1;
    }
    Ok(rows)
}

/// One reading as a row: its number, its time since `t0` (the first row's reading), its stamp, its value, and what
/// it was taken in. For a file that grows a reading at a time (a log), after [`HEADER`].
pub fn row<W: Write>(out: &mut W, memory: &Memory, r: &Reading, t0: u64, stamps: Stamps) -> io::Result<()> {
    let (unit, function, range) = match memory.config(r.cfg) {
        Some(c) => {
            let unit = match (c.quantity, c.user_unit()) {
                (Quantity::Measured, Some(u)) => field(u),
                (Quantity::Measured, None) => unit_name(c.unit()).into(),
                (Quantity::Db { .. }, _) => "dB".into(),
                (Quantity::Dbm { .. }, _) => "dBm".into(),
            };
            let fs = ranges::full_scale(c.function, c.range);
            (unit, c.function.name(), if fs > 0.0 { scpi_number(fs, DECIMALS) } else { String::new() })
        }
        None => (String::new(), "", String::new()),
    };
    let numeric = r.value.is_finite() && !r.status.intersects(Status::OVERLOAD | Status::SATURATED | Status::NO_SIGNAL);
    let value = if numeric { scpi_number(r.value, DECIMALS) } else { String::new() };
    let flags: Vec<&str> = FLAGS.iter().filter(|(f, _)| r.status.contains(*f)).map(|(_, n)| *n).collect();
    writeln!(
        out,
        "{},{:.6},{},{},{},{},{},{}",
        r.seq,
        r.t_ns.saturating_sub(t0) as f64 * 1e-9,
        timestamp_at(stamps.epoch_unix_ns + i128::from(r.t_ns), stamps.offset_min),
        value,
        unit,
        function,
        range,
        flags.join("|")
    )
}

/// A text field as RFC 4180 has it: in double quotes, theirs doubled, where it holds a comma, a quote or a line's end.
fn field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Units in ASCII, so that any spreadsheet reads them.
fn unit_name(u: Unit) -> &'static str {
    match u {
        Unit::Volt => "V",
        Unit::Amp => "A",
        Unit::Ohm => "Ohm",
        Unit::Farad => "F",
        Unit::Hertz => "Hz",
        Unit::Second => "s",
        Unit::DegreeCelsius => "degC",
        Unit::DegreeFahrenheit => "degF",
        Unit::Kelvin => "K",
        Unit::Watt => "W",
        Unit::None => "",
    }
}

/// Unix nanoseconds as UTC, ISO 8601 with milliseconds: `2026-12-11T09:30:00.250Z`.
pub fn timestamp(unix_ns: i128) -> String {
    timestamp_at(unix_ns, 0)
}

/// Unix nanoseconds as the time of a place `offset_min` minutes east of UTC, ISO 8601 with milliseconds and the
/// offset, so the stamp names one moment wherever it is read: `2026-12-11T11:30:00.250+02:00`; `Z` for UTC itself.
pub fn timestamp_at(unix_ns: i128, offset_min: i32) -> String {
    let ms = (unix_ns + i128::from(offset_min) * 60_000_000_000).div_euclid(1_000_000);
    let (secs, milli) = (ms.div_euclid(1000), ms.rem_euclid(1000));
    let (days, sod) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil(days as i64);
    let zone = match offset_min {
        0 => "Z".to_string(),
        o => format!("{}{:02}:{:02}", if o < 0 { '-' } else { '+' }, o.abs() / 60, o.abs() % 60),
    };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{milli:03}{zone}", sod / 3600, sod % 3600 / 60, sod % 60)
}

/// The calendar date of a day number since 1970-01-01 (H. Hinnant's days-to-civil).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::{CalId, ConfigKey, ConfigTable, FilterSpec, MeasConfig};
    use crate::settings::Function;

    fn config(function: Function, range: u8, quantity: Quantity) -> MeasConfig {
        MeasConfig {
            function,
            sensor: None,
            temp_unit: Default::default(),
            range,
            auto: false,
            period_ns: 6_250_000,
            block: 16,
            chop: false,
            filter: FilterSpec::default(),
            quantity,
            cal: CalId(1),
            curve: 0,
            user_unit: Default::default(),
        }
    }

    fn reading(seq: u64, t_ns: u64, cfg: u16, value: f64, status: Status) -> Reading {
        Reading {
            seq,
            t_ns,
            aperture_ns: 100_000_000,
            n: 16,
            cfg: ConfigKey(cfg),
            value,
            status,
            aux: None,
            power: None,
        }
    }

    #[test]
    fn timestamps_are_utc_dates() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(timestamp(1_700_000_000_123_456_789), "2023-11-14T22:13:20.123Z");
        assert_eq!(timestamp(1_796_979_600_000_000_000), "2026-12-11T09:00:00.000Z");
        assert_eq!(timestamp(951_782_400_000_000_000), "2000-02-29T00:00:00.000Z", "a leap day");
        assert_eq!(timestamp(-1_000_000), "1969-12-31T23:59:59.999Z", "before 1970");
    }

    #[test]
    fn a_local_stamp_carries_its_offset() {
        let t = 1_796_979_600_000_000_000;
        assert_eq!(timestamp_at(t, 0), "2026-12-11T09:00:00.000Z");
        assert_eq!(timestamp_at(t, 120), "2026-12-11T11:00:00.000+02:00");
        assert_eq!(timestamp_at(t, -5 * 60 - 30), "2026-12-11T03:30:00.000-05:30");
        assert_eq!(timestamp_at(t, 15 * 60), "2026-12-12T00:00:00.000+15:00", "into the next day");
        assert_eq!(timestamp_at(t, -10 * 60), "2026-12-10T23:00:00.000-10:00", "and the one before");
    }

    #[test]
    fn every_reading_is_a_row() {
        let memory = Memory::new(16);
        let mut table = ConfigTable::default();
        let dcv = table.key(config(Function::Dcv, 2, Quantity::Measured));
        let db = table.key(config(Function::Acv, 1, Quantity::Db { ohm: 600.0, reference: 0.0 }));
        memory.sync_configs(&table);
        memory.push(&reading(0, 5_000_000_000, dcv.0, -6.25665493e-6, Status::NONE));
        memory.push(&reading(1, 5_400_000_000, dcv.0, 12.5, Status::OVERLOAD | Status::LIMIT_HI));
        memory.push(&reading(2, 5_800_000_000, db.0, -3.0, Status::GAP | Status::RANGE_SET));
        memory.push(&reading(3, 6_200_000_000, dcv.0, f64::NAN, Status::NO_SIGNAL));
        let mut out = Vec::new();
        // the core's time zero at 2026-12-11T09:00:00Z
        let utc = Stamps { epoch_unix_ns: 1_796_979_600_000_000_000, offset_min: 0 };
        let rows = write(&mut out, &memory, utc).unwrap();
        assert_eq!(rows, 4);
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], HEADER.trim_end());
        assert_eq!(lines[1], "0,0.000000,2026-12-11T09:00:05.000Z,-6.25665493E-06,V,DCV,1.00000000E+01,");
        assert_eq!(lines[2], "1,0.400000,2026-12-11T09:00:05.400Z,,V,DCV,1.00000000E+01,OVERLOAD|LIMIT_HI");
        assert_eq!(lines[3], "2,0.800000,2026-12-11T09:00:05.800Z,-3.00000000E+00,dB,ACV,1.00000000E+00,GAP|RANGE_SET");
        assert_eq!(lines[4], "3,1.200000,2026-12-11T09:00:06.200Z,,V,DCV,1.00000000E+01,NO_SIGNAL");
        // on a meter two hours east: the same moments in its own time, each with the offset
        let mut out = Vec::new();
        write(&mut out, &memory, Stamps { offset_min: 120, ..utc }).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(
            text.lines().nth(1).unwrap(),
            "0,0.000000,2026-12-11T11:00:05.000+02:00,-6.25665493E-06,V,DCV,1.00000000E+01,"
        );
    }

    /// A user's sensor's readings are in its own unit, as typed - quoted where a spreadsheet would split it.
    #[test]
    fn a_users_sensor_writes_its_own_unit() {
        use crate::core::curve::UnitText;
        use opendm858_hal::dm858::sensor::SensorType;
        let memory = Memory::new(16);
        let mut table = ConfigTable::default();
        let user = |unit: &str| MeasConfig {
            sensor: Some(SensorType::User),
            curve: 7,
            user_unit: UnitText::new(unit),
            ..config(Function::Sensor, 0, Quantity::Measured)
        };
        let bar = table.key(user("bar"));
        let odd = table.key(user("a,\"b\""));
        // a thermocouple's readings keep the meter's unit, whatever the parameters carried
        let tc = table.key(MeasConfig { sensor: Some(SensorType::TcK), ..user("bar") });
        memory.sync_configs(&table);
        memory.push(&reading(0, 0, bar.0, 2.5, Status::NONE));
        memory.push(&reading(1, 1, odd.0, 2.5, Status::NONE));
        memory.push(&reading(2, 2, tc.0, 25.0, Status::NONE));
        let mut out = Vec::new();
        write(&mut out, &memory, Stamps { epoch_unix_ns: 0, offset_min: 0 }).unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[1], "0,0.000000,1970-01-01T00:00:00.000Z,2.50000000E+00,bar,SENSOR,,");
        assert_eq!(lines[2], "1,0.000000,1970-01-01T00:00:00.000Z,2.50000000E+00,\"a,\"\"b\"\"\",SENSOR,,");
        assert_eq!(lines[3], "2,0.000000,1970-01-01T00:00:00.000Z,2.50000000E+01,degC,SENSOR,,");
    }

    #[test]
    fn an_empty_memory_is_the_header() {
        let mut out = Vec::new();
        assert_eq!(write(&mut out, &Memory::new(8), Stamps { epoch_unix_ns: 0, offset_min: 0 }).unwrap(), 0);
        assert_eq!(String::from_utf8(out).unwrap(), HEADER);
    }

    #[test]
    fn a_cleared_memory_starts_again() {
        let memory = Memory::new(8);
        let mut table = ConfigTable::default();
        let k = table.key(config(Function::Dcv, 1, Quantity::Measured));
        memory.sync_configs(&table);
        memory.push(&reading(0, 1_000, k.0, 1.0, Status::NONE));
        memory.clear();
        memory.push(&reading(1, 2_000_000_000, k.0, 2.0, Status::NONE));
        let mut out = Vec::new();
        assert_eq!(
            write(&mut out, &memory, Stamps { epoch_unix_ns: 0, offset_min: 0 }).unwrap(),
            1,
            "only the segment after the clear"
        );
        let text = String::from_utf8(out).unwrap();
        assert!(text.lines().nth(1).unwrap().starts_with("1,0.000000,1970-01-01T00:00:02.000Z,2.00000000E+00,V,DCV"));
    }
}
