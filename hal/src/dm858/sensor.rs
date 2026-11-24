// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Temperature sensor conversions: the K thermocouple table, the platinum RTD (IEC 60751
//! Callendar-Van Dusen) and the NTC beta model. Ported from opendm40 (`firmware/src/dmm.rs`,
//! `TC_K_MV`, `pt_temp`, `ntc_temp`) — the same HY3131-based meters.
//!
//! The thermocouple table and the `t = t_cj - 26 + t_tc` chain around it are the DM40's; the
//! cold-junction and mV circuit constants in `stock_hw.rs` are provisional for the DM858 until they
//! are measured on a unit (docs/dm858-hy3131.md, the mode queue).

/// The K thermocouple's EMF in mV per 100 °C from -200 °C (index 2 = 0 °C): opendm40's `TC_K_MV`,
/// interpolated linearly between the points.
const TC_K_MV: [f32; 16] = [
    -6.942, -4.8, -1.051, 3.044, 7.087, 11.157, 15.346, 19.592, 23.854, 28.077, 32.223, 36.274,
    40.224, 44.067, 47.786, 51.358,
];

/// K thermocouple: EMF in mV -> °C (opendm40's table interpolation).
pub fn tc_k_temp(mv: f32) -> f32 {
    let mut i = 1;
    while i < 14 && TC_K_MV[i + 1] < mv {
        i += 1;
    }
    (i as f32 - 2.0 + (mv - TC_K_MV[i]) / (TC_K_MV[i + 1] - TC_K_MV[i])) * 100.0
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
    fn the_k_table_interpolates_its_own_points() {
        assert!((tc_k_temp(-1.051) - 0.0).abs() < 0.5);
        assert!((tc_k_temp(3.044) - 100.0).abs() < 0.5);
        assert!((tc_k_temp(7.087) - 200.0).abs() < 0.5);
        assert!((tc_k_temp(-4.8) + 100.0).abs() < 0.5);
        // linear between the points: the middle of 100..200 °C is 150 °C
        assert!((tc_k_temp((3.044 + 7.087) / 2.0) - 150.0).abs() < 0.5);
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
