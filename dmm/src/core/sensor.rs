// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Sensor function's temperature from what the front end converted: a thermocouple's EMF with its cold
//! junction (compensated in the EMF domain), a platinum RTD's or a thermistor's resistance.

use opendm858_hal::dm858::sensor::{ntc_temp, pt_temp, tc_compensated, SensorType};

/// The resistive sensors' constants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorParams {
    /// The RTD's resistance at 0 C (a Pt100: 100 ohm).
    pub rtd_r0: f64,
    /// The thermistor's resistance at 25 C and its B constant (K).
    pub ntc_r25: f64,
    pub ntc_beta: f64,
}

impl Default for SensorParams {
    fn default() -> Self {
        Self { rtd_r0: 100.0, ntc_r25: 10_000.0, ntc_beta: 3950.0 }
    }
}

/// The temperature in degrees C of a reading's combined value: a thermocouple's EMF in volts with its cold junction in
/// `aux`, the resistance of an RTD or a thermistor; a user sensor's value as it is. `None` outside the sensor's curve.
pub fn temperature(ty: SensorType, value: f64, aux: Option<f32>, p: &SensorParams) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    match ty {
        SensorType::Rtd => pt_temp((value / p.rtd_r0) as f32).map(f64::from),
        SensorType::Thermistor => ntc_temp(value as f32, p.ntc_r25 as f32, p.ntc_beta as f32).map(f64::from),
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
    }
}
