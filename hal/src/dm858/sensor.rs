// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Temperature sensor conversions: the ITS-90 thermocouple inverse functions (all eight
//! letter-designated types), the platinum RTD (IEC 60751 Callendar-Van Dusen) and the NTC beta
//! model. The RTD is `pt_temp` (IEC 60751) and the NTC `ntc_temp` (the beta model);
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
    /// NTC thermistor (the beta model with the R25 and B of [`NtcParams`]): measured as 2-wire resistance.
    Thermistor,
    /// User-defined sensor (a raw source for now).
    User,
    /// A silicon diode (1N4148) as sensor: its forward voltage in the diode function, falling about 2 mV/K
    /// ([`DiodeParams`]).
    Diode,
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
        SensorType::User,
        SensorType::Diode,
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
            Self::Diode => "1N4148",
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

/// An NTC's characteristics: its resistance at 25 °C and its B constant (the beta model).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NtcParams {
    pub r25_ohm: u32,
    pub beta_k: u32,
}

impl Default for NtcParams {
    fn default() -> Self {
        NTC_PRESETS[0].params
    }
}

impl NtcParams {
    /// R (ohm) -> °C, `None` outside -55..300 °C.
    pub fn temp(self, r: f64) -> Option<f64> {
        ntc_temp(r as f32, self.r25_ohm as f32, self.beta_k as f32).map(f64::from)
    }

    /// `10k B3950`
    pub fn label(self) -> String {
        format!("{} B{}", fmt_ohm(self.r25_ohm), self.beta_k)
    }

    /// The top bar's: the preset's short name, or `NTC 10k/3950`.
    pub fn short(self) -> String {
        match self.preset() {
            Some(p) => p.short.to_string(),
            None => format!("NTC {}/{}", fmt_ohm(self.r25_ohm), self.beta_k),
        }
    }

    /// The preset these are, if any.
    pub fn preset(self) -> Option<&'static NtcPreset> {
        NTC_PRESETS.iter().find(|p| p.params == self)
    }
}

/// `10k`, `2.252k`, `470`, `1M`
pub fn fmt_ohm(r: u32) -> String {
    let (v, p) = if r >= 1_000_000 { (r as f64 / 1e6, "M") } else if r >= 1000 { (r as f64 / 1e3, "k") } else { (r as f64, "") };
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s}{p}")
}

/// A popular NTC: a name for the list, the part (maker and type), its R25 and B.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NtcPreset {
    pub name: &'static str,
    /// The top bar's short name.
    pub short: &'static str,
    pub part: &'static str,
    pub params: NtcParams,
}

const fn ntc(name: &'static str, short: &'static str, part: &'static str, r25_ohm: u32, beta_k: u32) -> NtcPreset {
    NtcPreset { name, short, part, params: NtcParams { r25_ohm, beta_k } }
}

/// The popular NTCs: the generic probes, and makers' parts with their datasheet B (the B25/xx their datasheet
/// gives as the main constant).
pub const NTC_PRESETS: [NtcPreset; 9] = [
    ntc("NTC 10k B3950", "NTC 10k/3950", "generic probe (B25/50 3950 K)", 10_000, 3950),
    ntc("NTC 10k 103AT-2", "NTC 103AT-2", "Semitec 103AT-2 (B25/85 3435 K)", 10_000, 3435),
    ntc("NTC 10k NCP18XH103", "NTC NCP18XH", "Murata NCP18XH103 (B25/50 3380 K)", 10_000, 3380),
    ntc("NTC 10k NTCLE100", "NTC NTCLE100", "Vishay NTCLE100E3103 (B25/85 3977 K)", 10_000, 3977),
    ntc("NTC 10k B57861S", "NTC B57861S", "TDK B57861S0103 (B25/100 3988 K)", 10_000, 3988),
    ntc("NTC 5.6k 562CT-4", "NTC 562CT-4", "Semitec 562CT-4 (B25/85 3200 K)", 5_600, 3200),
    ntc("NTC 100k B3950", "NTC 100k/3950", "generic 3D-printer probe (3950 K)", 100_000, 3950),
    ntc("NTC 100k B57560G", "NTC B57560G", "TDK B57560G104 (B25/100 4092 K)", 100_000, 4092),
    ntc("NTC 100k 104GT-2", "NTC 104GT-2", "Semitec 104GT-2 (B25/85 4267 K)", 100_000, 4267),
];

/// A diode sensor's line: its forward voltage at a reference temperature (in the meter's diode function, i.e. at
/// its test current) and the slope. A diode's own Vf differs by some 10 mV from part to part, so it is set with a
/// one-point calibration at a known temperature; the slope of a 1N4148 is near -2 mV/K.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiodeParams {
    /// Vf at `tref` in microvolts.
    pub vf_uv: u32,
    /// The slope in microvolts per kelvin (negative).
    pub tc_uv: i32,
    /// The reference temperature in milli-degrees C.
    pub tref_mc: i32,
}

impl Default for DiodeParams {
    fn default() -> Self {
        Self { vf_uv: 620_000, tc_uv: -2_000, tref_mc: 25_000 }
    }
}

impl DiodeParams {
    /// Vf (V) -> °C, `None` outside -60..200 °C (or no slope).
    pub fn temp(self, vf: f64) -> Option<f64> {
        if self.tc_uv == 0 || !vf.is_finite() {
            return None;
        }
        let t = self.tref_mc as f64 / 1000.0 + (vf * 1e6 - self.vf_uv as f64) / self.tc_uv as f64;
        (-60.0..=200.0).contains(&t).then_some(t)
    }

    /// Calibrated: `vf` (V) is what the diode reads at `t` °C.
    pub fn calibrated(self, vf: f64, t: f64) -> Self {
        Self { vf_uv: (vf * 1e6).round().clamp(0.0, 4e9) as u32, tref_mc: (t * 1000.0).round() as i32, ..self }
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
    fn an_ntc_reads_25_c_at_its_r25_and_follows_its_b() {
        let p = NtcParams { r25_ohm: 10_000, beta_k: 3950 };
        assert!((p.temp(10_000.0).unwrap() - 25.0).abs() < 1e-3);
        // the beta model's 0 °C point of a 10k/3950
        let r0 = 10_000.0 * (3950.0f64 * (1.0 / 273.15 - 1.0 / 298.15)).exp();
        assert!((p.temp(r0).unwrap()).abs() < 0.01);
        assert!(p.temp(10.0).is_none(), "far beyond 300 °C");
        assert_eq!(p.label(), "10k B3950");
        assert_eq!(fmt_ohm(2252), "2.252k");
        assert!(NTC_PRESETS[1].params.preset().is_some());
        assert_eq!(NtcParams::default(), NTC_PRESETS[0].params);
        // Semitec 562CT-4: 5.6k at 25 °C, B25/85 3200 K - its 85 °C point (beta model) reads back as 85 °C
        let ct = NTC_PRESETS.iter().find(|q| q.short == "NTC 562CT-4").unwrap().params;
        assert_eq!((ct.r25_ohm, ct.beta_k), (5_600, 3200));
        let r85 = 5_600.0 * (3200.0f64 * (1.0 / 358.15 - 1.0 / 298.15)).exp();
        assert!((ct.temp(r85).unwrap() - 85.0).abs() < 0.01);
        assert_eq!(ct.short(), "NTC 562CT-4");
    }

    #[test]
    fn a_diode_reads_its_line_and_a_calibration_moves_it() {
        let d = DiodeParams::default();
        assert!((d.temp(0.620).unwrap() - 25.0).abs() < 1e-9);
        // 2 mV less: a kelvin warmer
        assert!((d.temp(0.618).unwrap() - 26.0).abs() < 1e-6);
        assert!(d.temp(2.0).is_none(), "an open input is no temperature");
        let c = d.calibrated(0.6431, 21.5);
        assert!((c.temp(0.6431).unwrap() - 21.5).abs() < 1e-6);
        assert!((c.temp(0.6231).unwrap() - 31.5).abs() < 1e-6);
    }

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
        assert_eq!(SensorType::ALL.len(), 12);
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
