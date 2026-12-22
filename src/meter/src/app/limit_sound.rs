// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The limit test's sound: one, once a verdict has held for the steady time, never a tone for as long as a reading
//! fails.
//!
//! - **On PASS** a chime - two rising notes - when PASS has held. Any reading that is not PASS arms it: a FAIL, an
//!   overload, the probes off. So every new part chimes, and a part that stays chimes once.
//! - **On FAIL** one low note when FAIL has held (*Once*: armed by any reading that is not FAIL), or that note again
//!   every [`REMIND`] while FAIL holds (*Repeat*).
//! - An overload, no reading, and the test off are no verdict: they sound nothing and arm both.
//!
//! The notes are built on the beeper's tone (the stock's 2 kHz unless Sound > Tone says another): the chime the tone
//! and a fifth over it, FAIL's note an octave under it. The beeper's switch silences them as it does every beep.

use std::time::{Duration, Instant};

/// FAIL's note again, while FAIL holds (*Repeat*).
pub const REMIND: Duration = Duration::from_secs(2);
/// The steady times offered as buttons; another is typed.
pub const STEADY_MS: [u32; 3] = [500, 1000, 2000];
/// The steady times a typed one may be.
pub const STEADY_RANGE_MS: (u32, u32) = (100, 10_000);

/// What the limit test plays when PASS has held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PassSound {
    Off,
    #[default]
    Chime,
}

/// What the limit test plays when FAIL has held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FailSound {
    #[default]
    Off,
    Once,
    Repeat,
}

/// How long the limit test's notes are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteLength {
    Short,
    #[default]
    Medium,
    Long,
}

impl PassSound {
    pub const ALL: [Self; 2] = [Self::Off, Self::Chime];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Chime => "Chime",
        }
    }
}

impl FailSound {
    pub const ALL: [Self; 3] = [Self::Off, Self::Once, Self::Repeat];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Once => "Once",
            Self::Repeat => "Repeat",
        }
    }
}

impl NoteLength {
    pub const ALL: [Self; 3] = [Self::Short, Self::Medium, Self::Long];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Short => "Short",
            Self::Medium => "Medium",
            Self::Long => "Long",
        }
    }

    /// A note's length, ms: the chime's first (its second is half as long again), half of FAIL's.
    pub const fn ms(self) -> u32 {
        match self {
            Self::Short => 60,
            Self::Medium => 120,
            Self::Long => 240,
        }
    }
}

/// A word of the settings file or a script for one of these: its name in lower case.
pub fn parse<T: Copy>(all: &[T], name: impl Fn(T) -> &'static str, word: &str) -> Option<T> {
    all.iter().copied().find(|v| name(*v).eq_ignore_ascii_case(word.trim()))
}

/// The limit test's sound, as the settings set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitSound {
    pub pass: PassSound,
    pub fail: FailSound,
    /// How long a verdict holds before it sounds, ms.
    pub steady_ms: u32,
    pub length: NoteLength,
}

impl Default for LimitSound {
    /// As the meter comes: the chime on PASS, FAIL silent, 1 s, Medium.
    fn default() -> Self {
        Self { pass: PassSound::Chime, fail: FailSound::Off, steady_ms: 1000, length: NoteLength::Medium }
    }
}

impl LimitSound {
    pub fn steady(&self) -> Duration {
        Duration::from_millis(u64::from(self.steady_ms))
    }

    /// Nothing would sound: the steady time and the length have nothing to act on.
    pub fn silent(&self) -> bool {
        self.pass == PassSound::Off && self.fail == FailSound::Off
    }

    /// The tune a new length is heard in: the chime, unless FAIL's note is the only sound in use.
    pub fn heard_in_use(&self) -> Tune {
        if self.pass == PassSound::Off && self.fail != FailSound::Off {
            Tune::Fail
        } else {
            Tune::Chime
        }
    }
}

/// A tune of the limit test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tune {
    Chime,
    Fail,
}

impl Tune {
    /// The word scripts check it by.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Chime => "chime",
            Self::Fail => "fail",
        }
    }

    /// Its notes in `length` on the beeper's tone `tone_hz` (0: the stock's 2 kHz): the chime the tone, a rest of a
    /// quarter note, then a fifth over it half as long again; FAIL's one note an octave under the tone, twice as long.
    pub fn notes(self, length: NoteLength, tone_hz: u32) -> Vec<Note> {
        let (tone, l) = (if tone_hz == 0 { 2000 } else { tone_hz }, length.ms());
        match self {
            Self::Chime => {
                vec![Note { hz: tone, ms: l, rest_ms: l / 4 }, Note { hz: tone * 3 / 2, ms: l * 3 / 2, rest_ms: 0 }]
            }
            Self::Fail => vec![Note { hz: tone / 2, ms: 2 * l, rest_ms: 0 }],
        }
    }
}

/// A note the buzzer plays: its pitch, how long it sounds, and the rest after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub hz: u32,
    pub ms: u32,
    pub rest_ms: u32,
}

/// Where the limit test's sound stands: the verdict and since when it holds, what has played for it.
#[derive(Clone, Copy, Debug, Default)]
pub struct LimitSounds {
    /// The newest reading looked at, and its verdict: PASS `Some(true)`, FAIL `Some(false)`, none `None`.
    seen: Option<u64>,
    verdict: Option<bool>,
    since: Option<Instant>,
    /// The chime has played for this PASS; FAIL's note for this FAIL, and when it plays again (Repeat).
    chimed: bool,
    noted: bool,
    remind_at: Option<Instant>,
}

impl LimitSounds {
    /// The newest reading (`seq`; `None`: none) and its verdict, at `now`. A verdict that changes starts its steady
    /// time; a reading that is not PASS arms the chime, one that is not FAIL arms FAIL's note.
    pub fn look(&mut self, seq: Option<u64>, verdict: Option<bool>, now: Instant) {
        if seq == self.seen && verdict == self.verdict {
            return;
        }
        self.seen = seq;
        if verdict != self.verdict || self.since.is_none() {
            self.verdict = verdict;
            self.since = Some(now);
        }
        if verdict != Some(true) {
            self.chimed = false;
        }
        if verdict != Some(false) {
            self.noted = false;
        }
    }

    /// The time is `now`: the tune to play, if one is due, and whether a verdict has just held - a part judged, PASS
    /// `Some(true)` or FAIL `Some(false)`, once for each, whatever sounds.
    pub fn tick(&mut self, set: &LimitSound, now: Instant) -> Held {
        let none = Held::default();
        let (Some(pass), Some(since)) = (self.verdict, self.since) else { return none };
        if now.saturating_duration_since(since) < set.steady() {
            return none;
        }
        if pass {
            if self.chimed {
                return none;
            }
            self.chimed = true;
            return Held { judged: Some(true), tune: (set.pass == PassSound::Chime).then_some(Tune::Chime) };
        }
        if !self.noted {
            self.noted = true;
            self.remind_at = Some(now + REMIND);
            return Held { judged: Some(false), tune: (set.fail != FailSound::Off).then_some(Tune::Fail) };
        }
        if set.fail == FailSound::Repeat && self.remind_at.is_some_and(|at| now >= at) {
            self.remind_at = Some(now + REMIND);
            return Held { judged: None, tune: Some(Tune::Fail) };
        }
        none
    }

    /// The verdict on show has held for the steady time at `now`: the Limits tab's lamp fills.
    pub fn held(&self, set: &LimitSound, now: Instant) -> bool {
        self.verdict.is_some() && self.since.is_some_and(|s| now.saturating_duration_since(s) >= set.steady())
    }
}

/// What a tick found: a part judged (a verdict that has just held), and the tune to play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub judged: Option<bool>,
    pub tune: Option<Tune>,
}

/// The parts the limit test judged since the readings started over (CLEAR, a new segment): a verdict that held for
/// the steady time is a part, counted once - passed, or failed under the low limit or over the high one - and its
/// value as shown (less REL's reference) widens their spread.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Parts {
    pub passed: u64,
    pub low: u64,
    pub high: u64,
    /// the lowest and the highest value judged
    pub spread: Option<(f64, f64)>,
}

impl Parts {
    /// A part judged: PASS, or FAIL under the low limit (`low`) or over the high one, with its value.
    pub fn judge(&mut self, pass: bool, low: bool, value: f64) {
        match (pass, low) {
            (true, _) => self.passed += 1,
            (false, true) => self.low += 1,
            (false, false) => self.high += 1,
        }
        self.spread = Some(self.spread.map_or((value, value), |(a, b)| (a.min(value), b.max(value))));
    }

    pub fn total(&self) -> u64 {
        self.passed + self.low + self.high
    }

    /// The passed share in percent; none before the first part.
    pub fn share(&self) -> Option<f64> {
        (self.total() > 0).then(|| self.passed as f64 * 100.0 / self.total() as f64)
    }
}

impl super::App {
    /// Plays a tune of the limit test: in the settings' length, on the beeper's tone (the beeper's switch has the last
    /// word). The scripts see what played.
    pub(super) fn play_tune(&mut self, tune: Tune) {
        self.meter.play(&tune.notes(self.limit.sound.length, self.beeper_hz));
        self.limit.last_tune = Some(tune);
        self.limit.tunes_played += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASS: Option<bool> = Some(true);
    const FAIL: Option<bool> = Some(false);

    /// Readings every 100 ms with the verdicts given, a look and a tick at each; the tunes and when (ms).
    fn run(set: &LimitSound, verdicts: &[Option<bool>]) -> Vec<(u64, Tune)> {
        let t0 = Instant::now();
        let mut s = LimitSounds::default();
        let mut out = Vec::new();
        for (i, v) in verdicts.iter().enumerate() {
            let ms = 100 * i as u64;
            let now = t0 + Duration::from_millis(ms);
            s.look(Some(i as u64), *v, now);
            if let Some(t) = s.tick(set, now).tune {
                out.push((ms, t));
            }
        }
        out
    }

    fn of(v: Option<bool>, n: usize) -> Vec<Option<bool>> {
        vec![v; n]
    }

    #[test]
    fn a_pass_that_holds_chimes_once() {
        let set = LimitSound::default();
        // PASS from the start (the test switched on): after the steady second, and only then
        assert_eq!(run(&set, &of(PASS, 40)), [(1000, Tune::Chime)]);
        // a PASS shorter than the steady time chimes nothing
        let short = [of(PASS, 9), of(None, 5)].concat();
        assert!(run(&set, &short).is_empty());
    }

    /// Probing parts: the probes off between them (an overload: no verdict) arm the chime, so each good part chimes;
    /// a bad one in between does not stop the next good one chiming.
    #[test]
    fn every_good_part_chimes() {
        let set = LimitSound::default();
        let parts =
            [of(PASS, 15), of(None, 5), of(PASS, 15), of(None, 5), of(FAIL, 15), of(None, 5), of(PASS, 15)].concat();
        let chimes: Vec<u64> = run(&set, &parts)
            .into_iter()
            .map(|(ms, t)| {
                assert_eq!(t, Tune::Chime);
                ms
            })
            .collect();
        assert_eq!(chimes, [1000, 3000, 7000]);
    }

    /// A reading that leaves PASS for a moment rearms it: the chime again once PASS has held again.
    #[test]
    fn a_moment_out_of_pass_rearms_the_chime() {
        let set = LimitSound::default();
        let v = [of(PASS, 15), of(FAIL, 1), of(PASS, 15)].concat();
        assert_eq!(run(&set, &v), [(1000, Tune::Chime), (2600, Tune::Chime)]);
    }

    #[test]
    fn fail_sounds_once_or_again_every_two_seconds() {
        let v = [of(FAIL, 60), of(PASS, 5), of(FAIL, 15)].concat();
        let once = LimitSound { pass: PassSound::Off, fail: FailSound::Once, ..LimitSound::default() };
        assert_eq!(run(&once, &v), [(1000, Tune::Fail), (7500, Tune::Fail)]);
        let repeat = LimitSound { fail: FailSound::Repeat, ..once };
        assert_eq!(run(&repeat, &v), [(1000, Tune::Fail), (3000, Tune::Fail), (5000, Tune::Fail), (7500, Tune::Fail)]);
        // off: FAIL is silent, and the chime plays for the PASS between when it holds (not here: 0.5 s)
        assert!(run(&LimitSound::default(), &v).is_empty());
    }

    #[test]
    fn the_steady_time_is_the_settings() {
        let set = LimitSound { steady_ms: 300, ..LimitSound::default() };
        assert_eq!(run(&set, &of(PASS, 10)), [(300, Tune::Chime)]);
        let set = LimitSound { steady_ms: 2500, ..LimitSound::default() };
        assert_eq!(run(&set, &of(PASS, 40)), [(2500, Tune::Chime)]);
    }

    /// A verdict that changes without a new reading (the test switched off, or the limits moved, while held) starts
    /// over too.
    #[test]
    fn a_verdict_that_changes_on_the_same_reading_counts() {
        let (t0, set) = (Instant::now(), LimitSound { fail: FailSound::Repeat, ..LimitSound::default() });
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut s = LimitSounds::default();
        s.look(Some(7), FAIL, at(0));
        assert_eq!(s.tick(&set, at(1000)).tune, Some(Tune::Fail));
        // switched off while held: no more reminders
        s.look(Some(7), None, at(1500));
        assert_eq!(s.tick(&set, at(3000)).tune, None);
        // limits moved over the held reading: PASS, and its chime once it has held
        s.look(Some(7), PASS, at(4000));
        assert_eq!(s.tick(&set, at(4500)).tune, None);
        assert_eq!(s.tick(&set, at(5000)).tune, Some(Tune::Chime));
    }

    /// Each verdict that holds is one part, whatever sounds: the probes on three parts (two good, one bad), lifted
    /// between them; a FAIL's reminders are no new parts. The lamp is held from the steady time on.
    #[test]
    fn a_verdict_that_holds_is_one_part() {
        let (t0, silent) =
            (Instant::now(), LimitSound { pass: PassSound::Off, fail: FailSound::Repeat, ..LimitSound::default() });
        let mut s = LimitSounds::default();
        let parts = [of(PASS, 15), of(None, 5), of(FAIL, 40), of(None, 5), of(PASS, 15)].concat();
        let mut judged = Vec::new();
        for (i, v) in parts.iter().enumerate() {
            let now = t0 + Duration::from_millis(100 * i as u64);
            s.look(Some(i as u64), *v, now);
            let held = s.tick(&silent, now);
            if let Some(p) = held.judged {
                judged.push((100 * i, p));
            }
            // held from the steady time on: a second after the run of this verdict began
            let start = parts[..=i].iter().rposition(|x| x != v).map_or(0, |k| k + 1);
            assert_eq!(s.held(&silent, now), v.is_some() && 100 * (i - start) >= 1000, "at {} ms", 100 * i);
        }
        assert_eq!(judged, [(1000, true), (3000, false), (7500, true)]);
        // the tally
        let mut p = Parts::default();
        p.judge(true, false, 0.5);
        p.judge(false, true, 0.39);
        p.judge(false, false, 0.62);
        p.judge(true, false, 0.47);
        assert_eq!((p.passed, p.low, p.high, p.total(), p.spread), (2, 1, 1, 4, Some((0.39, 0.62))));
        assert_eq!(p.share(), Some(50.0));
        assert_eq!(Parts::default().share(), None);
    }

    #[test]
    fn the_notes_are_built_on_the_tone() {
        let n = |hz, ms, rest_ms| Note { hz, ms, rest_ms };
        assert_eq!(Tune::Chime.notes(NoteLength::Medium, 0), [n(2000, 120, 30), n(3000, 180, 0)]);
        assert_eq!(Tune::Fail.notes(NoteLength::Medium, 0), [n(1000, 240, 0)]);
        assert_eq!(Tune::Chime.notes(NoteLength::Short, 4000), [n(4000, 60, 15), n(6000, 90, 0)]);
        assert_eq!(Tune::Fail.notes(NoteLength::Long, 3000), [n(1500, 480, 0)]);
    }

    #[test]
    fn the_settings_words() {
        assert_eq!(parse(&FailSound::ALL, FailSound::name, " repeat"), Some(FailSound::Repeat));
        assert_eq!(parse(&NoteLength::ALL, NoteLength::name, "LONG"), Some(NoteLength::Long));
        assert_eq!(parse(&PassSound::ALL, PassSound::name, "bell"), None);
    }
}
