// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Temperature sensor conversions: the ITS-90 thermocouple inverse functions (all eight
//! letter-designated types), the platinum RTD (IEC 60751 Callendar-Van Dusen) and the NTC beta
//! model. The RTD is `pt_temp` (IEC 60751) and the NTC `ntc_temp` (the beta model);
//! the thermocouple curves are the NIST ITS-90 inverse functions of `tc_tables.rs`.
//!
//! The cold-junction and mV circuit constants in `stock_hw.rs` are provisional for the DM858 until
//! they are measured on a unit (docs/dm858-hy3131.md, the mode queue).

use super::{tc_forward, tc_tables};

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
    /// A silicon diode (a 1N4148) as sensor: its forward voltage in the diode function falls about 2 mV per kelvin.
    Diode,
    /// User-defined sensor (a raw source for now).
    User,
}

impl SensorType {
    pub const ALL: [SensorType; 12] = [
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
        SensorType::Diode,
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
            Self::Diode => "1N4148",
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

    /// The ITS-90 reference function of a thermocouple type.
    fn reference(self) -> Option<tc_forward::TcReference> {
        Some(match self {
            Self::TcB => tc_forward::REF_B,
            Self::TcE => tc_forward::REF_E,
            Self::TcJ => tc_forward::REF_J,
            Self::TcK => tc_forward::REF_K,
            Self::TcN => tc_forward::REF_N,
            Self::TcR => tc_forward::REF_R,
            Self::TcS => tc_forward::REF_S,
            Self::TcT => tc_forward::REF_T,
            _ => return None,
        })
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

/// Thermocouple: degrees C -> the EMF in mV against a 0 C junction, by the ITS-90 reference function (`None` outside
/// its range). Where two subranges meet, the lower one is taken; the functions agree there.
pub fn tc_emf(ty: SensorType, t: f64) -> Option<f64> {
    let sub = ty.reference()?.iter().find(|s| t >= s.t0 && t <= s.t1)?;
    let mut e = 0.0;
    for &c in sub.c.iter().rev() {
        e = e * t + c;
    }
    if let Some([a0, a1, a2]) = sub.exp {
        e += a0 * (a1 * (t - a2) * (t - a2)).exp();
    }
    Some(e)
}

/// Thermocouple with its cold junction at `t_cj` degrees C: the hot junction's temperature from the measured EMF in mV.
/// The compensation is added in the EMF domain, where it is exact: E(t) = E_measured + E(t_cj). Adding the cold
/// junction's temperature to the temperature of the measured EMF instead is wrong by the curve's non-linearity (for
/// type K at 500 C against a 25 C junction, 1.5 C).
pub fn tc_compensated(ty: SensorType, mv: f64, t_cj: f64) -> Option<f64> {
    tc_temp(ty, mv + tc_emf(ty, t_cj)?)
}

/// Platinum RTD, IEC 60751 Callendar-Van Dusen: R/R0 -> °C (`None` outside -200..850 °C). T >= 0
/// closed form (written without the cancellation of the textbook quadratic), T < 0 Newton on the
/// full equation.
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

/// NTC, Beta model: R (ohm) -> °C (`None` outside -55..300 °C).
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

    const TC: [SensorType; 8] = [
        SensorType::TcB,
        SensorType::TcE,
        SensorType::TcJ,
        SensorType::TcK,
        SensorType::TcN,
        SensorType::TcR,
        SensorType::TcS,
        SensorType::TcT,
    ];

    fn tc(letter: char) -> SensorType {
        TC["BEJKNRST".find(letter).unwrap()]
    }

    #[test]
    fn the_reference_functions_give_nist_s_tables() {
        // every 50 C and every subrange bound of NIST's reference tables, to their microvolt
        for &(letter, t, mv) in tc_forward::TABLE {
            let e = tc_emf(tc(letter), t as f64).unwrap();
            assert!((e - mv).abs() <= 0.000_5 + 1e-9, "type {letter} at {t} C: {e:.6} mV, NIST {mv}");
        }
        assert!(tc_forward::TABLE.len() > 200);
        assert_eq!(tc_emf(SensorType::TcK, 1400.0), None, "outside the function's range");
        assert_eq!(tc_emf(SensorType::Rtd, 20.0), None);
    }

    #[test]
    fn the_inverse_functions_undo_the_reference_functions() {
        // NIST states the inverse functions' errors: within 0.06 C for every type and subrange
        let mut checked = 0;
        for ty in TC {
            for tenth in -2700..=18200 {
                let t = tenth as f64 / 10.0;
                let Some(e) = tc_emf(ty, t) else { continue };
                let Some(back) = tc_temp(ty, e) else { continue };
                assert!((back - t).abs() <= 0.06 + 1e-6, "{ty:?} at {t} C comes back as {back} C");
                checked += 1;
            }
        }
        assert!(checked > 80_000, "{checked}");
    }

    #[test]
    fn the_cold_junction_is_compensated_in_the_emf_domain() {
        // a K junction at 500 C read against a 25 C cold junction: the meter sees E(500) - E(25)
        let mv = tc_emf(SensorType::TcK, 500.0).unwrap() - tc_emf(SensorType::TcK, 25.0).unwrap();
        let t = tc_compensated(SensorType::TcK, mv, 25.0).unwrap();
        assert!((t - 500.0).abs() < 0.06, "{t}");
        let naive = tc_temp(SensorType::TcK, mv).unwrap() + 25.0;
        assert!((naive - 501.5).abs() < 0.1, "adding temperatures misses by the curve's bend: {naive}");
    }

    #[test]
    fn the_sensor_menu_lists_every_type() {
        assert_eq!(SensorType::ALL.len(), 12);
        assert_eq!(SensorType::TcK.name(), "TC K");
        assert_eq!(SensorType::Diode.name(), "1N4148");
        assert!(SensorType::TcB.is_tc());
        assert!(!SensorType::Rtd.is_tc() && !SensorType::Diode.is_tc());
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
