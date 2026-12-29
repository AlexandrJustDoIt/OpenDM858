// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What the meter has to say: the curtain's list, and the mark on its handle.
//!
//! Two kinds. A **condition** holds until what it speaks of ends - the clock is not set, a browser has the controls -
//! and cannot be cleared: the list reads them from the app's state at every look ([`App::messages`]). An **event**
//! happened - a stick was put in, a screenshot saved, the front end failed - and stays until the list is cleared; one
//! like the last merges into it with a count. Either may carry one command and point at the pane that says more.
//!
//! A toast is neither: a line for the moment, which goes by itself ([`App::age_toast`]).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use opendm858_dmm::core::reading::Status;
use opendm858_dmm::WarmupState;

use super::clock::Civil;
use super::{Action, App};

/// How long a toast stays; one that says something failed stays longer.
pub const TOAST: Duration = Duration::from_secs(3);
pub const TOAST_ERROR: Duration = Duration::from_secs(6);
/// The events the list keeps: the oldest go first.
const KEPT: usize = 50;

/// How much a message matters, the worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warn,
    Info,
}

/// The details behind a status tile of the curtain; a message may point at one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Accuracy,
    Network,
    Usb,
    Software,
    Power,
}

impl Pane {
    pub const ALL: [Pane; 5] = [Pane::Accuracy, Pane::Network, Pane::Usb, Pane::Software, Pane::Power];

    pub const fn title(self) -> &'static str {
        match self {
            Pane::Accuracy => "Accuracy",
            Pane::Network => "Network",
            Pane::Usb => "USB stick",
            Pane::Software => "Software",
            Pane::Power => "Power",
        }
    }

    /// The word scripts use.
    pub const fn word(self) -> &'static str {
        match self {
            Pane::Accuracy => "accuracy",
            Pane::Network => "network",
            Pane::Usb => "usb",
            Pane::Software => "software",
            Pane::Power => "power",
        }
    }
}

/// A condition, by what it is about: its words may change while it holds (an address, a count).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// a program has the meter (REMOTE)
    Program,
    /// a browser on the network has the controls
    Remote,
    /// a program asks where the meter is (LXI identify)
    Identify,
    /// the clock lost its time
    Clock,
    /// warming up: the specification does not hold yet
    Warming,
    /// no calibration: a nominal scale
    Uncalibrated,
    /// a newer release is on offer
    Update,
    /// the readings are being written to the stick
    Logging,
}

/// A line of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub severity: Severity,
    pub text: String,
    /// under it: what follows from a condition, when an event happened
    pub detail: String,
    /// it holds (a condition) rather than happened (an event)
    pub holds: bool,
    /// its one command: the button's word and what it does
    pub command: Option<(&'static str, Action)>,
    /// the pane that says more
    pub pane: Option<Pane>,
    /// it came after the list was last looked at
    pub fresh: bool,
}

/// What the curtain's handle says of the list while the curtain is shut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// nothing new
    Quiet,
    /// something not looked at yet
    Fresh,
    /// a warning holds, or one came unseen
    Warn,
    /// an error holds, or one came unseen
    Error,
}

struct Event {
    severity: Severity,
    text: String,
    pane: Option<Pane>,
    /// when it happened last, and when first
    at: Instant,
    first: Instant,
    times: u32,
}

/// The events, since when each condition holds, and when the list was last looked at.
pub struct Messages {
    events: VecDeque<Event>,
    since: Vec<(Condition, Instant)>,
    seen: Instant,
}

impl Messages {
    pub fn new(now: Instant) -> Self {
        Self { events: VecDeque::new(), since: Vec::new(), seen: now }
    }

    /// An event at `now`. The same words as the last one's: that one again.
    fn event(&mut self, severity: Severity, text: String, pane: Option<Pane>, now: Instant) {
        match self.events.back_mut() {
            Some(last) if last.text == text => {
                last.times += 1;
                last.at = now;
                last.severity = last.severity.min(severity);
            }
            _ => {
                if self.events.len() == KEPT {
                    self.events.pop_front();
                }
                self.events.push_back(Event { severity, text, pane, at: now, first: now, times: 1 });
            }
        }
    }

    /// The conditions that hold now: one that began is new at `now`, one that ended is forgotten.
    fn hold(&mut self, holding: &[Condition], now: Instant) {
        self.since.retain(|(c, _)| holding.contains(c));
        for c in holding {
            if !self.since.iter().any(|(s, _)| s == c) {
                self.since.push((*c, now));
            }
        }
    }

    fn fresh(&self, at: Instant) -> bool {
        at > self.seen
    }
}

impl App {
    /// Something happened that is worth keeping: into the list, where it stays until the list is cleared.
    pub fn note(&mut self, severity: Severity, text: impl Into<String>, pane: Option<Pane>) {
        let now = self.clock.now();
        self.messages.event(severity, text.into(), pane, now);
    }

    /// Clears the events (CLEAR ALL): the conditions stay, they are not the list's to end.
    pub(super) fn clear_messages(&mut self) {
        self.messages.events.clear();
    }

    /// The list was looked at (the curtain opened or shut): nothing in it is new any more.
    pub(super) fn messages_seen(&mut self) {
        self.messages.seen = self.clock.now();
    }

    /// The conditions that hold, each with its line, the worst first.
    fn conditions(&self) -> Vec<(Condition, Message)> {
        let line = |severity, text: &str, detail: String, command, pane| Message {
            severity,
            text: text.to_string(),
            detail,
            holds: true,
            command,
            pane,
            fresh: false,
        };
        let mut out = Vec::new();
        if self.program_has_meter() {
            let (text, sub) = self.program_words();
            let local =
                (self.programs.mode != opendm858_dmm::scpi::RemoteMode::Lockout).then_some(("LOCAL", Action::Local));
            out.push((Condition::Program, line(Severity::Warn, &text, sub, local, Some(Pane::Network))));
        }
        if self.programs.identify {
            let sub = "LXI identify: the program\u{2019}s glyph on the rail blinks".to_string();
            out.push((
                Condition::Identify,
                line(
                    Severity::Info,
                    "A program asks where this meter is",
                    sub,
                    Some(("STOP", Action::IdentifyOff)),
                    None,
                ),
            ));
        }
        if let Some(who) = self.remote_access.controller.as_ref().filter(|_| self.remote_access.control) {
            let take = Some(("TAKE BACK", Action::RemoteTakeBack));
            out.push((
                Condition::Remote,
                line(
                    Severity::Warn,
                    &format!("{who} controls the meter"),
                    "over the network".into(),
                    take,
                    Some(Pane::Network),
                ),
            ));
        }
        if !self.clock_is_set() {
            let detail = "it lost its time; logs and screenshots are stamped with it".to_string();
            let set = Some(("SET", Action::SettingsOpen(super::Page::section(super::SettingsSection::DateTime))));
            out.push((Condition::Clock, line(Severity::Warn, "The clock is not set", detail, set, None)));
        }
        if self.warmup.state() == WarmupState::Warming {
            let detail = "the specification holds once the front end's temperature has settled".to_string();
            out.push((Condition::Warming, line(Severity::Warn, "Warming up", detail, None, Some(Pane::Accuracy))));
        }
        if self.newest.as_ref().is_some_and(|r| r.status.contains(Status::UNCAL)) {
            let detail = "the readings are on a nominal scale".to_string();
            out.push((
                Condition::Uncalibrated,
                line(Severity::Warn, "No calibration", detail, None, Some(Pane::Accuracy)),
            ));
        }
        if let Some(r) = self.ota.release() {
            let text = format!("Version {} is on offer", r.version);
            let detail = format!("this meter runs {}", crate::ota::Version::running());
            out.push((
                Condition::Update,
                line(Severity::Info, &text, detail, Some(("DOWNLOAD", Action::UpdateDownload)), Some(Pane::Software)),
            ));
        }
        if let Some(log) = self.log_text() {
            let stop = Some(("STOP", Action::LogToggle));
            out.push((
                Condition::Logging,
                line(Severity::Info, "Logging to the USB stick", log, stop, Some(Pane::Usb)),
            ));
        }
        out.sort_by_key(|(_, m)| m.severity);
        out
    }

    /// Keeps since when each condition holds (`measure`, every frame): a new one is not seen yet.
    pub(super) fn hold_conditions(&mut self) {
        let holding: Vec<Condition> = self.conditions().into_iter().map(|(c, _)| c).collect();
        let now = self.clock.now();
        self.messages.hold(&holding, now);
    }

    /// The list: the conditions that hold, the worst first, then the events, the newest first.
    pub fn messages(&self) -> Vec<Message> {
        let m = &self.messages;
        let mut out: Vec<Message> = self
            .conditions()
            .into_iter()
            .map(|(c, line)| {
                let since = m.since.iter().find(|(s, _)| *s == c).map(|(_, t)| *t);
                Message { fresh: since.is_none_or(|t| m.fresh(t)), ..line }
            })
            .collect();
        out.extend(m.events.iter().rev().map(|e| Message {
            severity: e.severity,
            text: e.text.clone(),
            detail: if e.times > 1 {
                format!("{} times since {}", e.times, self.when(e.first))
            } else {
                self.when(e.at)
            },
            holds: false,
            command: None,
            pane: e.pane,
            fresh: m.fresh(e.at),
        }));
        out
    }

    /// When `at` was: the time alone for today, else with its day. By the wall clock as it goes now: one that was set
    /// since then puts right what happened before it.
    fn when(&self, at: Instant) -> String {
        let ago = self.clock.now().duration_since(at).as_nanos() as i128;
        let unix_s = (self.clock.unix_ns() - ago).div_euclid(1_000_000_000) as i64;
        let (then, now) = (Civil::local(unix_s, self.utc_offset_min), self.local());
        if (then.year, then.month, then.day) == (now.year, now.month, now.day) {
            then.hour_minute()
        } else {
            then.day_text(now.year, true)
        }
    }

    /// Whether the list has events to clear.
    pub fn has_events(&self) -> bool {
        !self.messages.events.is_empty()
    }

    /// The handle's mark: a warning or an error that holds keeps its colour; otherwise what came unseen shows, in
    /// its colour when it is one of those.
    pub fn handle_mark(&self) -> Mark {
        let all = self.messages();
        let worst = |of: &mut dyn Iterator<Item = &Message>| of.map(|m| m.severity).min();
        let mark = |s: Option<Severity>| match s {
            Some(Severity::Error) => Some(Mark::Error),
            Some(Severity::Warn) => Some(Mark::Warn),
            _ => None,
        };
        mark(worst(&mut all.iter().filter(|m| m.holds)))
            .or_else(|| mark(worst(&mut all.iter().filter(|m| m.fresh))))
            .unwrap_or(if all.iter().any(|m| m.fresh) { Mark::Fresh } else { Mark::Quiet })
    }

    /// The toast's life (`measure`, every frame): it goes [`TOAST`] after it was set, an error's after
    /// [`TOAST_ERROR`]. The places that set one just set it.
    pub(super) fn age_toast(&mut self) {
        let now = self.clock.now();
        if self.toast != self.toast_seen.0 {
            self.toast_seen = (self.toast.clone(), now);
        }
        let life = if self.toast_error { TOAST_ERROR } else { TOAST };
        if !self.toast.is_empty() && now.duration_since(self.toast_seen.1) >= life {
            self.toast.clear();
            self.toast_seen.0.clear();
            self.toast_error = false;
        }
    }

    /// The warm-up's end is an event: the specification holds from here.
    pub(super) fn watch_warmup(&mut self) {
        let state = self.warmup.state();
        if state == WarmupState::Settled && self.warmup.was == WarmupState::Warming {
            self.note(Severity::Info, "Warm-up done: the specification holds", Some(Pane::Accuracy));
        }
        self.warmup.was = state;
    }
}
