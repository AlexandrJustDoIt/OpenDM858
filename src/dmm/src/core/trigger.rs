// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The trigger model, as SCPI meters have it: INIT arms it; each trigger from its source starts `samples` readings
//! after the delay; after `count` triggers (or never) it is idle again. A reading uses only conversions that began
//! once sampling started. The front panel's Run is a model with an immediate source and no end, Single one trigger
//! of a set of readings, Hold no model running.

/// Where a trigger comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// At once: as soon as the model is armed, and again after each trigger's readings.
    Immediate,
    /// A bus trigger (`*TRG`).
    Bus,
    /// The external trigger input.
    External,
}

impl Source {
    /// The SCPI name (`TRIGger:SOURce?`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Immediate => "IMM",
            Self::Bus => "BUS",
            Self::External => "EXT",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "IMM" | "IMMEDIATE" => Some(Self::Immediate),
            "BUS" => Some(Self::Bus),
            "EXT" | "EXTERNAL" => Some(Self::External),
            _ => None,
        }
    }
}

/// A trigger model (`TRIGger:SOURce`, `TRIGger:COUNt`, `SAMPle:COUNt`, `TRIGger:DELay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerModel {
    pub source: Source,
    /// Triggers before it is idle again; `None`: without end.
    pub count: Option<u32>,
    /// Readings per trigger.
    pub samples: u32,
    pub delay_ns: u64,
}

impl TriggerModel {
    /// The front panel's Run: readings without end.
    pub const RUN: TriggerModel = TriggerModel { source: Source::Immediate, count: None, samples: 1, delay_ns: 0 };

    /// One trigger of `samples` readings: the front panel's Single.
    pub const fn single(samples: u32) -> TriggerModel {
        TriggerModel { source: Source::Immediate, count: Some(1), samples, delay_ns: 0 }
    }
}

/// Where the model is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    /// Armed, waiting for a trigger from the source.
    Waiting,
    /// Taking readings from conversions that began at `from` or later; `left` readings to go.
    Sampling {
        from: u64,
        left: u32,
    },
}

/// The trigger model as set, and where it stands (see the module).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trigger {
    model: TriggerModel,
    state: State,
    triggers_left: Option<u32>,
}

impl Trigger {
    /// A model, idle.
    pub const fn new(model: TriggerModel) -> Self {
        Self { model, state: State::Idle, triggers_left: None }
    }

    pub fn model(&self) -> TriggerModel {
        self.model
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn is_idle(&self) -> bool {
        self.state == State::Idle
    }

    /// A new model; a running one stops.
    pub fn set_model(&mut self, model: TriggerModel) {
        self.model = model;
        self.state = State::Idle;
    }

    /// INIT: arms the model at `now`; an immediate source triggers at once.
    pub fn init(&mut self, now: u64) {
        self.triggers_left = self.model.count;
        if self.triggers_left == Some(0) {
            self.state = State::Idle;
            return;
        }
        self.state = State::Waiting;
        if self.model.source == Source::Immediate {
            self.fire(now);
        }
    }

    /// ABORt: idle at once.
    pub fn abort(&mut self) {
        self.state = State::Idle;
    }

    /// A trigger from `source` at `now`; it counts when the model waits for one from there.
    pub fn signal(&mut self, source: Source, now: u64) -> bool {
        if self.state == State::Waiting && self.model.source == source {
            self.fire(now);
            true
        } else {
            false
        }
    }

    fn fire(&mut self, at: u64) {
        self.state = State::Sampling { from: at + self.model.delay_ns, left: self.model.samples.max(1) };
    }

    /// A reading may use a conversion that began at `t`.
    pub fn wants(&self, t: u64) -> bool {
        matches!(self.state, State::Sampling { from, .. } if t >= from)
    }

    /// A reading was taken whose last conversion began at `start` and ended at `end`: one sample fewer, then the next
    /// trigger or idle. An immediate source triggers again for the conversions that follow (after its delay from
    /// `end`, without one from the next conversion on, so continuous readings stay contiguous whatever the
    /// conversions' time stamps).
    pub fn took(&mut self, start: u64, end: u64) {
        let State::Sampling { from, left } = self.state else { return };
        if left > 1 {
            self.state = State::Sampling { from, left: left - 1 };
            return;
        }
        match self.triggers_left {
            Some(n) if n <= 1 => {
                self.state = State::Idle;
                return;
            }
            Some(n) => self.triggers_left = Some(n - 1),
            None => {}
        }
        self.state = State::Waiting;
        if self.model.source == Source::Immediate {
            self.fire(if self.model.delay_ns == 0 { start + 1 } else { end });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_samples_without_end_and_contiguously() {
        let mut t = Trigger::new(TriggerModel::RUN);
        assert!(!t.wants(0), "idle until armed");
        t.init(100);
        assert!(t.wants(100) && !t.wants(99));
        for k in 1..50 {
            t.took(100 + k * 10 - 10, 100 + k * 10);
            assert!(t.wants(100 + k * 10 - 1), "the next conversion follows on, even stamped a little early");
        }
    }

    #[test]
    fn single_takes_its_samples_then_idles() {
        let mut t = Trigger::new(TriggerModel::single(3));
        t.init(0);
        for _ in 0..2 {
            t.took(0, 10);
            assert!(!t.is_idle());
        }
        t.took(20, 30);
        assert!(t.is_idle() && !t.wants(40));
    }

    #[test]
    fn a_bus_trigger_starts_after_its_delay() {
        let mut t = Trigger::new(TriggerModel { source: Source::Bus, count: Some(2), samples: 1, delay_ns: 50 });
        t.init(0);
        assert_eq!(t.state(), State::Waiting);
        assert!(!t.signal(Source::External, 10), "not its source");
        assert!(t.signal(Source::Bus, 100));
        assert!(!t.wants(120) && t.wants(150));
        t.took(190, 200);
        assert_eq!(t.state(), State::Waiting, "one trigger to go");
        t.signal(Source::Bus, 300);
        t.took(390, 400);
        assert!(t.is_idle());
    }
}
