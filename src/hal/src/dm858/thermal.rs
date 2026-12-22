// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The R40 SoC's own temperature sensor (THS), read through the Linux thermal framework.
//!
//! The HY3131 has an internal temperature sensor too, but the meter only reads it inside the Sensor function's
//! cold-junction sequence, where the main converter (AD1) is switched over to it for about 1.4 s per reading. In every
//! other function AD1 is busy with the input, so the SoC sensor is the meter's temperature source there. It sits on the
//! same board, follows the instrument's warm-up, and reading it never touches the measurement. It measures the
//! processor die, not the analog front end, so it is a proxy for the instrument's warm-up and not a reference
//! temperature.

use std::path::{Path, PathBuf};

/// Where the kernel lists its thermal zones.
pub const THERMAL_ROOT: &str = "/sys/class/thermal";

/// One thermal zone's `temp` file, found once and read on demand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocThermal {
    path: PathBuf,
}

impl SocThermal {
    /// Finds the SoC zone under [`THERMAL_ROOT`]; `None` when the kernel exposes no zone that reads.
    pub fn discover() -> Option<Self> {
        Self::discover_in(Path::new(THERMAL_ROOT))
    }

    /// Finds the SoC zone under `root`: the zone whose type names the CPU, else the first zone that reads.
    pub fn discover_in(root: &Path) -> Option<Self> {
        let mut zones: Vec<PathBuf> = std::fs::read_dir(root)
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("thermal_zone")))
            .collect();
        zones.sort();
        //? The R40's THS has a CPU and a GPU zone; taking the CPU one by its type keeps the choice the same on every
        //? boot.
        let reads = |z: &PathBuf| read_celsius(&z.join("temp")).is_some();
        let cpu = zones.iter().find(|z| zone_type(z).is_some_and(|t| t.contains("cpu")) && reads(z));
        let zone = cpu.or_else(|| zones.iter().find(|z| reads(z)))?;
        Some(Self { path: zone.join("temp") })
    }

    /// The `temp` file this reads.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The current temperature in degrees Celsius; `None` when the read fails or the value is implausible.
    pub fn read_celsius(&self) -> Option<f64> {
        read_celsius(&self.path)
    }
}

/// A zone's `type`, lower case; `None` when it has none.
fn zone_type(zone: &Path) -> Option<String> {
    std::fs::read_to_string(zone.join("type")).ok().map(|s| s.trim().to_ascii_lowercase())
}

fn read_celsius(path: &Path) -> Option<f64> {
    parse_millicelsius(&std::fs::read_to_string(path).ok()?)
}

/// Parses a thermal zone's `temp` file, an integer in millidegrees Celsius, into degrees Celsius.
/// `None` for text that is not a number and for values outside -60..=200 C.
pub fn parse_millicelsius(text: &str) -> Option<f64> {
    let milli: i64 = text.trim().parse().ok()?;
    let c = milli as f64 / 1000.0;
    //? A zone whose sensor is uncalibrated or not yet sampled can report a sentinel far outside any die temperature.
    (-60.0..=200.0).contains(&c).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake `/sys/class/thermal` with the given `(type, temp)` zones, in a fresh directory per test.
    fn fake_root(name: &str, zones: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("opendm858-thermal-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (i, (ty, temp)) in zones.iter().enumerate() {
            let z = root.join(format!("thermal_zone{i}"));
            std::fs::create_dir_all(&z).unwrap();
            std::fs::write(z.join("type"), format!("{ty}\n")).unwrap();
            std::fs::write(z.join("temp"), format!("{temp}\n")).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn millidegrees_parse_to_degrees() {
        assert_eq!(parse_millicelsius("41250\n"), Some(41.25));
        assert_eq!(parse_millicelsius("-5000"), Some(-5.0));
        assert_eq!(parse_millicelsius(""), None);
        assert_eq!(parse_millicelsius("hot"), None);
        // a sentinel outside any die temperature
        assert_eq!(parse_millicelsius("-273000"), None);
    }

    #[test]
    fn the_cpu_zone_is_preferred() {
        let root = fake_root("cpu", &[("gpu-thermal", "39000"), ("cpu0-thermal", "41500")]);
        let t = SocThermal::discover_in(&root).unwrap();
        assert_eq!(t.path(), root.join("thermal_zone1/temp"));
        assert_eq!(t.read_celsius(), Some(41.5));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn without_a_cpu_zone_the_first_readable_zone_is_used() {
        let root = fake_root("first", &[("board", "not a number"), ("gpu-thermal", "39000")]);
        let t = SocThermal::discover_in(&root).unwrap();
        assert_eq!(t.read_celsius(), Some(39.0));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_zones_means_no_sensor() {
        let root = fake_root("none", &[]);
        assert_eq!(SocThermal::discover_in(&root), None);
        assert_eq!(SocThermal::discover_in(&root.join("missing")), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
