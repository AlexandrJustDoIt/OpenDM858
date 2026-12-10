// SPDX-License-Identifier: GPL-2.0-or-later

//! The measured history as the web page and SCPI see it: its length, whether it runs, and as CSV.

use super::App;

impl App {
    /// The samples the chart has.
    pub fn history_len(&self) -> usize {
        self.trend.len()
    }

    /// The chart takes samples (not frozen on an open circuit).
    pub fn history_live(&self) -> bool {
        !self.trend_hold
    }

    /// What the chart shows.
    pub fn chart_view_name(&self) -> &'static str {
        "trend"
    }

    /// The history as CSV - all of it, or the chart's window (`view_only`): (file name, text, samples).
    pub fn history_csv_of(&self, view_only: bool) -> Result<(String, String, usize), String> {
        if self.trend.is_empty() {
            return Err("nothing to save: the history is empty".into());
        }
        let (start, end) = if view_only { self.chart_window(self.chart_points.get()) } else { (0, self.trend.len()) };
        let (_, unit) = self.main_parts();
        let f = self.meter.settings().function.name();
        let mut csv = format!(
            "# OpenDM858 {} {f}, {} samples, sample interval {}, saved {} UTC\ntime_s,value{}\n",
            env!("CARGO_PKG_VERSION"),
            end - start,
            self.trend_interval_label(),
            crate::web::file_stamp(std::time::SystemTime::now()),
            if unit.is_empty() { String::new() } else { format!(" [{}]", self.meter.settings().function.unit().symbol()) }
        );
        for i in start..end {
            let t = self.trend_t.get(i).copied().unwrap_or(0.0);
            let v = self.trend[i];
            if v.is_finite() {
                csv.push_str(&format!("{t:.3},{v:e}\n"));
            } else {
                csv.push_str(&format!("{t:.3},OL\n"));
            }
        }
        let name = format!(
            "dm858-{}-{}{}.csv",
            f.to_lowercase(),
            crate::web::file_stamp(std::time::SystemTime::now()),
            if view_only { "-window" } else { "" }
        );
        Ok((name, csv, end - start))
    }

    /// The whole history as CSV: (file name, text) - the web page's download.
    pub fn history_csv(&self) -> Result<(String, String), String> {
        self.history_csv_of(false).map(|(n, c, _)| (n, c))
    }

    /// SAVE: the history (all, or the chart's window) into the save folder; says where.
    pub(super) fn save_csv(&mut self, view_only: bool) -> Result<String, String> {
        let (name, csv, n) = self.history_csv_of(view_only)?;
        let path = write_save(&name, csv.as_bytes())?;
        self.last_save = Some(path.clone());
        Ok(format!("saved {n} samples to {path}"))
    }

    /// The display loop's part of a screenshot: writes the frame it just drew (0x00RRGGBB words, w x h).
    pub fn take_shot(&mut self, frame: &[u32], w: usize, h: usize) {
        if !std::mem::take(&mut self.shot_request) {
            return;
        }
        let name = format!("dm858-screen-{}.png", crate::web::file_stamp(std::time::SystemTime::now()));
        match write_save(&name, &opendm858_render::png::png(w as u32, h as u32, frame)) {
            Ok(path) => {
                self.toast = format!("screenshot saved to {path}");
                self.last_save = Some(path);
            }
            Err(e) => self.toast = format!("screenshot: {e}"),
        }
    }
}

/// Where SAVE writes: `OPEN_DM_SAVE_DIR` if set; on the meter the USB stick when one is in, else
/// `/data/opendm858/saves`; on a PC `./saves`.
pub fn save_dir() -> std::path::PathBuf {
    if let Ok(d) = std::env::var("OPEN_DM_SAVE_DIR") {
        if !d.is_empty() {
            return d.into();
        }
    }
    if on_meter() {
        if let Some(root) = super::update::usb_roots().into_iter().next() {
            return root.join("opendm858");
        }
        return "/data/opendm858/saves".into();
    }
    std::env::current_dir().unwrap_or_default().join("saves")
}

/// Running on the DM858 itself (its eMMC is there), not in a test or on a PC.
fn on_meter() -> bool {
    !cfg!(test) && cfg!(target_os = "linux") && std::path::Path::new("/dev/mmcblk0p10").exists()
}

/// Writes `data` as `name` in [`save_dir`]; returns the path.
fn write_save(name: &str, data: &[u8]) -> Result<String, String> {
    let dir = save_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(name);
    std::fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))?;
    if on_meter() {
        let _ = std::process::Command::new("sync").status();
    }
    Ok(path.display().to_string())
}
