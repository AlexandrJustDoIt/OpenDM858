// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings kept across restarts: where they live, reading them back and writing them.

use log::error;
use std::path::PathBuf;

use opendm858_dmm::core::limits::Limits;
use opendm858_dmm::{Function, Rate};

use crate::theme::ThemeId;

use super::App;

/// A switch as the settings file writes it (`on`, `off`), or as a person editing it might (`1`/`0`, `true`/`false`,
/// `yes`/`no`); none for anything else, which leaves the setting as it was.
fn switch(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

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
            if std::path::Path::new(p).exists() || std::path::Path::new(p).parent().map(|d| d.exists()).unwrap_or(false)
            {
                return PathBuf::from(p);
            }
        }
        // default to /data/opendm858/state.txt; save will be best-effort
        PathBuf::from("/data/opendm858/state.txt")
    }

    pub(super) fn restore_saved_state(&mut self) {
        let Some(path) = self.state_file.as_ref() else { return };
        let Ok(text) = std::fs::read_to_string(path) else { return };
        for whole in text.lines() {
            let line = whole.trim();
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
                            self.remember_key(f);
                        }
                    }
                    // the resistance and counter keys' variant while another function measures
                    "ohm_key" | "counter_key" => {
                        let f = Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(v.trim()));
                        match (k.trim(), f) {
                            ("ohm_key", Some(f @ (Function::Ohm2 | Function::Ohm4))) => self.ohm_key = f,
                            ("counter_key", Some(f @ (Function::Freq | Function::Period))) => self.counter_key = f,
                            _ => {}
                        }
                    }
                    "theme" => {
                        if let Some(id) = ThemeId::parse(v.trim()) {
                            self.theme_id = id;
                            self.theme = id.theme();
                        }
                    }
                    "db_ref" => {
                        if let Ok(v) = v.trim().parse::<f64>() {
                            if v.is_finite() {
                                self.meter.set_db_ref(v);
                            }
                        }
                    }
                    "dbm_ohm" => {
                        if let Ok(v) = v.trim().parse::<f64>() {
                            if v.is_finite() {
                                self.meter.set_dbm_ohm(v);
                            }
                        }
                    }
                    "cont_threshold" => {
                        if let Ok(v) = v.trim().parse::<f64>() {
                            if v.is_finite() && v > 0.0 {
                                self.meter.set_continuity(v);
                            }
                        }
                    }
                    "beeper" => {
                        if let Some(on) = switch(v) {
                            self.beeper = on;
                            self.meter.set_beeper(on);
                        }
                    }
                    "beeper_hz" => {
                        if let Ok(hz) = v.trim().parse::<u32>() {
                            if (50..=20_000).contains(&hz) {
                                self.beeper_hz = hz;
                                self.meter.set_beeper_tone(hz, false);
                            }
                        }
                    }
                    "brightness" => {
                        if let Ok(v) = v.trim().parse::<i32>() {
                            self.brightness = v.clamp(1, 100) as u8;
                        }
                    }
                    "trend_scale" => {
                        if let Some(scale) = super::TrendScale::parse(v) {
                            self.trend.scale = scale;
                        }
                    }
                    "filter" => {
                        let word = |n: &str| n.to_ascii_lowercase().replace(' ', "");
                        if let Some(i) = super::FILTERS.iter().position(|(n, _, _)| word(n) == v.trim()) {
                            self.meter.set_filter(super::filter_spec(i));
                        }
                    }
                    "trend_span" => {
                        if let Some(span) = super::TrendSpan::parse(v) {
                            self.trend.span = span;
                        }
                    }
                    // the 2ND's view only where there is a 2ND measurement to show; the energy's waits for a power
                    // function (`section_shown`)
                    "section" => {
                        if let Some(section) = super::Section::parse(v) {
                            if section != super::Section::Second || self.has_second() {
                                self.section = section;
                            }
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
                    // checked against the faces there are once the UI has found them (App::set_value_faces)
                    "value_face" | "digits" if !v.trim().is_empty() => self.value_face = v.trim().to_string(),
                    "boot_default" => {
                        if let Some(on) = switch(v) {
                            self.boot_default = on;
                        }
                    }
                    "utc_offset" => {
                        if let Some(min) = super::clock::parse_offset(v) {
                            self.utc_offset_min = min;
                        }
                    }
                    "remote" => {
                        if let Some(on) = switch(v) {
                            self.remote_access.control = on;
                        }
                    }
                    "bar" => {
                        if let Some(on) = switch(v) {
                            self.bar_on = on;
                        }
                    }
                    "scpi" => {
                        if let Some(on) = switch(v) {
                            self.programs.on = on;
                        }
                    }
                    "scpi_language" => {
                        if let Some(l) = opendm858_dmm::scpi::Language::parse(v) {
                            self.programs.language = l;
                        }
                    }
                    // (straight to the meter: the limits beside it were saved in it already)
                    "temp_unit" => {
                        let u = opendm858_dmm::settings::TempUnit::ALL.into_iter().find(|u| u.letter() == v.trim());
                        self.meter.set_temp_unit(u.unwrap_or_default());
                    }
                    "mdns" => {
                        if let Some(on) = switch(v) {
                            self.programs.mdns.on = on;
                        }
                    }
                    "mdns_name" => self.programs.mdns.name = v.trim().chars().take(63).collect(),
                    "host_name" if v.trim().is_empty() || super::valid_host_name(v.trim()) => {
                        self.network.host_name_set = v.trim().to_string()
                    }
                    "chop" => {
                        if let Some(on) = switch(v) {
                            self.meter.set_chop(on);
                        }
                    }
                    "warmup_checks" => {
                        if let Some(on) = switch(v) {
                            self.warmup.checks = on;
                        }
                    }
                    // the sensors' constants: an RTD's R0, a thermistor's R25 and B, a fixed junction's
                    // temperature, the 1N4148's line
                    "ntc_r25" | "ntc_beta" | "rtd_r0" | "junction_c" | "diode_vf" | "diode_t_ref" | "diode_slope" => {
                        if let Ok(x) = v.trim().parse::<f64>() {
                            let mut p = self.meter.sensor_params();
                            let (lo, hi) = opendm858_dmm::core::sensor::JUNCTION_SPAN_C;
                            match k.trim() {
                                "ntc_r25" if x > 0.0 && x.is_finite() => p.ntc_r25 = x,
                                "ntc_beta" if x > 0.0 && x.is_finite() => p.ntc_beta = x,
                                "rtd_r0" if (49.0..=2100.0).contains(&x) => p.rtd_r0 = x,
                                "junction_c" if (lo..=hi).contains(&x) => p.junction_c = x,
                                "diode_vf" if x.is_finite() => p.diode.vf = x,
                                "diode_t_ref" if x.is_finite() => p.diode.t_ref = x,
                                "diode_slope" if x < 0.0 && x.is_finite() => p.diode.slope = x,
                                _ => {}
                            }
                            self.meter.set_sensor_params(p);
                        }
                    }
                    // the RTD's curve, the thermistor's (beta: its R25 and B), the wires, the reference junction
                    "rtd_curve" | "ntc_curve" | "sensor_wires" | "junction_fixed" => {
                        use opendm858_hal::dm858::sensor::{RtdCurve, ThermistorCurve};
                        let mut p = self.meter.sensor_params();
                        match (k.trim(), v.trim()) {
                            ("rtd_curve", w) => p.rtd_curve = RtdCurve::from_word(w).unwrap_or(p.rtd_curve),
                            ("ntc_curve", "beta") => p.ntc_curve = None,
                            ("ntc_curve", w) => p.ntc_curve = ThermistorCurve::from_word(w).or(p.ntc_curve),
                            ("sensor_wires", w) => p.four_wire = w == "4",
                            (_, w) => p.junction_fixed = switch(w).unwrap_or(p.junction_fixed),
                        }
                        self.meter.set_sensor_params(p);
                    }
                    "limit_on" => {
                        if let Some(on) = switch(v) {
                            self.meter.set_limits(Limits { on, ..self.meter.limits() });
                        }
                    }
                    "limit_lo" => {
                        if let Ok(lo) = v.trim().parse() {
                            self.meter.set_limits(Limits { lo, ..self.meter.limits() });
                        }
                    }
                    "limit_hi" => {
                        if let Ok(hi) = v.trim().parse() {
                            self.meter.set_limits(Limits { hi, ..self.meter.limits() });
                        }
                    }
                    // the limit test's sound: words as the settings name them, the steady time in ms within its range
                    "limit_pass" => {
                        use super::limit_sound::{parse, PassSound};
                        if let Some(p) = parse(&PassSound::ALL, PassSound::name, v) {
                            self.limit.sound.pass = p;
                        }
                    }
                    "limit_fail" => {
                        use super::limit_sound::{parse, FailSound};
                        if let Some(f) = parse(&FailSound::ALL, FailSound::name, v) {
                            self.limit.sound.fail = f;
                        }
                    }
                    "limit_steady_ms" => {
                        let (lo, hi) = super::limit_sound::STEADY_RANGE_MS;
                        if let Ok(ms) = v.trim().parse::<u32>() {
                            self.limit.sound.steady_ms = ms.clamp(lo, hi);
                        }
                    }
                    "limit_length" => {
                        use super::limit_sound::{parse, NoteLength};
                        if let Some(l) = parse(&NoteLength::ALL, NoteLength::name, v) {
                            self.limit.sound.length = l;
                        }
                    }
                    "update_channel" => {
                        if let Some(c) = crate::ota::Channel::parse(v) {
                            self.ota.channel = c;
                        }
                    }
                    "update_check" => {
                        if let Some(on) = switch(v) {
                            self.ota.at_start = on;
                        }
                    }
                    "dim_after" => {
                        // minutes, as Display > Dim when idle offers them
                        self.dim_after =
                            v.trim().parse().ok().filter(|m| super::settings::DIM_AFTER.contains(m)).unwrap_or(0);
                    }
                    "input_z" => {
                        if let Some(z) = opendm858_dmm::InputZ::ALL.into_iter().find(|z| z.word() == v.trim()) {
                            self.meter.set_input_z(z);
                        }
                    }
                    "power_sense" => {
                        if let Some(on) = switch(v) {
                            self.meter.set_power_sense(on);
                        }
                    }
                    "cfg_ver" => {
                        // a version by hand, or "auto" for the meter's own
                        let v = v.trim().parse().ok().filter(|v| super::settings::CFG_VERS.contains(v));
                        self.set_cfg_ver(v);
                    }
                    "fuse" => {
                        // the fuses by hand, or "auto" for those the model was sold with
                        self.set_fuses(match v.trim() {
                            "3" => Some(false),
                            "10" => Some(true),
                            _ => None,
                        });
                    }
                    _ => {
                        // (with the spaces it ends with: a Wi-Fi network's name or password may have some)
                        let v = whole.split_once('=').map_or(v, |(_, v)| v);
                        self.network.config.apply_kv(k.trim(), v);
                    }
                }
            } else {
                // backward compat: bare function name on first line
                if let Some(f) = Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(line)) {
                    if self.meter.settings().function != f {
                        self.meter.set_function(f);
                    }
                    self.remember_key(f);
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
            "function={}\ntheme={}\ncont_threshold={}\nbeeper={}\nbrightness={}\ntrend_span={}\ntrend_scale={}\nsection={}\nfilter={}\nrate={}\nsensor={}\nvalue_face={}\nboot_default={}\nremote={}\nchop={}\nlimit_on={}\nlimit_lo={}\nlimit_hi={}\n",
            self.meter.settings().function.name(),
            self.theme_id.key(),
            self.meter.continuity(),
            if self.beeper { "on" } else { "off" },
            self.brightness,
            self.trend.kept_span().word(),
            self.trend.scale.word(),
            self.section.word(),
            super::filter_name(&self.meter.filter()).to_ascii_lowercase().replace(' ', ""),
            self.meter.settings().rate.word(),
            self.meter.settings().sensor_type.name(),
            self.value_face,
            if self.boot_default { "on" } else { "off" },
            if self.remote_access.control { "on" } else { "off" },
            if self.meter.settings().chop { "on" } else { "off" },
            if self.meter.limits().on { "on" } else { "off" },
            self.meter.limits().lo,
            self.meter.limits().hi
        );
        content.push_str(&format!("beeper_hz={}\n", self.beeper_hz));
        content.push_str(&format!("ohm_key={}\ncounter_key={}\n", self.ohm_key.name(), self.counter_key.name()));
        let ls = &self.limit.sound;
        content.push_str(&format!(
            "limit_pass={}\nlimit_fail={}\nlimit_steady_ms={}\nlimit_length={}\n",
            ls.pass.name().to_ascii_lowercase(),
            ls.fail.name().to_ascii_lowercase(),
            ls.steady_ms,
            ls.length.name().to_ascii_lowercase()
        ));
        content.push_str(&format!("bar={}\n", if self.bar_on { "on" } else { "off" }));
        content.push_str(&format!(
            "scpi={}\nscpi_language={}\ntemp_unit={}\nmdns={}\nmdns_name={}\nhost_name={}\n",
            if self.programs.on { "on" } else { "off" },
            self.programs.language.word(),
            self.meter.settings().temp_unit.letter(),
            if self.programs.mdns.on { "on" } else { "off" },
            self.programs.mdns.name,
            self.network.host_name_set
        ));
        let sensors = self.meter.sensor_params();
        content.push_str(&format!(
            "update_channel={}\nupdate_check={}\nutc_offset={}\ndim_after={}\ncfg_ver={}\nfuse={}\ninput_z={}\n\
             power_sense={}\nwarmup_checks={}\ndb_ref={}\ndbm_ohm={}\n\
             ntc_r25={}\nntc_beta={}\ndiode_vf={}\ndiode_t_ref={}\ndiode_slope={}\n\
             rtd_r0={}\nrtd_curve={}\nntc_curve={}\nsensor_wires={}\njunction_fixed={}\njunction_c={}\n",
            self.ota.channel.word(),
            if self.ota.at_start { "on" } else { "off" },
            super::clock::offset_text(self.utc_offset_min),
            self.dim_after,
            self.cfg_ver.map_or("auto".to_string(), |v| v.to_string()),
            opendm858_hal::dm858::model::ten_amps_set().map_or("auto", |ten| if ten { "10" } else { "3" }),
            self.meter.settings().input_z.word(),
            if self.meter.settings().power_sense { "on" } else { "off" },
            if self.warmup.checks { "on" } else { "off" },
            self.meter.db_ref(),
            self.meter.dbm_ohm(),
            sensors.ntc_r25,
            sensors.ntc_beta,
            sensors.diode.vf,
            sensors.diode.t_ref,
            sensors.diode.slope,
            sensors.rtd_r0,
            sensors.rtd_curve.word(),
            sensors.ntc_curve.map_or("beta", |c| c.word()),
            if sensors.four_wire { "4" } else { "2" },
            if sensors.junction_fixed { "on" } else { "off" },
            sensors.junction_c
        ));
        // the network as it was last applied: changes that wait for APPLY are not kept
        content.push_str(&self.network.applied.save_lines());
        // (whole or not at all: a power cut while it writes keeps the settings before)
        if let Err(e) = crate::fsio::write_atomic(path, content.as_bytes()) {
            error!("the settings were not saved: {}: {e}", path.display());
        }
    }

    /// Every setting as a new install has it - the network too, applied at once - and kept. The measurement itself
    /// (its function and range) and the boot choice, which is the loader's, stay as they are.
    pub(super) fn reset_settings(&mut self) {
        let fresh = opendm858_dmm::Settings::default();
        self.set_theme(crate::theme::ThemeId::default());
        self.meter.set_continuity(opendm858_dmm::core::beeper::CONT_OHM);
        self.beeper = true;
        self.meter.set_beeper(true);
        self.beeper_hz = super::STOCK_TONE_HZ;
        self.bar_on = true;
        self.meter.set_beeper_tone(self.beeper_hz, false);
        self.brightness = 100;
        self.dim_after = 0;
        if self.cfg_ver.is_some() {
            self.set_cfg_ver(None);
        }
        self.set_fuses(None);
        self.meter.set_input_z(fresh.input_z);
        self.meter.set_power_sense(fresh.power_sense);
        self.warmup.checks = false;
        self.meter.set_db_ref(opendm858_dmm::core::math::DB_REFERENCE_DBM);
        self.meter.set_dbm_ohm(opendm858_dmm::core::math::DBM_REFERENCE_OHM);
        self.meter.set_sensor_params(opendm858_dmm::core::sensor::SensorParams::default());
        self.dimmed = false;
        self.apply_brightness();
        self.trend = super::trend::Trend::default();
        self.section = super::Section::default();
        self.meter.set_filter(super::filter_spec(0));
        self.meter.set_rate(fresh.rate);
        self.meter.set_sensor_type(fresh.sensor_type);
        if self.meter.settings().chop != fresh.chop {
            self.meter.set_chop(fresh.chop);
        }
        self.value_face = super::DEFAULT_VALUE_FACE.to_string();
        self.remote_access.control = false;
        self.programs.on = true;
        self.programs.language = opendm858_dmm::scpi::Language::Truevolt;
        self.meter.set_temp_unit(opendm858_dmm::settings::TempUnit::C);
        self.programs.mdns.on = true;
        self.programs.mdns.name.clear();
        self.network.host_name_set.clear();
        self.meter.set_limits(super::limit_test::START);
        self.limit.pass = None;
        self.limit.sound = super::limit_sound::LimitSound::default();
        self.ota.channel = crate::ota::Channel::default();
        self.ota.at_start = true;
        self.utc_offset_min = 0;
        self.network.config = crate::net::NetConfig::default();
        self.apply_net();
    }
}
