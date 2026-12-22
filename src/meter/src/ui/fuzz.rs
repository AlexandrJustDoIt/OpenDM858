// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The trend under random fingers (docs/todo.md, "The trend's gestures under fuzzing"): one and two fingers on the
//! chart and beside it - taps, drags, pinches, pans, cancels, a third finger - with readings, clears, spans, scales,
//! functions, ranges, REL and holds between them, through the screen's own way from a finger to the chart
//! ([`SlintView::touches`]). After every step what must hold is checked: the view in the history and the time, the
//! cursors, the axis finite and the right way up, nothing left of a gesture once its fingers are up, no label that
//! reads NaN or inf, and now and then the frames adding up to a whole frame. A failure names its seed and step and
//! the steps before it.
//!
//! Before the fingers, hours of readings: quiet stretches, noisy ones and ones that swing widely, as a long log has
//! them, at the rate the seed picks - a span of hours down to seconds and back is where the trend was seen slow.
//!
//! `cargo test fuzz` runs a few seeds briefly; `OPEN_DM_FUZZ=STEPS cargo test fuzz -- --ignored` runs long ones.

use super::*;
use crate::app::{TrendScale, TrendSpan};
use crate::view::View;

/// xorshift64*: the same steps for the same seed, on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn chance(&mut self, p: f64) -> bool {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }

    fn within(&mut self, a: i32, b: i32) -> i32 {
        a + self.below((b - a + 1).max(1) as u64) as i32
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u64) as usize]
    }
}

struct Fuzz {
    v: SlintView,
    app: App,
    rng: Rng,
    seed: u64,
    step: usize,
    log: Vec<String>,
    seen: Seen,
    /// the frames of a marathon (two fingers kept down long), once every 200 steps; none at 0
    marathon: usize,
}

/// What runs went through: that the fingers and the readings got where they are meant to.
#[derive(Clone, Copy, Debug)]
struct Seen {
    /// steps checked, and those of them whose chart's columns were held against the memory's
    checks: u64,
    columns: u64,
    /// checks of a chart looked back at, of one with its values magnified by two fingers, of one with cursors
    paused: u64,
    magnified: u64,
    cursors: u64,
    /// two-finger gestures that changed the span
    spans: u64,
    /// the narrowest and the widest scale on show
    narrowest: f64,
    widest: f64,
    /// the most readings the memory held, and the checks made with it full (its oldest readings going)
    readings: u64,
    full: u64,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            checks: 0,
            columns: 0,
            paused: 0,
            magnified: 0,
            cursors: 0,
            spans: 0,
            narrowest: f64::INFINITY,
            widest: 0.0,
            readings: 0,
            full: 0,
        }
    }
}

impl Seen {
    fn add(&mut self, b: &Seen) {
        self.checks += b.checks;
        self.columns += b.columns;
        self.paused += b.paused;
        self.magnified += b.magnified;
        self.cursors += b.cursors;
        self.spans += b.spans;
        self.narrowest = self.narrowest.min(b.narrowest);
        self.widest = self.widest.max(b.widest);
        self.readings = self.readings.max(b.readings);
        self.full += b.full;
    }
}

impl Fuzz {
    /// A run on a meter just started, on the screen `v` (Slint starts once a thread: one screen for every seed). The
    /// simulated front end is the DM858's: its noise, its timing, the conversions a range change throws away.
    fn new(v: SlintView, seed: u64, marathon: usize) -> Self {
        let app = App::start(
            crate::app::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Dm858, crate::app::SIM_INPUT),
            None,
            crate::app::Clock::sim(crate::script::FRAME),
        );
        Self { v, app, rng: Rng(seed.max(1)), seed, step: 0, log: Vec::new(), seen: Seen::default(), marathon }
    }

    fn note(&mut self, what: String) {
        self.log.push(format!("{}: {what}", self.step));
    }

    fn fail(&self, what: &str) -> ! {
        let from = self.log.len().saturating_sub(40);
        panic!(
            "fuzz seed {} step {}: {what}\nthe steps before it:\n{}",
            self.seed,
            self.step,
            self.log[from..].join("\n")
        );
    }

    /// The trend's grid on the screen (where it is when the trend is on show).
    fn grid(&self) -> (i32, i32, i32, i32) {
        let ui = &self.v.ui;
        (
            ui.get_trend_grid_x().round() as i32,
            ui.get_trend_grid_y().round() as i32,
            ui.get_trend_points(),
            ui.get_trend_rows(),
        )
    }

    /// A place for a finger: on the grid, mostly, else anywhere on the screen (the rail, the keys, the strip).
    fn place(&mut self) -> (i32, i32) {
        let (x, y, w, h) = self.grid();
        if self.rng.chance(0.8) {
            (self.rng.within(x - 20, x + w + 30), self.rng.within(y - 15, y + h + 15))
        } else {
            (self.rng.within(0, 1023), self.rng.within(0, 599))
        }
    }

    /// A frame: perhaps a reading, then the screen.
    fn frame(&mut self) {
        if self.rng.chance(0.3) {
            self.app.measure();
        }
        self.v.render(&self.app);
    }

    fn touch(&mut self, batch: &[Touch]) {
        self.v.touches(&mut self.app, batch);
    }

    /// A step of a moving finger: mostly a little way, sometimes a jump, sometimes nowhere.
    fn walk(&mut self, (x, y): (i32, i32)) -> (i32, i32) {
        match self.rng.below(10) {
            0 => (self.rng.within(-50, 1100), self.rng.within(-30, 650)),
            1 | 2 => (x, y),
            _ => (x + self.rng.within(-40, 40), y + self.rng.within(-12, 12)),
        }
    }

    fn one_finger(&mut self) {
        let mut p = self.place();
        let n = self.rng.below(25);
        let cancel = self.rng.chance(0.12);
        self.note(format!("one finger at {p:?}, {n} moves{}", if cancel { ", cancelled" } else { "" }));
        self.touch(&[Touch::new(0, Phase::Down, p.0, p.1)]);
        for _ in 0..n {
            p = self.walk(p);
            self.touch(&[Touch::new(0, Phase::Move, p.0, p.1)]);
            if self.rng.chance(0.5) {
                self.frame();
            }
            self.check();
        }
        self.touch(&[Touch::new(0, if cancel { Phase::Cancel } else { Phase::Up }, p.0, p.1)]);
        self.frame();
        self.fingers_gone();
    }

    fn two_fingers(&mut self) {
        let (x, y, w, h) = self.grid();
        let mid = (self.rng.within(x - 30, x + w + 30), self.rng.within(y - 20, y + h + 20));
        let gap = (self.rng.within(-150, 150), self.rng.within(-80, 80));
        let mut a = (mid.0 - gap.0 / 2, mid.1 - gap.1 / 2);
        let mut b = (mid.0 + gap.0 / 2, mid.1 + gap.1 / 2);
        // what the fingers do: spread or close across, up and down, move together, or anything
        let kind = self.rng.below(5);
        let n = self.rng.below(40);
        let third = self.rng.chance(0.1);
        self.note(format!(
            "two fingers at {a:?} {b:?}, kind {kind}, {n} moves{}",
            if third { ", a third" } else { "" }
        ));
        self.touch(&[Touch::new(0, Phase::Down, a.0, a.1)]);
        if self.rng.chance(0.3) {
            self.frame();
        }
        self.touch(&[Touch::new(1, Phase::Down, b.0, b.1)]);
        let step = (self.rng.within(-12, 12), self.rng.within(-8, 8));
        let span = self.app.trend.seconds();
        for i in 0..n {
            match kind {
                0 => (a.0, b.0) = (a.0 - step.0, b.0 + step.0),
                1 => (a.1, b.1) = (a.1 - step.1, b.1 + step.1),
                2 => (a, b) = ((a.0 + step.0, a.1 + step.1), (b.0 + step.0, b.1 + step.1)),
                3 => (a, b) = ((a.0 + step.0, a.1 - step.1), (b.0 - step.0 / 2, b.1 + step.1)),
                _ => (a, b) = (self.walk(a), self.walk(b)),
            }
            // a frame moves both fingers, one after the other; now and then only one of them
            let batch = match self.rng.below(6) {
                0 => vec![Touch::new(0, Phase::Move, a.0, a.1)],
                1 => vec![Touch::new(1, Phase::Move, b.0, b.1)],
                _ => vec![Touch::new(0, Phase::Move, a.0, a.1), Touch::new(1, Phase::Move, b.0, b.1)],
            };
            self.touch(&batch);
            if third && i == n / 2 {
                let c = self.place();
                self.touch(&[Touch::new(2, Phase::Down, c.0, c.1)]);
                self.touch(&[Touch::new(2, Phase::Move, c.0 + 30, c.1)]);
                self.touch(&[Touch::new(2, Phase::Up, c.0 + 30, c.1)]);
            }
            self.frame();
            self.check();
        }
        // they lift in either order, or one is lost (cancelled); the other may move on alone first
        let (first, second) = if self.rng.chance(0.5) { ((0, a), (1, b)) } else { ((1, b), (0, a)) };
        let end = |rng: &mut Rng| if rng.chance(0.15) { Phase::Cancel } else { Phase::Up };
        let phase = end(&mut self.rng);
        self.touch(&[Touch::new(first.0, phase, first.1 .0, first.1 .1)]);
        if self.rng.chance(0.4) {
            let mut p = second.1;
            for _ in 0..self.rng.below(8) {
                p = self.walk(p);
                self.touch(&[Touch::new(second.0, Phase::Move, p.0, p.1)]);
                self.frame();
            }
            let phase = end(&mut self.rng);
            self.touch(&[Touch::new(second.0, phase, p.0, p.1)]);
        } else {
            let phase = end(&mut self.rng);
            self.touch(&[Touch::new(second.0, phase, second.1 .0, second.1 .1)]);
        }
        self.frame();
        if self.app.trend.seconds() != span {
            self.seen.spans += 1;
        }
        self.fingers_gone();
    }

    /// Two fingers kept down for `frames` reports of the panel (100 a second) - the midpoint, their distance and the
    /// angle of the line through them each a slow wave of its own, so pinches across and up and down, turns and pans
    /// overlap all the way - with the readings coming as they do, and everything checked every tenth frame.
    fn marathon(&mut self, frames: usize) {
        let (x, y, w, h) = self.grid();
        let (cx0, cy0) = (f64::from(x + w / 2), f64::from(y + h / 2));
        // each motion: two sines of random speeds and phases, starting at nothing
        let mut waves = [(0.0, 0.0, 0.0, 0.0); 4];
        for wv in &mut waves {
            *wv = (
                0.4 + self.rng.below(100) as f64 / 100.0,
                self.rng.below(628) as f64 / 100.0,
                1.3 + self.rng.below(200) as f64 / 100.0,
                self.rng.below(628) as f64 / 100.0,
            );
        }
        let at = |(f1, p1, f2, p2): (f64, f64, f64, f64), t: f64| {
            0.6 * ((f1 * t + p1).sin() - p1.sin()) + 0.4 * ((f2 * t + p2).sin() - p2.sin())
        };
        let place = |k: usize| {
            let t = k as f64 / 100.0;
            let (mx, my) = (cx0 + f64::from(w) / 3.0 * at(waves[0], t), cy0 + f64::from(h) / 2.0 * at(waves[1], t));
            let (d, angle) = (150.0 + 110.0 * at(waves[2], t), 0.3 + 1.1 * at(waves[3], t));
            let (hx, hy) = (d / 2.0 * angle.cos(), d / 2.0 * angle.sin());
            (((mx - hx).round() as i32, (my - hy).round() as i32), ((mx + hx).round() as i32, (my + hy).round() as i32))
        };
        self.note(format!("a marathon of {frames} frames"));
        let (a, b) = place(0);
        self.touch(&[Touch::new(0, Phase::Down, a.0, a.1)]);
        self.touch(&[Touch::new(1, Phase::Down, b.0, b.1)]);
        for k in 1..=frames {
            let (a, b) = place(k);
            self.touch(&[Touch::new(0, Phase::Move, a.0, a.1), Touch::new(1, Phase::Move, b.0, b.1)]);
            if k % 10 == 0 {
                self.app.measure();
            }
            self.v.render(&self.app);
            if k % 10 == 0 {
                self.check();
            }
        }
        let (a, b) = place(frames);
        self.touch(&[Touch::new(0, Phase::Up, a.0, a.1), Touch::new(1, Phase::Up, b.0, b.1)]);
        self.frame();
        self.fingers_gone();
    }

    fn double_tap(&mut self) {
        let (x, y, w, h) = self.grid();
        let p = (self.rng.within(x, x + w - 1), self.rng.within(y, y + h - 1));
        self.note(format!("a double tap at {p:?}"));
        for dx in [0, self.rng.within(-6, 6)] {
            self.touch(&[Touch::new(0, Phase::Down, p.0 + dx, p.1)]);
            self.touch(&[Touch::new(0, Phase::Up, p.0 + dx, p.1)]);
            self.v.render(&self.app);
        }
        self.fingers_gone();
    }

    fn readings(&mut self) {
        let v = match self.rng.below(12) {
            0 => 0.0,
            1 => 2e9,
            2 => -0.07,
            3 => 1e-9,
            4 => 1234.5,
            _ => 0.05 + (self.rng.below(2000) as f64 - 1000.0) * 1e-5,
        };
        let n = self.rng.below(30) + 1;
        // now and then the power functions' volts and amps: the volts as the rest read them, amps of their own
        if self.rng.chance(0.25) {
            let amps = self.rng.pick(&[0.0, 1e-5, 0.0084, 0.15, 3.0, -0.02]);
            self.note(format!("{n} readings at {v} V, {amps} A"));
            self.app.set_power_input(v, amps);
        } else {
            self.note(format!("{n} readings at {v}"));
            self.app.set_input(v);
        }
        if self.rng.chance(0.2) {
            let noise = self.rng.pick(&[0.0, 1e-4, 0.01, 0.3]);
            let _ = self.app.set_noise(noise);
        }
        for _ in 0..n {
            self.app.measure();
            if self.rng.chance(0.3) {
                self.v.render(&self.app);
            }
        }
        self.v.render(&self.app);
    }

    fn act(&mut self) {
        use opendm858_dmm::Function;
        let a = match self.rng.below(21) {
            0 => Action::TrendClear,
            1 => Action::TrendLive,
            2 => Action::TrendSpanSet(self.rng.pick(&TrendSpan::ALL)),
            3 => Action::TrendScaleSet(self.rng.pick(&TrendScale::ALL)),
            4 => Action::Function(self.rng.pick(&layout::FN_ROW)),
            5 => Action::Function(self.rng.pick(&[Function::Dcv, Function::Acv, Function::Ohm2])),
            6 => Action::RangeUp,
            7 => Action::RangeDown,
            8 => Action::Auto,
            9 => Action::Rel,
            10 => Action::RunHold,
            11 => Action::Single,
            12 => Action::Section(self.rng.pick(&crate::app::Section::ALL)),
            13 => Action::LimitToggle,
            14 => Action::FilterSet(self.rng.below(crate::app::FILTERS.len() as u64) as u8),
            // the keys as a finger presses them (the shared ones their variant), the reading card's switches, the
            // energy's reset - refused where they do not belong, which is a move too
            15 => Action::Key(self.rng.pick(&layout::FN_ROW)),
            16 => Action::FourWire,
            17 => Action::CounterSwap,
            18 => Action::EnergyReset,
            19 => Action::Sense,
            _ => Action::Back,
        };
        self.note(format!("{a:?}"));
        self.app.run(a);
        self.v.render(&self.app);
    }

    /// Minutes of readings: quiet stretches, noisy ones and ones that swing widely, in turn.
    fn history(&mut self, minutes: u64) {
        let mut left = minutes;
        while left > 0 {
            let chunk = left.min(self.rng.below(40) + 5);
            let (input, noise) = match self.rng.below(4) {
                0 => (0.05, 1e-5),
                1 => (0.05, 0.02),
                2 => (-0.03, 0.3),
                _ => (0.08, 1e-3),
            };
            self.note(format!("{chunk} minutes of readings at {input}, noise {noise}"));
            self.app.set_input(input);
            let _ = self.app.set_noise(noise);
            self.app.meter.advance(std::time::Duration::from_secs(chunk * 60));
            left -= chunk;
        }
        self.app.measure();
        self.v.render(&self.app);
    }

    /// Time passes with nothing touched.
    fn wait(&mut self) {
        let n = self.rng.below(200) + 20;
        self.note(format!("{n} frames alone"));
        for _ in 0..n {
            self.app.measure();
        }
        self.v.render(&self.app);
    }

    /// Every finger is up: nothing of a gesture is left.
    fn fingers_gone(&mut self) {
        if self.v.zoom_y_from.is_some() || self.v.span_from.is_some() {
            self.fail("a gesture's start is still held with every finger up");
        }
        self.check();
    }

    /// What must hold after every step.
    fn check(&mut self) {
        let t = self.app.trend;
        let now = self.app.meter.now_ns();
        self.seen.checks += 1;
        self.seen.paused += u64::from(t.is_paused());
        self.seen.magnified += u64::from(t.zoom_y > 1.0);
        self.seen.cursors += u64::from(t.cursors[0].is_some());
        let mem = self.app.meter.memory();
        self.seen.readings = self.seen.readings.max(mem.span().len());
        self.seen.full += u64::from(mem.span().len() >= mem.capacity() as u64);
        if !(t.zoom_y.is_finite() && t.zoom_y >= 1.0) {
            self.fail(&format!("the values magnified {} times", t.zoom_y));
        }
        if let Some(s) = t.free {
            if !(s.is_finite() && s >= TrendSpan::S10.seconds().unwrap_or(10.0) * 0.98) || t.before_span.is_none() {
                self.fail(&format!("a span of {s} s left by fingers, the span before them {:?}", t.before_span));
            }
        }
        if t.cursors[1].is_some() && t.cursors[0].is_none() {
            self.fail("a second cursor without a first");
        }
        if !t.is_paused() && t.cursors != [None; 2] {
            self.fail(&format!("cursors {:?} on a live chart", t.cursors));
        }
        // (paused, the right edge as kept: a later time than any would leave it unclamped)
        let right_ns = t.right_ns(u64::MAX);
        if t.is_paused() && right_ns > now {
            self.fail(&format!("looking at {right_ns}, past now {now}"));
        }
        if t.cursors.iter().flatten().any(|&c| c > now) {
            self.fail(&format!("a cursor past now: {:?}, now {now}", t.cursors));
        }
        // the columns kept from frame to frame are those the history makes afresh (the sums: but for their rounding) -
        // as a frame has them, with the trend on show
        let on_show = self.app.screen == crate::app::Screen::Main
            && self.app.section == crate::app::Section::Trend
            && bind::Binding::body_in_sight(&self.app);
        if on_show {
            self.v.render(&self.app);
        }
        let (kept, right, dt) = self.v.binding.trend_columns();
        if on_show && !kept.is_empty() && dt > 0.0 {
            self.seen.columns += 1;
            let mut fresh = Vec::new();
            opendm858_dmm::core::columns::build(&self.app.meter.memory(), right, dt, kept.len(), &mut fresh);
            let same = |a: &opendm858_dmm::core::columns::Column, b: &opendm858_dmm::core::columns::Column| {
                let sum =
                    (a.sum - b.sum).abs() <= 1e-9 * a.sum.abs().max(b.sum.abs()).max(1e-300) * f64::from(a.n.max(1));
                a.n == b.n
                    && a.first == b.first
                    && a.last == b.last
                    && a.min == b.min
                    && a.max == b.max
                    && sum
                    && a.ol == b.ol
                    && a.gap == b.gap
                    && a.range_set == b.range_set
                    && a.since == b.since
                    && (a.since == 0 || (a.since_min == b.since_min && a.since_max == b.since_max))
            };
            if let Some(i) = (0..kept.len()).find(|&i| !same(&kept[i], &fresh[i])) {
                self.fail(&format!(
                    "column {i} of {} (slot {}, {dt} s): kept {:?}, from the history {:?}",
                    kept.len(),
                    right - kept.len() as i64 + 1 + i as i64,
                    kept[i],
                    fresh[i]
                ));
            }
        }
        if let Some((lo, hi)) = self.v.binding.shown_axis() {
            if !(lo.is_finite() && hi.is_finite() && lo < hi) {
                self.fail(&format!("the axis on show is {lo}..{hi}"));
            }
            if on_show {
                self.seen.narrowest = self.seen.narrowest.min(hi - lo);
                self.seen.widest = self.seen.widest.max(hi - lo);
                // the value axis is fitted, never panned: what is on show is the fitted scale, or - magnified - no
                // more than its span, about the average of the readings on show (its middle with none)
                let fit = self.v.binding.fitted_axis().unwrap_or((lo, hi));
                let (cols, _, _) = self.v.binding.trend_columns();
                let (n, sum) = cols.iter().fold((0u64, 0.0), |(n, s), c| (n + u64::from(c.n), s + c.sum));
                let centre = if self.app.trend.zoom_y > 1.0 && n > 0 {
                    sum / n as f64 - self.app.trend_offset()
                } else {
                    (fit.0 + fit.1) / 2.0
                };
                // (to the rounding of the values themselves: a scale of a few counts on a large value is a few
                // hundred of its last bits wide)
                let span = fit.1 - fit.0;
                let eps = span * 1e-9 + (fit.0.abs() + fit.1.abs() + centre.abs()) * 1e-12;
                if ((lo + hi) / 2.0 - centre).abs() > eps || hi - lo > span + eps {
                    self.fail(&format!(
                        "the axis on show {lo}..{hi}: not about {centre}, or wider than the fitted {}..{}",
                        fit.0, fit.1
                    ));
                }
            }
        }
        let g = self.v.ui.global::<Meter>();
        let bad = |t: &str| t.contains("NaN") || t.contains("inf");
        // the labels drawn with the chart - the scale's, the time's, the strip's - and the cursors' read-out
        let texts: Vec<String> =
            self.v.binding.trend_labels().into_iter().chain([g.get_trend_cursor().to_string()]).collect();
        if let Some(t) = texts.iter().find(|t| bad(t)) {
            self.fail(&format!("a label reads {t:?}"));
        }
    }

    /// The frames so far add up to what a whole frame draws.
    fn whole(&mut self) {
        self.v.render(&self.app);
        let partial = self.v.frame_words().to_vec();
        self.v.redraw_all();
        if partial != self.v.canvas(&self.app).px {
            self.fail("the frames differ from a whole frame");
        }
    }

    fn run(&mut self, steps: usize, minutes: u64) {
        // each rate in turn: hours at the fastest fill the memory, and its oldest readings go
        let rate = [opendm858_dmm::Rate::Fast, opendm858_dmm::Rate::Medium, opendm858_dmm::Rate::Slow]
            [(self.seed % 3) as usize];
        self.note(format!("{rate:?}"));
        self.app.run(Action::RateSet(rate));
        self.history(minutes);
        for step in 0..steps {
            self.step = step;
            match self.rng.below(20) {
                0..=6 => self.one_finger(),
                7..=11 => self.two_fingers(),
                12 => self.double_tap(),
                13..=15 => self.readings(),
                16..=18 => self.act(),
                19 if self.rng.chance(0.1) => {
                    let minutes = self.rng.below(90) + 10;
                    self.history(minutes);
                }
                _ => self.wait(),
            }
            self.check();
            if self.marathon > 0 && step % 200 == 100 {
                self.marathon(self.marathon);
            }
            if step % 50 == 49 {
                self.whole();
            }
        }
    }
}

fn fuzz(seeds: impl IntoIterator<Item = u64>, steps: usize, minutes: u64, marathon: usize) -> Seen {
    let mut v = SlintView::new(true).expect("the Slint UI starts");
    let mut seen = Seen::default();
    for seed in seeds {
        let mut f = Fuzz::new(v, seed, marathon);
        f.run(steps, minutes);
        seen.add(&f.seen);
        v = f.v;
    }
    seen
}

#[test]
fn the_trend_holds_under_random_fingers_and_readings() {
    let seen = fuzz([1, 2, 3], 150, 120, 300);
    eprintln!("fuzz: {seen:?}");
    // and the fingers got to the chart: they looked back, pinched spans and scales, set cursors; the scales on show
    // went from a quiet input's to wide swings'
    assert!(
        seen.columns > 150 && seen.paused > 50 && seen.magnified > 10 && seen.cursors > 0 && seen.spans > 3,
        "{seen:?}"
    );
    assert!(seen.widest > 1000.0 * seen.narrowest, "{seen:?}");
}

#[test]
#[ignore]
fn a_bar_tick_stays_in_the_frames_drawn_in_parts() {
    // the run that found a tick of the bar graph's scale left out of frames drawn in parts - its place a fraction of
    // a pixel, where a part of the screen drawn again ended - as it ran then: seed 109 to its step 950
    let seen = fuzz([109], 950, 8 * 60, 0);
    eprintln!("fuzz: {seen:?}");
}

#[test]
#[ignore]
fn the_trend_holds_under_random_fingers_and_readings_for_long() {
    let steps = std::env::var("OPEN_DM_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let first = std::env::var("OPEN_DM_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(100);
    let hours = std::env::var("OPEN_DM_FUZZ_HOURS").ok().and_then(|s| s.parse().ok()).unwrap_or(8);
    let marathon = std::env::var("OPEN_DM_FUZZ_MARATHON").ok().and_then(|s| s.parse().ok()).unwrap_or(1000);
    let seen = fuzz(first..first + 8, steps, hours * 60, marathon);
    eprintln!("fuzz: {seen:?}");
}
