// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the meter says about itself on System > Hardware: the load and the clock of its cores, the SoC
//! temperature, the memory in use, the room in `/data` (the backups live there), how long it has been up,
//! the time and how chronyd keeps it (`crate::timesync`), and the dongle's signal. Everything is a read of `/proc`, `/sys` and one `statvfs`; the parsers are
//! pure functions so the tests do not need a meter.

use std::path::Path;

use opendm858_hal::dm858::thermal::SocThermal;

/// One sample for the Hardware page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SysInfo {
    /// The 1-minute load as a percent of the cores the system has (on four cores, one running core = 25%).
    pub cpu_pct: f64,
    /// The highest core clock in MHz (the R40 scales between 720 and 1200).
    pub cpu_mhz: u32,
    /// The SoC temperature in celsius, where there is a sensor.
    pub temp_c: Option<f64>,
    /// Memory in use and in total, MiB.
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    /// The room in `/data`, bytes.
    pub data_free: u64,
    pub data_total: u64,
    /// Seconds since boot.
    pub uptime_s: u64,
    /// The system clock, nanoseconds since 1970 (UTC).
    pub unix_ns: i128,
    /// How chronyd keeps the clock and whom it follows (`crate::timesync`), empty where nothing asks it.
    pub sync: String,
    pub server: String,
    /// The HY3131's crystal as the counter takes it (`crate::timebase`), empty where nothing measures it.
    pub counter: String,
    /// The WiFi dongle's signal in dBm, where there is one.
    pub wifi_dbm: Option<i32>,
}

impl SysInfo {
    /// Reads the meter's own state (the same reads work on a PC: the previews show the PC's figures).
    pub fn collect(thermal: Option<&SocThermal>) -> Self {
        let mut s = Self {
            temp_c: thermal.and_then(|t| t.read_celsius()),
            unix_ns: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as i128),
            ..Self::default()
        };
        #[cfg(target_os = "linux")]
        {
            if let Ok(t) = std::fs::read_to_string("/proc/loadavg") {
                s.cpu_pct = load_pct(&t, num_cpus());
            }
            if let Ok(t) = std::fs::read_to_string("/proc/meminfo") {
                let (used, total) = mem_used_total_kb(&t);
                s.mem_used_mb = used / 1024;
                s.mem_total_mb = total / 1024;
            }
            if let Ok(t) = std::fs::read_to_string("/proc/uptime") {
                s.uptime_s = uptime_s(&t);
            }
            if let Ok(t) = std::fs::read_to_string("/proc/net/wireless") {
                s.wifi_dbm = wifi_dbm(&t);
            }
            s.cpu_mhz = cpu_mhz(Path::new("/sys/devices/system/cpu"));
            let (free, total) = data_room(Path::new("/data"));
            s.data_free = free;
            s.data_total = total;
        }
        s
    }

    /// The CPU row: the load and the clock of the fastest core.
    pub fn cpu(&self) -> String {
        if self.cpu_mhz == 0 {
            format!("{:.0}%", self.cpu_pct)
        } else {
            format!("{:.0}% \u{b7} {} MHz", self.cpu_pct, self.cpu_mhz)
        }
    }

    /// The temperature row.
    pub fn temp(&self) -> String {
        match self.temp_c {
            Some(t) => format!("{:.1} \u{b0}C", t),
            None => "\u{2014}".to_string(),
        }
    }

    /// The memory row: in use / in total, and how much of it that is.
    pub fn mem(&self) -> String {
        if self.mem_total_mb == 0 {
            return "\u{2014}".to_string();
        }
        let pct = self.mem_used_mb as f64 * 100.0 / self.mem_total_mb as f64;
        format!("{} / {} MB \u{b7} {:.0}%", self.mem_used_mb, self.mem_total_mb, pct)
    }

    /// The `/data` row: how much room is left for the backups.
    pub fn data(&self) -> String {
        if self.data_total == 0 {
            return "\u{2014}".to_string();
        }
        format!("{} free", human_bytes(self.data_free))
    }

    /// The uptime row.
    pub fn uptime(&self) -> String {
        let s = self.uptime_s;
        match (s / 86400, (s % 86400) / 3600, (s % 3600) / 60) {
            (0, 0, m) => format!("{m} min"),
            (0, h, m) => format!("{h} h {m} min"),
            (d, h, _) => format!("{d} d {h} h"),
        }
    }

    /// The time row (its label says UTC: the meter has no time zone): the system clock to the second.
    pub fn time(&self) -> String {
        if self.unix_ns <= 0 {
            return "\u{2014}".to_string();
        }
        // csv::timestamp writes 2026-12-11T09:58:12.345Z
        let t = opendm858_dmm::core::csv::timestamp(self.unix_ns);
        format!("{} {}", &t[..10], &t[11..19])
    }

    /// The Clock row on the Hardware page: the time of day, UTC.
    pub fn clock(&self) -> String {
        let t = self.time();
        match t.split_once(' ') {
            Some((_, hms)) => format!("{hms} UTC"),
            None => t,
        }
    }

    /// The time sync row: how close to NTP time the clock is (`crate::timesync`).
    pub fn time_sync(&self) -> String {
        dash_if_empty(&self.sync)
    }

    /// The time server row: the NTP source the clock follows.
    pub fn time_server(&self) -> String {
        dash_if_empty(&self.server)
    }

    /// The counter clock row: how far the HY3131's crystal runs from 4.9152 MHz, and where that figure came from.
    pub fn counter_clock(&self) -> String {
        dash_if_empty(&self.counter)
    }

    /// The WiFi row: the dongle's signal.
    pub fn wifi(&self) -> String {
        match self.wifi_dbm {
            Some(dbm) => format!("{dbm} dBm"),
            None => "\u{2014}".to_string(),
        }
    }
}

/// A row's value, or a dash where there is none.
fn dash_if_empty(s: &str) -> String {
    if s.is_empty() {
        "\u{2014}".to_string()
    } else {
        s.to_string()
    }
}

/// The 1-minute load as a percent of `cpus` cores (`loadavg`'s first field).
fn load_pct(text: &str, cpus: usize) -> f64 {
    let load: f64 = text.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    if cpus == 0 {
        return 0.0;
    }
    (load * 100.0 / cpus as f64).min(400.0)
}

/// How many cores the system reports.
fn num_cpus() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// `MemTotal` and `MemTotal - MemAvailable` of /proc/meminfo, in kB.
fn mem_used_total_kb(text: &str) -> (u64, u64) {
    let get = |key: &str| -> u64 {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    let total = get("MemTotal:");
    let avail = get("MemAvailable:");
    ((total - avail.min(total)), total)
}

/// `/proc/uptime`'s first field: the seconds since boot.
fn uptime_s(text: &str) -> u64 {
    text.split_whitespace()
        .next()
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

/// The dongle's signal from /proc/net/wireless: the `level` column of its interface (dBm).
fn wifi_dbm(text: &str) -> Option<i32> {
    // "wlan0: 0000   54.  -56.  -256        0      0      0      0      0        0"
    for line in text.lines().skip(2) {
        let mut f = line.split_whitespace();
        let iface = f.next()?;
        if !iface.starts_with("wl") {
            continue;
        }
        let _status = f.next();
        let _quality = f.next();
        let level = f.next()?.trim_end_matches('.');
        return level.parse().ok();
    }
    None
}

/// The highest core clock in MHz, from the cpufreq tables under `root`.
pub(crate) fn cpu_mhz(root: &Path) -> u32 {
    let mut best = 0;
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        if !name.to_string_lossy().starts_with("cpu") {
            continue;
        }
        let f = e.path().join("cpufreq/scaling_cur_freq");
        if let Ok(khz) = std::fs::read_to_string(&f) {
            if let Ok(khz) = khz.trim().parse::<u32>() {
                best = best.max(khz / 1000);
            }
        }
    }
    best
}

/// The free and total bytes of the filesystem at `path`.
fn data_room(path: &Path) -> (u64, u64) {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return (0, 0);
        };
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return (0, 0);
        }
        (st.f_bavail as u64 * st.f_frsize as u64, st.f_blocks as u64 * st.f_frsize as u64)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        (0, 0)
    }
}

/// `1234567` as "1.2 MB", `40000` as "40 KB".
fn human_bytes(b: u64) -> String {
    if b >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", b as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024 * 1024 {
        format!("{:.0} MB", b as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", b / 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_reads_in_utc_to_the_second() {
        let s = SysInfo { unix_ns: 1_796_983_092_345_000_000, ..SysInfo::default() };
        assert_eq!(s.time(), "2026-12-11 09:58:12");
        assert_eq!(s.clock(), "09:58:12 UTC");
        assert_eq!(SysInfo::default().time(), "\u{2014}");
        assert_eq!(SysInfo::default().clock(), "\u{2014}");
        assert_eq!(SysInfo::default().time_sync(), "\u{2014}", "nothing asks chronyd");
        assert_eq!(SysInfo::default().time_server(), "\u{2014}");
        let synced = SysInfo { sync: "Synced \u{b7} 0.2 ms".into(), server: "192.168.1.3".into(), ..SysInfo::default() };
        assert_eq!((synced.time_sync(), synced.time_server()), ("Synced \u{b7} 0.2 ms".into(), "192.168.1.3".into()));
    }

    #[test]
    fn the_load_is_a_percent_of_the_cores() {
        assert_eq!(load_pct("0.50 0.25 0.10 1/100 1\n", 4), 12.5);
        assert_eq!(load_pct("2.00 0.25 0.10 1/100 1\n", 4), 50.0);
        assert_eq!(load_pct("junk\n", 4), 0.0);
        assert_eq!(load_pct("1.00\n", 0), 0.0);
    }

    #[test]
    fn the_memory_line_comes_from_meminfo() {
        let text = "MemTotal:        255456 kB\nMemFree:          10000 kB\nMemAvailable:     180000 kB\n";
        assert_eq!(mem_used_total_kb(text), ((255456 - 180000), 255456));
        // no MemAvailable: everything counts as in use
        assert_eq!(mem_used_total_kb("MemTotal: 100 kB\n"), (100, 100));
    }

    #[test]
    fn uptime_takes_the_whole_seconds() {
        assert_eq!(uptime_s("3725.84 4232.11\n"), 3725);
    }

    #[test]
    fn the_signal_comes_from_the_wireless_table() {
        let text = "Inter-| sta-|   Quality        |   Discarded packets               | Noise | tx rate\n\
                    face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 11\n\
                   wlan0: 0000   54.  -56.  -256        0      0      0      0      0        0\n";
        assert_eq!(wifi_dbm(text), Some(-56));
        assert_eq!(wifi_dbm("Inter-| sta\nface | tus\n"), None);
    }

    #[test]
    fn the_rows_read_kindly() {
        let s = SysInfo {
            cpu_pct: 12.5,
            cpu_mhz: 1200,
            temp_c: Some(54.25),
            mem_used_mb: 128,
            mem_total_mb: 512,
            data_free: 1200 * 1024 * 1024,
            data_total: 2048 * 1024 * 1024,
            uptime_s: 3 * 3600 + 12 * 60,
            unix_ns: 0,
            sync: String::new(),
            server: String::new(),
            counter: String::new(),
            wifi_dbm: Some(-61),
        };
        assert_eq!(s.cpu(), "12% \u{b7} 1200 MHz");
        assert_eq!(s.temp(), "54.2 \u{b0}C");
        assert_eq!(s.mem(), "128 / 512 MB \u{b7} 25%");
        assert_eq!(s.data(), "1.2 GB free");
        assert_eq!(s.uptime(), "3 h 12 min");
        assert_eq!(s.wifi(), "-61 dBm");
        // nothing to report reads as a dash
        let e = SysInfo::default();
        assert_eq!(e.temp(), "\u{2014}");
        assert_eq!(e.wifi(), "\u{2014}");
        assert_eq!(e.data(), "\u{2014}");
        assert_eq!(e.mem(), "\u{2014}");
    }
}
