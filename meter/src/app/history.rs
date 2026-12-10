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

    /// The chart's samples as CSV: (file name, text).
    pub fn history_csv(&self) -> Result<(String, String), String> {
        if self.trend.is_empty() {
            return Err("no samples yet".into());
        }
        let (_, unit) = self.main_parts();
        let f = self.meter.settings().function.name();
        let mut csv = format!(
            "# OpenDM858 {f} trend, {} samples, sample interval {}\nindex,value{}\n",
            self.trend.len(),
            self.trend_interval_label(),
            if unit.is_empty() { String::new() } else { format!(" [{unit}]") }
        );
        for (i, v) in self.trend.iter().enumerate() {
            if v.is_finite() {
                csv.push_str(&format!("{i},{v}\n"));
            } else {
                csv.push_str(&format!("{i},OL\n"));
            }
        }
        Ok((format!("dm858-{}-{}.csv", f.to_lowercase(), crate::web::file_stamp(std::time::SystemTime::now())), csv))
    }
}
