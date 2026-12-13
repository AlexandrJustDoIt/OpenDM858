// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings kept across restarts: where they live, reading them back and writing them.

use std::path::PathBuf;

use opendm858_dmm::{Function, Rate};

use crate::theme::ThemeId;

use super::{App, ValueFont};

impl App {
    /// The settings file given by `OPEN_DM_STATE_PATH`, if any.
    pub fn state_path_from_env() -> Option<PathBuf> {
        std::env::var("OPEN_DM_STATE_PATH").ok().filter(|p| !p.is_empty()).map(PathBuf::from)
    }

    /// Where the running meter keeps its settings: `OPEN_DM_STATE_PATH`, else the first of the known places whose
    /// folder exists.
    pub fn default_state_path() -> PathBuf {
        if let Some(p) = Self::state_path_from_env() {
            return p;
        }
        for p in ["/data/opendm858/state.txt", "/var/lib/opendm858/state.txt", "/tmp/opendm858-state.txt"] {
            // prefer existing parent or writable-looking locations; saving will also try to create dirs
            if std::path::Path::new(p).exists() || std::path::Path::new(p).parent().map(|d| d.exists()).unwrap_or(false) {
                return PathBuf::from(p);
            }
        }
        // default to /data/opendm858/state.txt; save will be best-effort
        PathBuf::from("/data/opendm858/state.txt")
    }

    pub(super) fn restore_saved_state(&mut self) {
        let Some(path) = self.state_file.as_ref() else { return };
        // this meter's own calibration of its panel, beside the state (tools/dm858/gamma-cal.py writes it); without
        // one, or with one that does not read, the DM858's built-in one stays
        if let Some(cal) = path.parent().and_then(|d| std::fs::read_to_string(d.join("gamma-cal.txt")).ok()).and_then(|c| super::Gamma::parse_cal(&c)) {
            self.gamma.cal = Some(cal);
        }
        let Ok(text) = std::fs::read_to_string(path) else { return };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "function" => {
                        let v = v.trim();
                        if let Some(f) = Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(v)) {
                            if self.meter.settings().function != f {
                                self.meter.set_function(f);
                            }
                        }
                    }
                    "theme" => {
                        if let Some(id) = ThemeId::parse(v.trim()) {
                            self.theme_id = id;
                            self.theme = id.theme();
                        }
                    }
                    "cont_threshold" => {
                        if let Ok(v) = v.trim().parse::<f64>() {
                            if v.is_finite() && v > 0.0 {
                                self.cont_threshold = v;
                            }
                        }
                    }
                    "brightness" => {
                        if let Ok(v) = v.trim().parse::<i32>() {
                            self.brightness = v.clamp(1, 100) as u8;
                        }
                    }
                    "trend_ms" => {
                        if let Ok(v) = v.trim().parse::<u64>() {
                            self.trend_ms = match v { 0 | 20 | 50 | 100 | 200 | 400 => v, _ => 0 };
                        }
                    }
                    "rate" => {
                        if let Some(r) = Rate::parse(v) {
                            self.meter.set_rate(r);
                        }
                    }
                    "sensor" => {
                        if let Some(t) = opendm858_hal::dm858::sensor::SensorType::ALL
                            .iter()
                            .find(|t| t.name().eq_ignore_ascii_case(v.trim()))
                        {
                            self.meter.set_sensor_type(*t);
                        }
                    }
                    "ntc_r25" | "ntc_beta" | "diode_vf_uv" | "diode_tc_uv" | "diode_tref_mc" => {
                        let mut ntc = self.meter.settings().ntc;
                        let mut d = self.meter.settings().diode;
                        let n = v.trim().parse::<i64>().ok();
                        match (k.trim(), n) {
                            ("ntc_r25", Some(n)) if (10..=10_000_000).contains(&n) => ntc.r25_ohm = n as u32,
                            ("ntc_beta", Some(n)) if (1000..=10_000).contains(&n) => ntc.beta_k = n as u32,
                            ("diode_vf_uv", Some(n)) if (100_000..=1_500_000).contains(&n) => d.vf_uv = n as u32,
                            ("diode_tc_uv", Some(n)) if (-10_000..=-100).contains(&n) => d.tc_uv = n as i32,
                            ("diode_tref_mc", Some(n)) if (-50_000..=150_000).contains(&n) => d.tref_mc = n as i32,
                            _ => {}
                        }
                        self.meter.set_ntc(ntc);
                        self.meter.set_diode(d);
                    }
                    "value_font" => {
                        if let Some(vf) = ValueFont::ALL.iter().find(|vf| vf.name().eq_ignore_ascii_case(v.trim())) {
                            self.value_font = *vf;
                        }
                    }
                    // checked against the faces there are once the UI has found them (App::set_value_faces)
                    "value_face" | "digits" if !v.trim().is_empty() => self.value_face = v.trim().to_string(),
                    "boot_default" => {
                        self.boot_default = matches!(v.trim(), "1" | "true" | "on" | "yes");
                    }
                    "remote" => {
                        self.remote_on = matches!(v.trim(), "1" | "true" | "on" | "yes");
                    }
                    "chop" => {
                        let chop = matches!(v.trim(), "1" | "true" | "on" | "yes");
                        self.meter.set_chop(chop);
                    }
                    "limit_on" => {
                        self.limit_on = matches!(v.trim(), "1" | "true" | "on" | "yes");
                    }
                    "limit_lo" => { if let Ok(v) = v.trim().parse() { self.limit_lo = v; } }
                    "cont_hold_ms" => {
                        if let Ok(n) = v.trim().parse::<u32>() {
                            if super::CONT_HOLD_STEPS.contains(&n) {
                                self.cont_hold_ms = n;
                            }
                        }
                    }
                    "chart_view" => {
                        self.chart.view = if v.trim() == "histogram" { super::ChartView::Histogram } else { super::ChartView::Trend };
                    }
                    "hist_bins" => {
                        if let Ok(n) = v.trim().parse::<u32>() {
                            if super::BIN_STEPS.contains(&n) {
                                self.chart.bins = n;
                            }
                        }
                    }
                    "value_fill" => self.value_fill = v.trim().parse::<u16>().ok().filter(|p| (30..=300).contains(p)),
                    "game_best" => self.game_best = v.trim().parse().unwrap_or(0),
                    "blocks_best" => self.blocks_best = v.trim().parse().unwrap_or(0),
                    "trend_y" => self.trend_scale_on = matches!(v.trim(), "1" | "true" | "on" | "yes"),
                    "trend_y_scale" => {
                        // function,low,high
                        let p: Vec<&str> = v.split(',').map(str::trim).collect();
                        if let [f, lo, hi] = p[..] {
                            let f = Function::ALL.into_iter().find(|g| g.name().eq_ignore_ascii_case(f));
                            if let (Some(f), Ok(lo), Ok(hi)) = (f, lo.parse::<f64>(), hi.parse::<f64>()) {
                                if lo.is_finite() && hi.is_finite() && lo < hi {
                                    self.trend_scale = Some((f, lo, hi));
                                }
                            }
                        }
                    }
                    "gamma" => self.gamma.on = matches!(v.trim(), "1" | "true" | "on" | "yes"),
                    "gamma_points" => {
                        if let Some(p) = super::Gamma::parse_points(v) {
                            self.gamma.points = p;
                        }
                    }
                    "game_sound" => self.game_sound = !matches!(v.trim(), "0" | "false" | "off" | "no"),
                    "bargraph" => self.bargraph = !matches!(v.trim(), "0" | "false" | "off" | "no"),
                    "scpi_idn" => self.scpi_idn_hp = v.trim().eq_ignore_ascii_case("34401A"),
                    "limit_hi" => { if let Ok(v) = v.trim().parse() { self.limit_hi = v; } }
                    _ => {
                        self.net.apply_kv(k.trim(), v);
                    }
                }
            } else {
                // backward compat: bare function name on first line
                if let Some(f) = Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(line)) {
                    if self.meter.settings().function != f {
                        self.meter.set_function(f);
                    }
                }
            }
        }
    }

    pub(super) fn save_state(&self) {
        let Some(path) = self.state_file.as_ref() else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut content = format!(
            "function={}\ntheme={}\ncont_threshold={}\nbrightness={}\ntrend_ms={}\nrate={}\nsensor={}\nvalue_font={}\nvalue_face={}\nboot_default={}\nremote={}\nchop={}\nlimit_on={}\nlimit_lo={}\nlimit_hi={}\n",
            self.meter.settings().function.name(),
            self.theme_id.key(),
            self.cont_threshold,
            self.brightness,
            self.trend_ms,
            self.meter.settings().rate.word(),
            self.meter.settings().sensor_type.name(),
            self.value_font.name(),
            self.value_face,
            if self.boot_default { "on" } else { "off" },
            if self.remote_on { "on" } else { "off" },
            if self.meter.settings().chop { "on" } else { "off" },
            if self.limit_on { "on" } else { "off" },
            self.limit_lo,
            self.limit_hi
        );
        content.push_str(&format!(
            "cont_hold_ms={}\nscpi_idn={}\nchart_view={}\nhist_bins={}\nbargraph={}\nvalue_fill={}\ngame_best={}\nblocks_best={}\ngame_sound={}\ngamma={}\ngamma_points={}\ntrend_y={}\ntrend_y_scale={}\n",
            self.cont_hold_ms,
            if self.scpi_idn_hp { "34401A" } else { "DM858" },
            self.chart.view.name(),
            self.chart.bins,
            if self.bargraph { "on" } else { "off" },
            self.value_fill.map_or(String::new(), |p| p.to_string()),
            self.game_best,
            self.blocks_best,
            if self.game_sound { "on" } else { "off" },
            if self.gamma.on { "on" } else { "off" },
            self.gamma.points_text(),
            if self.trend_scale_on { "on" } else { "off" },
            self.trend_scale.map_or(String::new(), |(f, lo, hi)| format!("{},{lo:e},{hi:e}", f.name()))
        ));
        let (ntc, d) = (self.meter.settings().ntc, self.meter.settings().diode);
        content.push_str(&format!(
            "ntc_r25={}\nntc_beta={}\ndiode_vf_uv={}\ndiode_tc_uv={}\ndiode_tref_mc={}\n",
            ntc.r25_ohm, ntc.beta_k, d.vf_uv, d.tc_uv, d.tref_mc
        ));
        content.push_str(&self.net.save_lines());
        let _ = std::fs::write(path, content);
    }
}
