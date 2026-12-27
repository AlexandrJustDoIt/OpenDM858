// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The readings' log: every reading from the moment it was started, a CSV row each as the trend's export writes them
//! (`src/app/dmm/src/core/csv.rs`), in a file on the USB stick.
//!
//! A thread of its own follows the core's reading memory and writes what came since its last look, twenty times a
//! second, so neither the core nor the screen waits for a stick. What it wrote goes out to the stick once a second: a
//! stick pulled while it logs loses that second at most. It stops when it is told to, or when a write fails (the
//! stick is gone or full), and says which.
//!
//! The memory starts over at another function: the readings of the twentieth of a second before that may not have
//! been looked at yet, and are then not in the log.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use opendm858_dmm::core::csv;
use opendm858_dmm::core::memory::Memory;

/// How often the thread looks for new readings, and how often it sends what it wrote out to the stick.
const LOOK: Duration = Duration::from_millis(50);
const FLUSH: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    rows: AtomicU64,
    /// how many of the memory's readings the thread has looked at
    seen: AtomicU64,
    stop: AtomicBool,
    done: AtomicBool,
    error: Mutex<Option<String>>,
}

/// A log that is being written.
pub struct Logger {
    state: Arc<State>,
    /// the file's name on the stick, and where it is
    pub name: String,
    pub path: PathBuf,
    pub started: Instant,
}

impl Logger {
    /// Starts a log at `path` of the readings `memory` gets from now on, stamped by `stamps`.
    pub fn start(memory: Arc<Memory>, stamps: csv::Stamps, path: &Path, started: Instant) -> Result<Self, String> {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut file = std::fs::File::create(path).map_err(|e| format!("Logging: {name}: {e}"))?;
        file.write_all(csv::HEADER.as_bytes()).map_err(|e| format!("Logging: {name}: {e}"))?;
        let state = Arc::new(State::default());
        let kept = PathBuf::from(path);
        let (s, path) = (Arc::clone(&state), kept.clone());
        let from = memory.span().total;
        std::thread::Builder::new()
            .name("logger".into())
            .spawn(move || {
                let result = follow(&memory, stamps, file, from, &s);
                if let Err(e) = result {
                    *s.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{}: {e}", path.display()));
                }
                s.done.store(true, Ordering::Release);
            })
            .map_err(|e| format!("Logging: {e}"))?;
        Ok(Self { state, name, path: kept, started })
    }

    /// The rows written so far.
    pub fn rows(&self) -> u64 {
        self.state.rows.load(Ordering::Relaxed)
    }

    /// The thread has looked at the memory's readings up to number `total`, or has ended.
    pub fn has_seen(&self, total: u64) -> bool {
        self.state.seen.load(Ordering::Acquire) >= total || self.state.done.load(Ordering::Acquire)
    }

    /// Tells the thread to write what is left and close the file.
    pub fn stop(&self) {
        self.state.stop.store(true, Ordering::Release);
    }

    /// The thread has ended: the file is closed. With what went wrong, if it ended by itself.
    pub fn ended(&self) -> Option<Option<String>> {
        self.state
            .done
            .load(Ordering::Acquire)
            .then(|| self.state.error.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// Stops the log and waits for the file to be closed (before the stick is unmounted): a second at most.
    pub fn finish(&self) {
        self.stop();
        let until = Instant::now() + Duration::from_secs(1);
        while !self.state.done.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Writes every reading from number `next` on until told to stop.
fn follow(
    memory: &Memory,
    stamps: csv::Stamps,
    file: std::fs::File,
    mut next: u64,
    state: &State,
) -> std::io::Result<()> {
    let mut out = std::io::BufWriter::with_capacity(64 * 1024, file);
    let mut t0 = None;
    let mut flushed = Instant::now();
    loop {
        let stop = state.stop.load(Ordering::Acquire);
        let span = memory.span();
        // (a memory that started over begins after what was not looked at)
        next = next.max(span.first);
        for r in memory.range(next, span.total) {
            let t0 = *t0.get_or_insert(r.t_ns);
            csv::row(&mut out, memory, &r, t0, stamps)?;
            state.rows.fetch_add(1, Ordering::Relaxed);
        }
        next = next.max(span.total);
        state.seen.store(next, Ordering::Release);
        if stop || flushed.elapsed() >= FLUSH {
            out.flush()?;
            out.get_ref().sync_data()?;
            flushed = Instant::now();
        }
        if stop {
            return Ok(());
        }
        std::thread::sleep(LOOK);
    }
}

/// How long a log has run, as the tile writes it: `2:05`, `1:02:05`.
pub fn duration_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// A count as a person reads it: `1 234`, `12 345 678`.
pub fn count_text(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendm858_dmm::core::config::{ConfigKey, ConfigTable};
    use opendm858_dmm::core::reading::{Reading, Status};

    fn reading(seq: u64, value: f64) -> Reading {
        Reading {
            seq,
            t_ns: seq * 100_000_000,
            aperture_ns: 0,
            n: 1,
            cfg: ConfigKey(0),
            value,
            status: Status::NONE,
            aux: None,
            power: None,
        }
    }

    fn wait(log: &Logger, rows: u64) {
        let until = Instant::now() + Duration::from_secs(5);
        while log.rows() < rows && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(log.rows(), rows);
    }

    #[test]
    fn a_log_is_every_reading_from_its_start_on() {
        let dir = std::env::temp_dir().join(format!("opendm858-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.csv");
        let memory = Arc::new(Memory::new(64));
        memory.sync_configs(&ConfigTable::default());
        for i in 0..5 {
            memory.push(&reading(i, 1.0));
        }
        let stamps = csv::Stamps { epoch_unix_ns: 1_768_469_400_000_000_000, offset_min: 60 };
        let log = Logger::start(Arc::clone(&memory), stamps, &path, Instant::now()).unwrap();
        assert_eq!(
            (log.name.as_str(), log.rows(), log.ended()),
            ("a.csv", 0, None),
            "the readings before it are not its"
        );
        for i in 5..8 {
            memory.push(&reading(i, i as f64));
        }
        wait(&log, 3);
        // the memory starts over (another function): the log goes on with what comes
        memory.clear();
        for i in 8..10 {
            memory.push(&reading(i, 0.5));
        }
        wait(&log, 5);
        // more than the memory holds at once, as they come
        for i in 10..300 {
            memory.push(&reading(i, 2.0));
            if i % 40 == 0 {
                wait(&log, i - 4);
            }
        }
        log.finish();
        assert_eq!(log.ended(), Some(None), "stopped, nothing wrong");
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], csv::HEADER.trim_end());
        assert_eq!(lines.len() as u64, 1 + log.rows());
        assert!(lines[1].starts_with("5,0.000000,2026-01-15T10:30:00.500+01:00,5.00000000E+00"), "{}", lines[1]);
        assert!(lines[2].starts_with("6,0.100000,"), "{}", lines[2]);
        // the numbers of the readings it has are in order, each once
        let seqs: Vec<u64> = lines[1..].iter().map(|l| l.split(',').next().unwrap().parse().unwrap()).collect();
        assert!(seqs.windows(2).all(|w| w[1] > w[0]) && *seqs.last().unwrap() == 299, "{seqs:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_log_that_cannot_be_written_says_so() {
        // no such folder: the log does not start
        let memory = Arc::new(Memory::new(8));
        let stamps = csv::Stamps { epoch_unix_ns: 0, offset_min: 0 };
        let e = Logger::start(memory, stamps, Path::new("/nonexistent-opendm858/x.csv"), Instant::now()).err().unwrap();
        assert!(e.starts_with("Logging: x.csv: "), "{e}");
        // a full disk (Linux has one to write to): the log ends by itself with the error
        #[cfg(target_os = "linux")]
        if Path::new("/dev/full").exists() {
            let memory = Arc::new(Memory::new(8));
            memory.sync_configs(&ConfigTable::default());
            // (the header is buffered by the kernel's device: the first flush fails)
            let state = Arc::new(State::default());
            let file = std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
            memory.push(&reading(0, 1.0));
            state.stop.store(true, Ordering::Release);
            let r = follow(&memory, stamps, file, 0, &state);
            assert!(r.is_err(), "{r:?}");
        }
    }

    #[test]
    fn counts_and_times_read_as_the_tile_writes_them() {
        assert_eq!(
            [count_text(0), count_text(999), count_text(1234), count_text(12_345_678)],
            ["0", "999", "1 234", "12 345 678"]
        );
        assert_eq!(duration_text(Duration::from_secs(125)), "2:05");
        assert_eq!(duration_text(Duration::from_secs(3725)), "1:02:05");
        assert_eq!(duration_text(Duration::from_secs(0)), "0:00");
    }
}
