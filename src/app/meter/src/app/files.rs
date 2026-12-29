// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the meter writes to a USB stick, and the stick's comings and goings: the screenshot, the readings' log, the
//! eject. All of it off the screen's thread - a stick is slow, a PNG takes its time, an unmount waits for the last
//! write - with the outcome as a message when it is there (`poll_files`, every frame).

use std::sync::mpsc;

use opendm858_dmm::core::csv;

use super::logger::{count_text, duration_text, Logger};
use super::usb::Stick;
use super::{App, Pane, Severity};

/// What a worker thread finished.
pub(super) enum Done {
    /// a screenshot: the file's name, or why there is none
    Shot(Result<String, String>),
    /// the eject: the stick can be pulled, or why it cannot
    Ejected(Result<(), String>),
    /// a file or a folder deleted (Settings > USB stick > Files): its name, or why it is not
    Deleted(Result<String, String>),
}

/// The channel the workers answer on, and what is under way.
pub(super) struct Files {
    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    /// a screenshot was asked for: the next frame is it (the curtain has closed by then)
    shot_wanted: bool,
    /// the log that is being written
    log: Option<Logger>,
    /// the stick as it was at the last look, by its name: another one is news
    seen: Option<String>,
    /// an eject is under way: its stick's going is no news
    ejecting: bool,
    /// workers that have not answered yet
    under_way: usize,
    /// a stick that cannot be read is in, and that was said
    unreadable: bool,
}

impl Files {
    pub(super) fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx, shot_wanted: false, log: None, seen: None, ejecting: false, under_way: 0, unreadable: false }
    }
}

impl App {
    /// The stick that is in, if one is.
    pub fn stick(&self) -> Option<Stick> {
        self.usb.stick()
    }

    /// The readings are being logged.
    pub fn is_logging(&self) -> bool {
        self.files.log.is_some()
    }

    /// What the log has so far, as the tile and its message write it: `1 234 readings, 2:05`.
    pub fn log_text(&self) -> Option<String> {
        let log = self.files.log.as_ref()?;
        let rows = log.rows();
        let run = duration_text(self.clock.now().saturating_duration_since(log.started));
        Some(format!("{} reading{}, {run}", count_text(rows), if rows == 1 { "" } else { "s" }))
    }

    /// The Screenshot tile: the screen as it is without the curtain, saved to the stick. The picture is the next
    /// frame's ([`App::take_shot`]), drawn once the curtain has closed.
    pub(super) fn ask_shot(&mut self) -> Result<(), String> {
        if self.stick().is_none() {
            return Err("No USB stick: a screenshot goes to one".into());
        }
        self.close_curtain();
        self.files.shot_wanted = true;
        Ok(())
    }

    /// Waits for the threads that write to the stick - until a running log has every reading there is now, and a
    /// screenshot or an eject under way has answered - ten seconds at most (a slow machine's debug build takes its
    /// time over a picture). A script's pictures and checks then say the same in every run: those threads have
    /// their own time.
    pub fn settle_files(&mut self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let total = self.meter.memory().span().total;
        loop {
            self.poll_files();
            let logged = self.files.log.as_ref().is_none_or(|log| log.has_seen(total));
            if (logged && self.files.under_way == 0) || std::time::Instant::now() >= until {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// Waits for a screenshot or an eject under way, not for a running log - ten seconds at most: what a script waits
    /// for before it looks at the stick's files.
    pub fn settle_writes(&mut self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            self.poll_files();
            if self.files.under_way == 0 || std::time::Instant::now() >= until {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// Whether the frame just drawn is to be saved; the caller then hands it over ([`App::save_shot`]). Not while
    /// any of the curtain's sheet is still in it.
    pub fn take_shot(&mut self) -> bool {
        self.curtain_reveal() == 0 && std::mem::take(&mut self.files.shot_wanted)
    }

    /// Saves a frame (`w` pixels a row, 0x00RRGGBB) as a PNG on the stick, named by the meter's own time.
    pub fn save_shot(&mut self, frame: Vec<u32>, w: usize) {
        let Some(stick) = self.stick() else {
            self.note(Severity::Error, "Screenshot: the USB stick is gone", Some(Pane::Usb));
            return;
        };
        let name = format!("{}.png", self.local().stamp());
        let tx = self.files.tx.clone();
        let work = move || {
            let result = (|| {
                let path = stick.folder("screenshots").map_err(|e| e.to_string())?.join(&name);
                let h = frame.len() / w.max(1);
                let mut cv = opendm858_render::Canvas::new(w as i32, h as i32);
                cv.px.copy_from_slice(&frame[..w * h]);
                let png = opendm858_render::png::png_of(&cv);
                // (out to the stick before it is said to be saved: a stick pulled right after has the picture)
                let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
                std::io::Write::write_all(&mut file, &png).and_then(|()| file.sync_all()).map_err(|e| e.to_string())?;
                Ok(name.clone())
            })();
            let _ = tx.send(Done::Shot(result.map_err(|e: String| format!("Screenshot: {e}"))));
        };
        match std::thread::Builder::new().name("screenshot".into()).spawn(work) {
            Ok(_) => self.files.under_way += 1,
            Err(_) => self.note(Severity::Error, "Screenshot: no thread to write it", Some(Pane::Usb)),
        }
    }

    /// The Logging tile and the log's STOP: starts a log on the stick, or stops the one that runs.
    pub(super) fn toggle_log(&mut self) -> Result<(), String> {
        if self.files.log.is_some() {
            self.stop_log(None);
            return Ok(());
        }
        let Some(stick) = self.stick() else { return Err("No USB stick: a log goes to one".into()) };
        let dir = stick.folder("logs").map_err(|e| format!("Logging: {e}"))?;
        let path = dir.join(format!("{}.csv", self.local().stamp()));
        // the readings' times are the core's: its time zero on the wall clock turns them into stamps
        let epoch_unix_ns = self.clock.unix_ns() - i128::from(self.meter.now_ns());
        let stamps = csv::Stamps { epoch_unix_ns, offset_min: self.utc_offset_min };
        self.files.log = Some(Logger::start(self.meter.memory(), stamps, &path, self.clock.now())?);
        Ok(())
    }

    /// Ends the log, with what went wrong if it ended by itself, and says what it holds.
    fn stop_log(&mut self, error: Option<String>) {
        let Some(log) = self.files.log.take() else { return };
        log.finish();
        let rows = log.rows();
        let held = format!("{} reading{} in {}", count_text(rows), if rows == 1 { "" } else { "s" }, log.name);
        match error {
            None => self.note(Severity::Info, format!("Logging stopped: {held}"), Some(Pane::Usb)),
            Some(e) => self.note(Severity::Error, format!("Logging stopped, {held}: {e}"), Some(Pane::Usb)),
        }
    }

    /// EJECT: the log, if one runs, is closed first; then the stick is unmounted, by a worker.
    pub(super) fn eject_stick(&mut self) -> Result<(), String> {
        if self.stick().is_none() {
            return Err("No USB stick".into());
        }
        self.stop_log(None);
        self.files.ejecting = true;
        let (usb, tx) = (self.usb.clone(), self.files.tx.clone());
        let work = move || {
            let _ = tx.send(Done::Ejected(usb.eject()));
        };
        std::thread::Builder::new().name("eject".into()).spawn(work).map_err(|e| format!("USB stick: {e}"))?;
        self.files.under_way += 1;
        Ok(())
    }

    /// Where a worker of the Files page answers (a delete), and that one is under way.
    pub(super) fn files_tx(&self) -> mpsc::Sender<Done> {
        self.files.tx.clone()
    }

    pub(super) fn files_worker_started(&mut self) {
        self.files.under_way += 1;
    }

    /// Where the log that is being written is.
    pub(super) fn log_path(&self) -> Option<std::path::PathBuf> {
        self.files.log.as_ref().map(|l| l.path.clone())
    }

    /// Every frame: what the workers finished, a log that ended by itself, and a stick that came or went.
    pub(super) fn poll_files(&mut self) {
        while let Ok(done) = self.files.rx.try_recv() {
            self.files.under_way = self.files.under_way.saturating_sub(1);
            if matches!(done, Done::Ejected(_)) {
                self.files.ejecting = false;
            }
            match done {
                Done::Shot(Ok(name)) => {
                    self.toast = format!("Screenshot saved: {name}");
                    self.note(Severity::Info, format!("Screenshot saved: {name}"), Some(Pane::Usb));
                }
                Done::Shot(Err(e)) => self.note(Severity::Error, e, Some(Pane::Usb)),
                Done::Ejected(Ok(())) => {
                    self.files.seen = None;
                    self.note(Severity::Info, "USB stick ejected: it is safe to remove", Some(Pane::Usb));
                }
                Done::Ejected(Err(e)) => self.note(Severity::Error, e, Some(Pane::Usb)),
                Done::Deleted(r) => self.files_deleted(r),
            }
        }
        self.files_refresh(false);
        if let Some(ended) = self.files.log.as_ref().and_then(Logger::ended) {
            self.stop_log(Some(ended.unwrap_or_else(|| "it ended".into())));
        }
        // a stick that cannot be mounted: said once, while it is in
        let unreadable = self.usb.unreadable();
        if unreadable && !self.files.unreadable {
            self.note(Severity::Warn, "USB stick not readable: it needs a FAT file system", Some(Pane::Usb));
        }
        self.files.unreadable = unreadable;
        let stick = self.stick();
        let name = stick.as_ref().map(|s| s.name.clone());
        if name != self.files.seen && !self.files.ejecting {
            match (&stick, self.files.seen.is_some()) {
                (Some(s), _) => {
                    self.note(Severity::Info, format!("USB stick inserted: {}", s.named_free_text()), Some(Pane::Usb))
                }
                // pulled without an eject: what was not written out yet is lost
                (None, true) => {
                    self.stop_log(Some("the stick was removed".into()));
                    self.note(Severity::Warn, "USB stick removed without EJECT", Some(Pane::Usb));
                }
                (None, false) => {}
            }
            self.files.seen = name;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screenshot that is done while the stick is being ejected ends the eject for nobody: the stick's going is
    /// still no news of its own.
    #[test]
    fn a_screenshot_done_during_an_eject_does_not_end_it() {
        let mut app = App::new();
        app.files.seen = Some("KINGSTON".into());
        app.files.ejecting = true;
        app.files.tx.send(Done::Shot(Ok("a.png".into()))).unwrap();
        app.measure();
        app.files.tx.send(Done::Ejected(Ok(()))).unwrap();
        app.measure();
        let texts: Vec<_> = app.messages().iter().map(|m| m.text.clone()).collect();
        assert_eq!(texts, ["USB stick ejected: it is safe to remove", "Screenshot saved: a.png"]);
        assert!(!app.files.ejecting);
    }
}
