// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Temperature sensor conversions: the ITS-90 thermocouple inverse functions (all eight
//! letter-designated types), the platinum RTD (IEC 60751 Callendar-Van Dusen) and the NTC beta
//! model. The RTD and NTC are ported from opendm40 (`firmware/src/dmm.rs`, `pt_temp`, `ntc_temp`);
//! the thermocouple curves are the NIST ITS-90 inverse functions of `tc_tables.rs`.
//!
//! The cold-junction and mV circuit constants in `stock_hw.rs` are provisional for the DM858 until
//! they are measured on a unit (docs/dm858-hy3131.md, the mode queue).

use super::tc_tables;

/// The selectable sensor types (the manual: TC B/E/J/K/N/R/S/T, RTD, thermal, user-defined).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorType {
    TcB,
    TcE,
    TcJ,
    TcK,
    TcN,
    TcR,
    TcS,
    TcT,
    /// Platinum RTD (IEC 60751, the 385 coefficient).
    Rtd,
    /// NTC thermistor (the beta model).
    Thermistor,
    /// User-defined sensor (a raw source for now).
    User,
}

impl SensorType {
    pub const ALL: [SensorType; 11] = [
        SensorType::TcB,
        SensorType::TcE,
        SensorType::TcJ,
        SensorType::TcK,
        SensorType::TcN,
        SensorType::TcR,
        SensorType::TcS,
        SensorType::TcT,
        SensorType::Rtd,
        SensorType::Thermistor,
        SensorType::User,
    ];

    /// The name as the menu writes it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::TcB => "TC B",
            Self::TcE => "TC E",
            Self::TcJ => "TC J",
            Self::TcK => "TC K",
            Self::TcN => "TC N",
            Self::TcR => "TC R",
            Self::TcS => "TC S",
            Self::TcT => "TC T",
            Self::Rtd => "RTD",
            Self::Thermistor => "Thermistor",
            Self::User => "User",
        }
    }

    /// The type is a thermocouple (its input is the EMF in mV).
    pub const fn is_tc(self) -> bool {
        matches!(
            self,
            Self::TcB | Self::TcE | Self::TcJ | Self::TcK | Self::TcN | Self::TcR | Self::TcS | Self::TcT
        )
    }

    /// The ITS-90 inverse curve of a thermocouple type.
    fn curve(self) -> Option<tc_tables::TcCurve> {
        Some(match self {
            Self::TcB => tc_tables::TcB,
            Self::TcE => tc_tables::TcE,
            Self::TcJ => tc_tables::TcJ,
            Self::TcK => tc_tables::TcK,
            Self::TcN => tc_tables::TcN,
            Self::TcR => tc_tables::TcR,
            Self::TcS => tc_tables::TcS,
            Self::TcT => tc_tables::TcT,
            _ => return None,
        })
    }
}

/// Thermocouple: EMF in mV -> °C with the ITS-90 inverse function of the type (`None` outside the
/// curve's voltage range). Where two subranges overlap in EMF (types R and S at 1064..1200 °C) the
/// lower one is taken; both agree to their stated error there.
pub fn tc_temp(ty: SensorType, mv: f64) -> Option<f64> {
    let subs = ty.curve()?;
    let sub = subs.iter().find(|s| mv >= s.mv0 && mv <= s.mv1)?;
    // Horner on d0 + d1*E + d2*E^2 + ...
    let mut t = 0.0;
    for &c in sub.d.iter().rev() {
        t = t * mv + c;
    }
    Some(t)
}

/// Platinum RTD, IEC 60751 Callendar-Van Dusen: R/R0 -> °C (`None` outside -200..850 °C). T >= 0
/// closed form (written without the cancellation of the textbook quadratic), T < 0 Newton on the
/// full equation (opendm40's `pt_temp`).
pub fn pt_temp(x: f32) -> Option<f32> {
    const A: f32 = 3.9083e-3;
    const B: f32 = -5.775e-7;
    const C: f32 = -4.183e-12;
    if !(0.18..=3.95).contains(&x) {
        return None;
    }
    let disc = A * A + 4.0 * B * (x - 1.0);
    let mut t = 2.0 * (x - 1.0) / (A + disc.max(0.0).sqrt());
    if x < 1.0 {
        for _ in 0..4 {
            let f = 1.0 + t * (A + t * B) + C * (t - 100.0) * t * t * t - x;
            let d = A + 2.0 * B * t + C * t * t * (4.0 * t - 300.0);
            t -= f / d;
        }
    }
    if (-200.0..=850.0).contains(&t) {
        Some(t)
    } else {
        None
    }
}

/// NTC, Beta model: R (ohm) -> °C (`None` outside -55..300 °C; opendm40's `ntc_temp`).
pub fn ntc_temp(r: f32, r25: f32, beta: f32) -> Option<f32> {
    if r <= 0.0 {
        return None;
    }
    let t = 1.0 / (1.0 / 298.15 + (r / r25).ln() / beta) - 273.15;
    if (-55.0..=300.0).contains(&t) {
        Some(t)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thermocouple_curves_follow_its90() {
        // the classic ITS-90 table points at 100 °C
        for (ty, mv) in [
            (SensorType::TcK, 4.096),
            (SensorType::TcJ, 5.269),
            (SensorType::TcT, 4.279),
            (SensorType::TcE, 6.319),
            (SensorType::TcS, 0.646),
            (SensorType::TcR, 0.647),
            (SensorType::TcN, 2.774),
            (SensorType::TcB, 0.291), // B's subrange starts at 250 °C
        ] {
            let t = tc_temp(ty, mv).unwrap();
            let want = if ty == SensorType::TcB { 250.0 } else { 100.0 };
            assert!((t - want).abs() < 1.0, "{}: {t}", ty.name());
        }
        // K's -200 °C point and its origin
        assert!((tc_temp(SensorType::TcK, -5.891).unwrap() + 200.0).abs() < 1.0);
        assert!(tc_temp(SensorType::TcK, 0.0).unwrap().abs() < 0.1);
        // outside the curve: None
        assert_eq!(tc_temp(SensorType::TcK, 200.0), None);
        assert_eq!(tc_temp(SensorType::Rtd, 1.0), None); // not a thermocouple
    }

    #[test]
    fn the_sensor_menu_lists_every_type() {
        assert_eq!(SensorType::ALL.len(), 11);
        assert_eq!(SensorType::TcK.name(), "TC K");
        assert!(SensorType::TcB.is_tc());
        assert!(!SensorType::Rtd.is_tc());
    }

    #[test]
    fn the_rtd_follows_callendar_van_dusen() {
        assert_eq!(pt_temp(1.0), Some(0.0));
        let t = pt_temp(1.3851).unwrap(); // the CVD's 100 °C point
        assert!((t - 100.0).abs() < 0.5, "{t}");
        let t = pt_temp(0.6026).unwrap(); // and its -100 °C point
        assert!((t + 100.0).abs() < 0.5, "{t}");
    }

    #[test]
    fn the_ntc_follows_the_beta_model() {
        let t = ntc_temp(10_000.0, 10_000.0, 3950.0).unwrap(); // R25: 25 °C by definition
        assert!((t - 25.0).abs() < 0.01, "{t}");
        let t = ntc_temp(1_800.0, 10_000.0, 3950.0).unwrap(); // warmer: less resistance
        assert!((t - 69.3).abs() < 1.0, "{t}");
    }
}
