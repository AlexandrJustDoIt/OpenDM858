// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Temperature sensor conversions: the ITS-90 thermocouple inverse functions (all eight
//! letter-designated types), the platinum RTD on its standard's Callendar-Van Dusen curve ([`rtd_temp`],
//! [`RtdCurve`]), thermistors on the YSI 44000 series' Steinhart-Hart curves ([`steinhart_hart_temp`]) or the beta
//! model ([`ntc_temp`]); the thermocouple curves are the NIST ITS-90 inverse functions of `tc_tables.rs`.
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
    /// Platinum RTD, on its standard's curve ([`RtdCurve`]).
    Rtd,
    /// NTC thermistor: a YSI curve ([`ThermistorCurve`]) or the beta model.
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
        matches!(self, Self::TcB | Self::TcE | Self::TcJ | Self::TcK | Self::TcN | Self::TcR | Self::TcS | Self::TcT)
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

/// A platinum RTD's curve: the Callendar-Van Dusen coefficients of its standard, as the stock DM858 has them. The
/// stock names the second "389", but its coefficients are DIN 43760's: alpha 0.003850 like IEC 60751's, with a B and a
/// C of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RtdCurve {
    /// IEC 60751 (EN 60751), alpha 0.003850: -200 to 850 C.
    #[default]
    Iec60751,
    /// DIN 43760, alpha 0.003850: -200 to 660 C.
    Din43760,
    /// Alpha 0.003911, the American industrial curve: -200 to 660 C.
    Us3911,
    /// Alpha 0.003926, the ITS-90 laboratory grade: -200 to 660 C.
    Its3926,
}

impl RtdCurve {
    pub const ALL: [RtdCurve; 4] = [RtdCurve::Iec60751, RtdCurve::Din43760, RtdCurve::Us3911, RtdCurve::Its3926];

    /// A and B (above and below 0 C) and C (below 0 C only) of R/R0 = 1 + A t + B t^2 + C (t - 100) t^3.
    pub const fn coefficients(self) -> (f64, f64, f64) {
        match self {
            RtdCurve::Iec60751 => (3.9083e-3, -5.775e-7, -4.183e-12),
            RtdCurve::Din43760 => (3.908e-3, -5.8019e-7, -4.2735e-12),
            RtdCurve::Us3911 => (3.9692e-3, -5.8495e-7, -4.2325e-12),
            RtdCurve::Its3926 => (3.9848e-3, -5.87e-7, -4.0e-12),
        }
    }

    /// The curve's alpha, (R100 / R0 - 1) / 100 per kelvin, as its standard states it.
    pub const fn alpha(self) -> f64 {
        match self {
            RtdCurve::Iec60751 => 0.003_850_55,
            RtdCurve::Din43760 => 0.003_85,
            RtdCurve::Us3911 => 0.003_911,
            RtdCurve::Its3926 => 0.003_926,
        }
    }

    /// The top of the curve's span (C): IEC 60751's reaches 850 C, the others 660 C, as the stock reads them.
    pub const fn max_c(self) -> f64 {
        match self {
            RtdCurve::Iec60751 => 850.0,
            _ => 660.0,
        }
    }

    /// The curve's name: its alpha and, where two share one, its standard.
    pub const fn name(self) -> &'static str {
        match self {
            RtdCurve::Iec60751 => "385 (IEC 60751)",
            RtdCurve::Din43760 => "385 (DIN 43760)",
            RtdCurve::Us3911 => "391",
            RtdCurve::Its3926 => "392",
        }
    }

    /// The word the settings file keeps it by.
    pub const fn word(self) -> &'static str {
        match self {
            RtdCurve::Iec60751 => "iec385",
            RtdCurve::Din43760 => "din385",
            RtdCurve::Us3911 => "391",
            RtdCurve::Its3926 => "392",
        }
    }

    pub fn from_word(w: &str) -> Option<RtdCurve> {
        RtdCurve::ALL.into_iter().find(|c| c.word() == w)
    }
}

/// The lowest temperature of every RTD curve (C).
pub const RTD_MIN_C: f64 = -200.0;

/// R/R0 of an RTD at `t` C on `curve` (the Callendar-Van Dusen equation; the C term below 0 C only).
pub fn rtd_ratio(t: f64, curve: RtdCurve) -> f64 {
    let (a, b, c) = curve.coefficients();
    let below = if t < 0.0 { c * (t - 100.0) * t * t * t } else { 0.0 };
    1.0 + t * (a + t * b) + below
}

/// A platinum RTD's temperature (C) from its resistance ratio R/R0 on `curve`; `None` outside the curve's span
/// (-200 C to [`RtdCurve::max_c`]). At and above 0 C the quadratic's root, written without the textbook form's
/// cancellation; below it Newton's method on the whole equation, from that root.
pub fn rtd_temp(ratio: f64, curve: RtdCurve) -> Option<f64> {
    let (a, b, c) = curve.coefficients();
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    let disc = a * a + 4.0 * b * (ratio - 1.0);
    if disc < 0.0 {
        // past the parabola's top: no temperature gives so much resistance
        return None;
    }
    let mut t = 2.0 * (ratio - 1.0) / (a + disc.sqrt());
    if ratio < 1.0 {
        for _ in 0..20 {
            let f = 1.0 + t * (a + t * b) + c * (t - 100.0) * t * t * t - ratio;
            let d = a + 2.0 * b * t + c * t * t * (4.0 * t - 300.0);
            let step = f / d;
            t -= step;
            if step.abs() < 1e-9 {
                break;
            }
        }
    }
    (RTD_MIN_C..=curve.max_c()).contains(&t).then_some(t)
}

/// A thermistor curve: the Steinhart-Hart coefficients of a YSI 44000-series part, as the stock DM858 has them (its
/// thermistor types, 2.2 to 30 kOhm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThermistorCurve {
    /// 2252 ohm at 25 C.
    Ysi44004,
    /// 3000 ohm at 25 C.
    Ysi44005,
    /// 5000 ohm at 25 C.
    Ysi44007,
    /// 10 kohm at 25 C.
    Ysi44006,
    /// 30 kohm at 25 C.
    Ysi44008,
}

impl ThermistorCurve {
    pub const ALL: [ThermistorCurve; 5] = [
        ThermistorCurve::Ysi44004,
        ThermistorCurve::Ysi44005,
        ThermistorCurve::Ysi44007,
        ThermistorCurve::Ysi44006,
        ThermistorCurve::Ysi44008,
    ];

    /// A, B and C of 1/T = A + B ln R + C (ln R)^3 (T in kelvin, R in ohm).
    pub const fn coefficients(self) -> (f64, f64, f64) {
        match self {
            ThermistorCurve::Ysi44004 => (1.468e-3, 2.383e-4, 1.007e-7),
            ThermistorCurve::Ysi44005 => (1.403e-3, 2.373e-4, 9.827e-8),
            ThermistorCurve::Ysi44007 => (1.285e-3, 2.362e-4, 9.285e-8),
            ThermistorCurve::Ysi44006 => (1.032e-3, 2.387e-4, 1.58e-7),
            ThermistorCurve::Ysi44008 => (9.376e-4, 2.208e-4, 1.276e-7),
        }
    }

    /// The part's nominal resistance at 25 C (ohm).
    pub const fn r25(self) -> f64 {
        match self {
            ThermistorCurve::Ysi44004 => 2252.0,
            ThermistorCurve::Ysi44005 => 3000.0,
            ThermistorCurve::Ysi44007 => 5000.0,
            ThermistorCurve::Ysi44006 => 10_000.0,
            ThermistorCurve::Ysi44008 => 30_000.0,
        }
    }

    /// The YSI part it is.
    pub const fn part(self) -> &'static str {
        match self {
            ThermistorCurve::Ysi44004 => "YSI 44004",
            ThermistorCurve::Ysi44005 => "YSI 44005",
            ThermistorCurve::Ysi44007 => "YSI 44007",
            ThermistorCurve::Ysi44006 => "YSI 44006",
            ThermistorCurve::Ysi44008 => "YSI 44008",
        }
    }

    /// The word the settings file keeps it by.
    pub const fn word(self) -> &'static str {
        match self {
            ThermistorCurve::Ysi44004 => "ysi44004",
            ThermistorCurve::Ysi44005 => "ysi44005",
            ThermistorCurve::Ysi44007 => "ysi44007",
            ThermistorCurve::Ysi44006 => "ysi44006",
            ThermistorCurve::Ysi44008 => "ysi44008",
        }
    }

    pub fn from_word(w: &str) -> Option<ThermistorCurve> {
        ThermistorCurve::ALL.into_iter().find(|c| c.word() == w)
    }
}

/// A thermistor's temperature (C) on its Steinhart-Hart curve: 1/T = A + B ln R + C (ln R)^3; `None` outside -80 to
/// 150 C, the series' span.
pub fn steinhart_hart_temp(r: f64, curve: ThermistorCurve) -> Option<f64> {
    if !r.is_finite() || r <= 0.0 {
        return None;
    }
    let (a, b, c) = curve.coefficients();
    let x = r.ln();
    let t = 1.0 / (a + x * (b + c * x * x)) - 273.15;
    (-80.0..=150.0).contains(&t).then_some(t)
}

/// NTC, beta model: R (ohm) -> C (`None` outside -55..300 C).
pub fn ntc_temp(r: f64, r25: f64, beta: f64) -> Option<f64> {
    if !r.is_finite() || r <= 0.0 {
        return None;
    }
    let t = 1.0 / (1.0 / 298.15 + (r / r25).ln() / beta) - 273.15;
    (-55.0..=300.0).contains(&t).then_some(t)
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
        let c = RtdCurve::Iec60751;
        assert_eq!(rtd_temp(1.0, c), Some(0.0));
        // IEC 60751's table: 138.5055 ohm at 100 C, 60.2558 ohm at -100 C, 390.4811 ohm at 850 C (a Pt100)
        for (ratio, t) in [(1.385055, 100.0), (0.602558, -100.0), (3.904811, 850.0)] {
            let got = rtd_temp(ratio, c).unwrap();
            assert!((got - t).abs() < 2e-3, "{ratio}: {got} C");
        }
        assert_eq!(rtd_temp(3.95, c), None, "past 850 C");
        assert_eq!(rtd_temp(0.17, c), None, "under -200 C");
    }

    #[test]
    fn every_rtd_curve_undoes_its_equation_over_its_span() {
        for curve in RtdCurve::ALL {
            let (a, b, _) = curve.coefficients();
            // its alpha: what R/R0 gains from 0 to 100 C, a hundredth of it a kelvin - the standard's, to the digits
            // it states (391's 0.003911: within half a millionth)
            let alpha = a + 100.0 * b;
            assert!((alpha - curve.alpha()).abs() <= 5e-7, "{curve:?}: alpha {alpha}");
            let mut t = RTD_MIN_C;
            while t <= curve.max_c() {
                let back = rtd_temp(rtd_ratio(t, curve), curve).unwrap();
                assert!((back - t).abs() < 1e-6, "{curve:?} at {t} C: {back}");
                t += 0.5;
            }
            assert_eq!(rtd_temp(rtd_ratio(curve.max_c() + 1.0, curve), curve), None, "{curve:?} past its top");
        }
        // the stock's own limits: R at the curves' tops (a Pt100)
        for (curve, r) in [
            (RtdCurve::Iec60751, 390.49),
            (RtdCurve::Din43760, 332.65),
            (RtdCurve::Us3911, 336.49),
            (RtdCurve::Its3926, 337.43),
        ] {
            assert!((100.0 * rtd_ratio(curve.max_c(), curve) - r).abs() < 0.01, "{curve:?}");
        }
    }

    #[test]
    fn the_thermistor_curves_are_the_ysi_parts() {
        for curve in ThermistorCurve::ALL {
            // its nominal resistance reads 25 C within the series' interchangeability (0.1 C)
            let t = steinhart_hart_temp(curve.r25(), curve).unwrap();
            assert!((t - 25.0).abs() < 0.1, "{curve:?}: {t} C");
            // a warmer part has less resistance
            assert!(steinhart_hart_temp(curve.r25() / 2.0, curve).unwrap() > t);
        }
        assert_eq!(steinhart_hart_temp(0.0, ThermistorCurve::Ysi44006), None);
        assert_eq!(steinhart_hart_temp(1.0, ThermistorCurve::Ysi44006), None, "far past the span");
    }

    #[test]
    fn the_ntc_follows_the_beta_model() {
        let t = ntc_temp(10_000.0, 10_000.0, 3950.0).unwrap(); // R25: 25 °C by definition
        assert!((t - 25.0).abs() < 0.01, "{t}");
        let t = ntc_temp(1_800.0, 10_000.0, 3950.0).unwrap(); // warmer: less resistance
        assert!((t - 69.3).abs() < 1.0, "{t}");
    }
}
