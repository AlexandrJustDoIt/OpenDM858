// SPDX-License-Identifier: GPL-2.0-or-later

//! PROBE RUSH - the easter egg (hold RUN for two seconds). The player is a test probe at the bottom of the screen,
//! steered by a finger; measurement symbols fall from the top. Catch the ones of the function asked for ("MEASURE Ω"),
//! leave the others (WRONG FUNCTION), dodge the high-voltage spikes - each one blows a fuse (OVERLOAD); three blown
//! fuses read OL. Every eight right catches go a range up (100 mV ... 1000 V, then OVER RANGE): faster, and another
//! function to measure. A golden CAL calibrates a fuse back in. The beeper plays it: a blip per catch, a buzz for the
//! wrong function, a long tone for an overload.
//!
//! Pure logic on a 1024 x 600 field, stepped by time; the screen draws its sprites (ui/game.slint).

use std::collections::VecDeque;

/// The field.
pub const FIELD_W: f32 = 1024.0;
pub const FIELD_H: f32 = 600.0;
/// The probe: its tip's top edge, and half its catching width.
pub const TIP_Y: f32 = 486.0;
const CATCH_HALF: f32 = 34.0;
/// An item's size.
pub const ITEM: f32 = 64.0;
/// Right catches per range.
const PER_LEVEL: u32 = 8;
pub const FUSES: u8 = 3;

/// What falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sym {
    Volt,
    Ohm,
    Amp,
    Farad,
    Hertz,
    /// A high-voltage transient: blows a fuse.
    Spike,
    /// Calibration: a fuse back.
    Cal,
}

impl Sym {
    /// The functions to measure.
    pub const FUNCTIONS: [Sym; 5] = [Sym::Volt, Sym::Ohm, Sym::Amp, Sym::Farad, Sym::Hertz];

    pub fn label(self) -> &'static str {
        match self {
            Sym::Volt => "V",
            Sym::Ohm => "\u{3a9}",
            Sym::Amp => "A",
            Sym::Farad => "F",
            Sym::Hertz => "Hz",
            Sym::Spike => "HV",
            Sym::Cal => "CAL",
        }
    }

    /// Its colour, 0xRRGGBB.
    pub fn color(self) -> u32 {
        match self {
            Sym::Volt => 0xf2f020,
            Sym::Ohm => 0x35d6ff,
            Sym::Amp => 0xff9a2e,
            Sym::Farad => 0xe068ff,
            Sym::Hertz => 0x45e57a,
            Sym::Spike => 0xff3b3b,
            Sym::Cal => 0xffd24a,
        }
    }

    /// What the meter would call it, for the target box.
    pub fn function_name(self) -> &'static str {
        match self {
            Sym::Volt => "VOLTAGE",
            Sym::Ohm => "RESISTANCE",
            Sym::Amp => "CURRENT",
            Sym::Farad => "CAPACITANCE",
            Sym::Hertz => "FREQUENCY",
            Sym::Spike => "HV",
            Sym::Cal => "CAL",
        }
    }
}

/// A falling item.
#[derive(Clone, Debug)]
pub struct Item {
    pub sym: Sym,
    pub x: f32,
    pub y: f32,
    vy: f32,
}

/// A spark of a catch.
#[derive(Clone, Debug)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    pub life: f32,
    pub color: u32,
}

/// A message in the middle of the field until `until` (seconds of the game).
#[derive(Clone, Debug)]
pub struct Msg {
    pub text: String,
    pub color: u32,
    pub until: f64,
}

pub struct Game {
    rng: u64,
    /// Seconds since the start.
    pub t: f64,
    pub player_x: f32,
    target_x: f32,
    pub items: Vec<Item>,
    pub parts: Vec<Particle>,
    pub score: u32,
    pub best: u32,
    pub fuses: u8,
    pub combo: u32,
    pub level: u32,
    caught: u32,
    pub target: Sym,
    spawn_in: f64,
    pub msg: Option<Msg>,
    /// The field flashes red until then (an overload).
    pub flash_until: f64,
    pub over: bool,
    pub sound: bool,
    /// The beeper's switchings to come: (at, on).
    beeps: VecDeque<(f64, bool)>,
}

impl Game {
    pub fn new(seed: u64, best: u32, sound: bool) -> Self {
        let mut g = Self {
            rng: seed | 1,
            t: 0.0,
            player_x: FIELD_W / 2.0,
            target_x: FIELD_W / 2.0,
            items: Vec::new(),
            parts: Vec::new(),
            score: 0,
            best,
            fuses: FUSES,
            combo: 0,
            level: 0,
            caught: 0,
            target: Sym::Volt,
            spawn_in: 1.2,
            msg: None,
            flash_until: 0.0,
            over: false,
            sound,
            beeps: VecDeque::new(),
        };
        g.target = Sym::FUNCTIONS[g.rand_below(Sym::FUNCTIONS.len())];
        g.say(&format!("MEASURE {}!  dodge HV", g.target.label()), 0xffffff, 2.5);
        g.tune(&[(60, 60), (60, 60), (160, 0)]);
        g
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 40) as f32 / (1u64 << 24) as f32
    }

    fn rand_below(&mut self, n: usize) -> usize {
        ((self.rand() * n as f32) as usize).min(n - 1)
    }

    /// The range the level stands for.
    pub fn range_name(&self) -> String {
        const R: [&str; 5] = ["100 mV", "1 V", "10 V", "100 V", "1000 V"];
        match R.get(self.level as usize) {
            Some(r) => (*r).to_string(),
            None => format!("OVER RANGE x{}", self.level as usize - R.len() + 1),
        }
    }

    /// The combo's multiplier.
    pub fn multiplier(&self) -> u32 {
        (1 + self.combo / 3).min(8)
    }

    fn say(&mut self, text: &str, color: u32, secs: f64) {
        self.msg = Some(Msg { text: text.to_string(), color, until: self.t + secs });
    }

    /// A tune on the beeper: (on ms, off ms) after whatever is queued.
    fn tune(&mut self, notes: &[(u32, u32)]) {
        let mut at = self.beeps.back().map_or(self.t, |&(t, _)| t.max(self.t));
        for &(on, off) in notes {
            self.beeps.push_back((at, true));
            at += on as f64 / 1000.0;
            self.beeps.push_back((at, false));
            at += off as f64 / 1000.0;
        }
    }

    /// The beeper's state now: `Some(on)` when it changes.
    pub fn beeper(&mut self) -> Option<bool> {
        let mut last = None;
        while self.beeps.front().is_some_and(|&(at, _)| at <= self.t) {
            last = self.beeps.pop_front().map(|(_, on)| on);
        }
        if self.sound { last } else { last.map(|_| false) }
    }

    /// The finger at x: the probe follows.
    pub fn pointer(&mut self, x: f32) {
        self.target_x = x.clamp(40.0, FIELD_W - 40.0);
    }

    fn burst(&mut self, x: f32, y: f32, color: u32, n: usize) {
        for _ in 0..n {
            let a = self.rand() * std::f32::consts::TAU;
            let v = 120.0 + self.rand() * 260.0;
            let life = 0.5 + self.rand() * 0.3;
            self.parts.push(Particle { x, y, vx: a.cos() * v, vy: a.sin() * v - 120.0, life, color });
        }
    }

    /// Time passes: `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.t += dt as f64;
        for p in &mut self.parts {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vy += 600.0 * dt;
            p.life -= dt;
        }
        self.parts.retain(|p| p.life > 0.0);
        if self.msg.as_ref().is_some_and(|m| self.t > m.until) {
            self.msg = None;
        }
        if self.over {
            return;
        }
        self.player_x += (self.target_x - self.player_x) * (dt * 16.0).min(1.0);
        // what falls next: faster and denser a range up, more spikes too
        self.spawn_in -= dt as f64;
        if self.spawn_in <= 0.0 {
            let spike = (0.10 + 0.025 * self.level as f32).min(0.32);
            let r = self.rand();
            let sym = if r < spike {
                Sym::Spike
            } else if r < spike + 0.03 && self.fuses < FUSES {
                Sym::Cal
            } else if self.rand() < 0.45 {
                self.target
            } else {
                Sym::FUNCTIONS[self.rand_below(Sym::FUNCTIONS.len())]
            };
            let x = 60.0 + self.rand() * (FIELD_W - 120.0);
            let vy = 150.0 * 1.13f32.powi(self.level as i32) + self.rand() * 50.0;
            // out from behind the bar at the top
            self.items.push(Item { sym, x, y: 30.0, vy });
            self.spawn_in = (0.95 * 0.92f64.powi(self.level as i32)).max(0.28) + self.rand() as f64 * 0.25;
        }
        let mut caught = Vec::new();
        let px = self.player_x;
        self.items.retain_mut(|it| {
            it.y += it.vy * dt;
            let bottom = it.y + ITEM / 2.0;
            if bottom >= TIP_Y && it.y - ITEM / 2.0 <= TIP_Y + 24.0 && (it.x - px).abs() < CATCH_HALF + ITEM / 2.0 - 8.0 {
                caught.push(it.clone());
                return false;
            }
            it.y < FIELD_H + ITEM
        });
        for it in caught {
            self.catch(it);
        }
    }

    fn catch(&mut self, it: Item) {
        match it.sym {
            Sym::Spike => {
                self.fuses = self.fuses.saturating_sub(1);
                self.combo = 0;
                self.flash_until = self.t + 0.35;
                self.burst(it.x, TIP_Y, 0xff3b3b, 26);
                if self.fuses == 0 {
                    self.over = true;
                    self.best = self.best.max(self.score);
                    self.items.clear();
                    self.msg = None;
                    self.tune(&[(500, 120), (120, 120), (700, 0)]);
                } else {
                    self.say("OVERLOAD!  fuse blown", 0xff3b3b, 1.4);
                    self.tune(&[(420, 0)]);
                }
            }
            Sym::Cal => {
                self.fuses = (self.fuses + 1).min(FUSES);
                self.burst(it.x, TIP_Y, 0xffd24a, 18);
                self.say("CALIBRATED  +1 fuse", 0xffd24a, 1.2);
                self.tune(&[(40, 50), (40, 50), (90, 0)]);
            }
            s if s == self.target => {
                self.combo += 1;
                self.score += 10 * self.multiplier() * (1 + self.level);
                self.caught += 1;
                self.burst(it.x, TIP_Y, s.color(), 14);
                if self.caught >= PER_LEVEL {
                    self.caught = 0;
                    self.level += 1;
                    let mut next = self.target;
                    while next == self.target {
                        next = Sym::FUNCTIONS[self.rand_below(Sym::FUNCTIONS.len())];
                    }
                    self.target = next;
                    self.say(&format!("RANGE UP  {}   MEASURE {}", self.range_name(), next.label()), 0x45e57a, 2.0);
                    self.tune(&[(50, 40), (50, 40), (50, 40), (160, 0)]);
                } else {
                    self.tune(&[(35, 0)]);
                }
            }
            _ => {
                self.combo = 0;
                self.score = self.score.saturating_sub(5);
                self.burst(it.x, TIP_Y, 0xff9a2e, 8);
                self.say("WRONG FUNCTION", 0xff9a2e, 1.0);
                self.tune(&[(180, 0)]);
            }
        }
    }

    /// Three fuses blown at once (the scripts' look at the OL screen).
    pub fn blow_all(&mut self) {
        self.fuses = 0;
        self.over = true;
        self.best = self.best.max(self.score);
        self.items.clear();
        self.msg = None;
    }

    /// How far along the current range (0..1).
    pub fn range_progress(&self) -> f32 {
        self.caught as f32 / PER_LEVEL as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drop_on_probe(g: &mut Game, sym: Sym) {
        g.items.clear();
        g.spawn_in = 100.0;
        let x = g.player_x;
        g.items.push(Item { sym, x, y: TIP_Y - ITEM, vy: 300.0 });
        for _ in 0..20 {
            g.step(0.02);
        }
    }

    #[test]
    fn the_right_function_scores_the_wrong_one_costs_and_a_spike_blows_a_fuse() {
        let mut g = Game::new(42, 0, true);
        let target = g.target;
        drop_on_probe(&mut g, target);
        assert_eq!(g.combo, 1);
        assert_eq!(g.score, 10);
        let wrong = *Sym::FUNCTIONS.iter().find(|&&s| s != target).unwrap();
        drop_on_probe(&mut g, wrong);
        assert_eq!((g.combo, g.score), (0, 5), "WRONG FUNCTION: the combo and five points");
        drop_on_probe(&mut g, Sym::Spike);
        assert_eq!(g.fuses, FUSES - 1);
        assert!(g.msg.as_ref().is_some_and(|m| m.text.contains("OVERLOAD")));
        drop_on_probe(&mut g, Sym::Cal);
        assert_eq!(g.fuses, FUSES);
    }

    #[test]
    fn eight_right_catches_go_a_range_up_and_three_spikes_read_ol() {
        let mut g = Game::new(7, 100, true);
        let first = g.target;
        for _ in 0..PER_LEVEL {
            let t = g.target;
            drop_on_probe(&mut g, t);
        }
        assert_eq!(g.level, 1);
        assert_ne!(g.target, first, "another function to measure");
        assert_eq!(g.range_name(), "1 V");
        for _ in 0..FUSES {
            drop_on_probe(&mut g, Sym::Spike);
        }
        assert!(g.over);
        assert_eq!(g.best, g.score.max(100));
    }

    #[test]
    fn a_miss_is_no_catch_and_the_beeper_plays_the_tune() {
        let mut g = Game::new(1, 0, true);
        g.items.clear();
        g.spawn_in = 100.0;
        g.items.push(Item { sym: g.target, x: g.player_x + 300.0, y: 300.0, vy: 400.0 });
        for _ in 0..60 {
            g.step(0.02);
        }
        assert_eq!(g.score, 0);
        assert!(g.items.is_empty(), "it fell off the field");
        // the start tune: on and off again
        let mut g = Game::new(1, 0, true);
        assert_eq!(g.beeper(), Some(true));
        g.step(0.07);
        assert_eq!(g.beeper(), Some(false));
        let mut g = Game::new(1, 0, false);
        assert_eq!(g.beeper(), Some(false), "muted: the beeper stays off");
    }
}
