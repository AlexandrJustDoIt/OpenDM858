// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Sensor function's temperature from what the front end converted: a thermocouple's EMF with its cold
//! junction (compensated in the EMF domain), a platinum RTD's or a thermistor's resistance, a diode's forward voltage.
//! The resistive sensors and the diode are measured in their own functions, as the stock does ([`measured_as`]).

use crate::settings::Function;
use opendm858_hal::dm858::sensor::{ntc_temp, pt_temp, tc_compensated, SensorType};

/// The resistive sensors' constants, and the diode's line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorParams {
    /// The RTD's resistance at 0 C (a Pt100: 100 ohm).
    pub rtd_r0: f64,
    /// The thermistor's resistance at 25 C and its B constant (K).
    pub ntc_r25: f64,
    pub ntc_beta: f64,
    pub diode: DiodeLine,
}

impl Default for SensorParams {
    fn default() -> Self {
        Self { rtd_r0: 100.0, ntc_r25: 10_000.0, ntc_beta: 3950.0, diode: DiodeLine::default() }
    }
}

/// The function the front end measures `f` in: the Sensor function's thermistor and RTD as 2-wire resistance, as the
/// stock's Therm and RTD do by default (the manual's 2WR), autoranged in the ohms' ranges; its diode in the diode
/// function; every other function, and the thermocouples, as itself.
pub fn measured_as(f: Function, ty: SensorType) -> Function {
    match (f, ty) {
        (Function::Sensor, SensorType::Thermistor | SensorType::Rtd) => Function::Ohm2,
        (Function::Sensor, SensorType::Diode) => Function::Diode,
        _ => f,
    }
}

/// A diode sensor's line: its forward voltage at a temperature - in the diode function, at its test current - and
/// the slope. One diode's forward voltage differs from another's by some 10 mV, so the line is set through one point
/// measured at a known temperature ([`DiodeLine::calibrated`]); a 1N4148 falls about 2 mV per kelvin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiodeLine {
    /// The forward voltage (V) at `t_ref` (degrees C).
    pub vf: f64,
    pub t_ref: f64,
    /// Volts per kelvin, below zero.
    pub slope: f64,
}

impl Default for DiodeLine {
    /// A 1N4148 at about 1 mA: 0.620 V at 25 C, -2 mV per kelvin.
    fn default() -> Self {
        Self { vf: 0.620, t_ref: 25.0, slope: -0.002 }
    }
}

impl DiodeLine {
    /// The temperature (degrees C) of the forward voltage `vf`; `None` outside -60 to 200 C, or without a slope.
    pub fn temperature(self, vf: f64) -> Option<f64> {
        if self.slope == 0.0 || !self.slope.is_finite() || !vf.is_finite() {
            return None;
        }
        let t = self.t_ref + (vf - self.vf) / self.slope;
        (-60.0..=200.0).contains(&t).then_some(t)
    }

    /// The line through `vf` at `t` degrees C, its slope kept.
    pub fn calibrated(self, vf: f64, t: f64) -> Self {
        Self { vf, t_ref: t, ..self }
    }
}

/// A thermistor part: its name, the maker's part, its R25 (ohm) and B (K) - the B its datasheet gives first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NtcPreset {
    pub name: &'static str,
    pub part: &'static str,
    pub r25: f64,
    pub beta: f64,
}

const fn ntc(name: &'static str, part: &'static str, r25: f64, beta: f64) -> NtcPreset {
    NtcPreset { name, part, r25, beta }
}

/// Common thermistors: the generic probes, and makers' parts with their datasheets' B.
pub const NTC_PRESETS: [NtcPreset; 9] = [
    ntc("10k 3950", "Generic probe, B25/50", 10_000.0, 3950.0),
    ntc("103AT-2", "Semitec, B25/85", 10_000.0, 3435.0),
    ntc("NCP18XH103", "Murata, B25/50", 10_000.0, 3380.0),
    ntc("NTCLE100E3103", "Vishay, B25/85", 10_000.0, 3977.0),
    ntc("B57861S0103", "TDK, B25/100", 10_000.0, 3988.0),
    ntc("562CT-4", "Semitec 5.6k, B25/85", 5_600.0, 3200.0),
    ntc("100k 3950", "Generic 3D-printer probe", 100_000.0, 3950.0),
    ntc("B57560G104", "TDK 100k, B25/100", 100_000.0, 4092.0),
    ntc("104GT-2", "Semitec 100k, B25/85", 100_000.0, 4267.0),
];

/// The preset a thermistor's R25 and B are, if any.
pub fn ntc_preset(r25: f64, beta: f64) -> Option<&'static NtcPreset> {
    NTC_PRESETS.iter().find(|p| p.r25 == r25 && p.beta == beta)
}

/// The temperature in degrees C of a reading's combined value: a thermocouple's EMF in volts with its cold junction in
/// `aux`, the resistance of an RTD or a thermistor, a diode's forward voltage; a user sensor's value as it is. `None`
/// outside the sensor's curve.
pub fn temperature(ty: SensorType, value: f64, aux: Option<f32>, p: &SensorParams) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    match ty {
        SensorType::Rtd => pt_temp((value / p.rtd_r0) as f32).map(f64::from),
        SensorType::Thermistor => ntc_temp(value as f32, p.ntc_r25 as f32, p.ntc_beta as f32).map(f64::from),
        SensorType::Diode => p.diode.temperature(value),
        SensorType::User => Some(value),
        tc => tc_compensated(tc, value * 1e3, f64::from(aux?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendm858_hal::dm858::sensor::tc_emf;

    #[test]
    fn each_sensor_reads_its_curve() {
        let p = SensorParams::default();
        let emf = (tc_emf(SensorType::TcK, 300.0).unwrap() - tc_emf(SensorType::TcK, 23.0).unwrap()) * 1e-3;
        let t = temperature(SensorType::TcK, emf, Some(23.0), &p).unwrap();
        assert!((t - 300.0).abs() < 0.06, "{t}");
        assert_eq!(temperature(SensorType::TcK, emf, None, &p), None, "no cold junction, no temperature");
        let t = temperature(SensorType::Rtd, 138.51, None, &p).unwrap();
        assert!((t - 100.0).abs() < 0.05, "a Pt100 at 100 C: {t}");
        let t = temperature(SensorType::Thermistor, 10_000.0, None, &p).unwrap();
        assert!((t - 25.0).abs() < 0.01, "{t}");
        assert_eq!(temperature(SensorType::User, 1.25, None, &p), Some(1.25));
        assert_eq!(temperature(SensorType::Rtd, f64::INFINITY, None, &p), None, "an open RTD");
        // a 1N4148: 0.620 V at 25 C, 2 mV less a kelvin warmer
        assert!((temperature(SensorType::Diode, 0.620, None, &p).unwrap() - 25.0).abs() < 1e-9);
        assert!((temperature(SensorType::Diode, 0.618, None, &p).unwrap() - 26.0).abs() < 1e-9);
        assert_eq!(temperature(SensorType::Diode, 0.1, None, &p), None, "far off its line: 285 C");
    }

    /// The thermistor and the RTD are measured as 2-wire resistance, the diode in the diode function; the
    /// thermocouples, and every other function, as themselves.
    #[test]
    fn each_sensor_is_measured_in_its_own_function() {
        assert_eq!(measured_as(Function::Sensor, SensorType::Thermistor), Function::Ohm2);
        assert_eq!(measured_as(Function::Sensor, SensorType::Rtd), Function::Ohm2);
        assert_eq!(measured_as(Function::Sensor, SensorType::Diode), Function::Diode);
        assert_eq!(measured_as(Function::Sensor, SensorType::TcK), Function::Sensor);
        assert_eq!(measured_as(Function::Dcv, SensorType::Thermistor), Function::Dcv);
    }

    /// A calibration moves the diode's line through the point it took, its slope kept.
    #[test]
    fn a_diode_calibrates_at_one_point() {
        let d = DiodeLine::default().calibrated(0.6431, 21.5);
        assert!((d.temperature(0.6431).unwrap() - 21.5).abs() < 1e-9);
        assert!((d.temperature(0.6411).unwrap() - 22.5).abs() < 1e-9, "2 mV less: a kelvin warmer");
        assert_eq!(DiodeLine { slope: 0.0, ..d }.temperature(0.6), None);
    }

    /// Every preset reads 25 C at its R25, and is found from its R25 and B.
    #[test]
    fn the_thermistor_presets_read_25_c_at_their_r25() {
        for t in NTC_PRESETS {
            let p = SensorParams { ntc_r25: t.r25, ntc_beta: t.beta, ..SensorParams::default() };
            let got = temperature(SensorType::Thermistor, t.r25, None, &p).unwrap();
            assert!((got - 25.0).abs() < 1e-3, "{}: {got}", t.name);
            assert_eq!(ntc_preset(t.r25, t.beta), Some(&t));
        }
        assert_eq!(ntc_preset(10_000.0, 3000.0), None, "a B of its own");
    }
}
