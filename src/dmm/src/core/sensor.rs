// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Sensor function's temperature from what the front end converted: a thermocouple's EMF with its cold
//! junction (compensated in the EMF domain) - the TMP275 beside the jacks, or a temperature the user fixed - a
//! platinum RTD's resistance on its standard's curve, a thermistor's on a YSI curve or the beta model, a diode's
//! forward voltage. The resistive sensors and the diode are measured in their own functions, as the stock does
//! ([`measured_as`]): the resistive ones in 2-wire or, with the sense pair, 4-wire resistance. A user's sensor reads
//! its input in the function its curve takes (`core::curve`), and its curve gives what it stands for.

use crate::settings::Function;
use opendm858_hal::dm858::sensor::{
    ntc_temp, rtd_temp, steinhart_hart_temp, tc_compensated, RtdCurve, SensorType, ThermistorCurve,
};

/// The sensors' constants: the RTD's curve and R0, the thermistor's curve or beta model, how many wires the resistive
/// ones have, the thermocouple's reference junction, the diode's line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorParams {
    /// The RTD's resistance at 0 C (a Pt100: 100 ohm).
    pub rtd_r0: f64,
    /// The RTD's curve: its standard's coefficients.
    pub rtd_curve: RtdCurve,
    /// The thermistor: a YSI part's curve, or (none) the beta model of `ntc_r25` and `ntc_beta`.
    pub ntc_curve: Option<ThermistorCurve>,
    /// The beta model's resistance at 25 C and its B constant (K).
    pub ntc_r25: f64,
    pub ntc_beta: f64,
    /// An RTD or a thermistor on four wires (the sense pair as well), else on two.
    pub four_wire: bool,
    /// A thermocouple's reference junction: the temperature `junction_c` (C) the user fixed, or the TMP275 beside the
    /// jacks. The fixed temperature is kept while the TMP275 is used (as SCPI's `TC:RJUNction` and its `TYPE` are).
    pub junction_fixed: bool,
    pub junction_c: f64,
    pub diode: DiodeLine,
    /// The function a user's sensor reads its input in (its curve's, `core::curve::INPUTS`), and the unit its
    /// readings are in.
    pub user_input: Function,
    pub user_unit: super::curve::UnitText,
}

impl Default for SensorParams {
    fn default() -> Self {
        Self {
            rtd_r0: 100.0,
            rtd_curve: RtdCurve::Iec60751,
            ntc_curve: None,
            ntc_r25: 10_000.0,
            ntc_beta: 3950.0,
            four_wire: false,
            junction_fixed: false,
            junction_c: JUNCTION_DEFAULT_C,
            diode: DiodeLine::default(),
            user_input: Function::Dcv,
            user_unit: super::curve::UnitText::default(),
        }
    }
}

/// The span a fixed reference junction may be set in (C), as SCPI's `TC:RJUNction` takes it, and its default.
pub const JUNCTION_SPAN_C: (f64, f64) = (-20.0, 80.0);
pub const JUNCTION_DEFAULT_C: f64 = 20.0;

/// The function the front end measures `f` in: the Sensor function's thermistor and RTD as resistance - 2-wire, as
/// the stock's Therm and RTD do by default (the manual's 2WR), or 4-wire with the sense pair - autoranged in the ohms'
/// ranges; its diode in the diode function; a user's sensor in its input's; every other function, and the
/// thermocouples, as itself.
pub fn measured_as(f: Function, ty: SensorType, p: &SensorParams) -> Function {
    match (f, ty) {
        (Function::Sensor, SensorType::Thermistor | SensorType::Rtd) if p.four_wire => Function::Ohm4,
        (Function::Sensor, SensorType::Thermistor | SensorType::Rtd) => Function::Ohm2,
        (Function::Sensor, SensorType::Diode) => Function::Diode,
        (Function::Sensor, SensorType::User) => p.user_input,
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

/// The temperature in degrees C of a reading's combined value: a thermocouple's EMF in volts with its cold junction -
/// the one fixed in `p`, else the TMP275's in `aux` - the resistance of an RTD or a thermistor, a diode's forward
/// voltage. `None` outside the sensor's curve, and for a user's sensor, whose curve says what it reads
/// (`core::curve`).
pub fn temperature(ty: SensorType, value: f64, aux: Option<f32>, p: &SensorParams) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    match ty {
        SensorType::Rtd => rtd_temp(value / p.rtd_r0, p.rtd_curve),
        SensorType::Thermistor => match p.ntc_curve {
            Some(curve) => steinhart_hart_temp(value, curve),
            None => ntc_temp(value, p.ntc_r25, p.ntc_beta),
        },
        SensorType::Diode => p.diode.temperature(value),
        SensorType::User => None,
        tc => {
            let junction = if p.junction_fixed { p.junction_c } else { f64::from(aux?) };
            tc_compensated(tc, value * 1e3, junction)
        }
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
        assert_eq!(temperature(SensorType::User, 1.25, None, &p), None, "its curve reads it, not this");
        assert_eq!(temperature(SensorType::Rtd, f64::INFINITY, None, &p), None, "an open RTD");
        // a 1N4148: 0.620 V at 25 C, 2 mV less a kelvin warmer
        assert!((temperature(SensorType::Diode, 0.620, None, &p).unwrap() - 25.0).abs() < 1e-9);
        assert!((temperature(SensorType::Diode, 0.618, None, &p).unwrap() - 26.0).abs() < 1e-9);
        assert_eq!(temperature(SensorType::Diode, 0.1, None, &p), None, "far off its line: 285 C");
    }

    /// The thermistor and the RTD are measured as 2-wire resistance, the diode in the diode function, a user's sensor
    /// in its input's; the thermocouples, and every other function, as themselves.
    #[test]
    fn each_sensor_is_measured_in_its_own_function() {
        let two = SensorParams::default();
        let four = SensorParams { four_wire: true, ..two };
        assert_eq!(measured_as(Function::Sensor, SensorType::Thermistor, &two), Function::Ohm2);
        assert_eq!(measured_as(Function::Sensor, SensorType::Rtd, &two), Function::Ohm2);
        assert_eq!(measured_as(Function::Sensor, SensorType::Diode, &two), Function::Diode);
        assert_eq!(measured_as(Function::Sensor, SensorType::TcK, &two), Function::Sensor);
        assert_eq!(measured_as(Function::Dcv, SensorType::Thermistor, &two), Function::Dcv);
        // with the sense pair: 4-wire resistance, for the resistive sensors only
        assert_eq!(measured_as(Function::Sensor, SensorType::Rtd, &four), Function::Ohm4);
        assert_eq!(measured_as(Function::Sensor, SensorType::Thermistor, &four), Function::Ohm4);
        assert_eq!(measured_as(Function::Sensor, SensorType::TcK, &four), Function::Sensor);
        assert_eq!(measured_as(Function::Sensor, SensorType::Diode, &four), Function::Diode);
        // a user's sensor: in the function its curve reads, the wires as that function has them
        let amps = SensorParams { user_input: Function::Dci, ..four };
        assert_eq!(measured_as(Function::Sensor, SensorType::User, &amps), Function::Dci);
        assert_eq!(measured_as(Function::Dcv, SensorType::User, &amps), Function::Dcv);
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

    #[test]
    fn the_curves_and_the_junction_in_the_parameters_are_the_ones_read() {
        let p = SensorParams::default();
        // a Pt100 on IEC 60751 and on 392: the same 138.5 ohm is not the same temperature
        let iec = temperature(SensorType::Rtd, 138.5055, None, &p).unwrap();
        let lab =
            temperature(SensorType::Rtd, 138.5055, None, &SensorParams { rtd_curve: RtdCurve::Its3926, ..p }).unwrap();
        // (392's 100 C point is 139.261 ohm: 138.5055 ohm is 98.05 C on it)
        assert!((iec - 100.0).abs() < 2e-3 && (lab - 98.047).abs() < 1e-3, "{iec} {lab}");
        // R0 scales the ratio: a Pt1000
        let pt1000 = temperature(SensorType::Rtd, 1385.055, None, &SensorParams { rtd_r0: 1000.0, ..p }).unwrap();
        assert!((pt1000 - 100.0).abs() < 2e-3);
        // a YSI curve in place of the beta model
        let ysi = SensorParams { ntc_curve: Some(ThermistorCurve::Ysi44006), ..p };
        assert!((temperature(SensorType::Thermistor, 10_000.0, None, &ysi).unwrap() - 25.0).abs() < 0.05);
        // a thermocouple at 0 mV reads its junction: the TMP275's, or the one fixed
        // (within the NIST inverse function's own error, some 0.05 C for type K)
        assert!((temperature(SensorType::TcK, 0.0, Some(23.0), &p).unwrap() - 23.0).abs() < 0.05);
        let ice = SensorParams { junction_fixed: true, junction_c: 0.0, ..p };
        assert!(temperature(SensorType::TcK, 0.0, Some(23.0), &ice).unwrap().abs() < 1e-6);
        assert!(temperature(SensorType::TcK, 0.0, None, &ice).is_some(), "a fixed junction needs no TMP275");
        assert_eq!(temperature(SensorType::TcK, 0.0, None, &p), None, "no junction, no temperature");
    }
}
