// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fingers to what they mean (docs/ui.md, Fingers). One finger is Slint's pointer, as it always was: its steps go out
//! at once, so a tap, a drag, a slider or a scrolling list never waits. A second finger ends that press without a
//! click ([`Pointer::Cancel`]) and makes the touch a two-finger gesture that never reaches Slint; lifting the fingers
//! never taps, a third is ignored, and once a gesture ends nothing happens until every finger is up (or a second one
//! lands again: a new gesture).
//!
//! A gesture whose midpoint starts on the trend's grid acts on the chart; anywhere else it does nothing. The first of
//! four motions to pass [`SLOP`] decides what it is, for the whole gesture: the fingers' horizontal separation steps
//! the time span (each factor [`STEP`]), their vertical separation zooms the value axis, and the midpoint moving pans -
//! the time across, the value up and down. The panel's fingers and the remote page's never make one gesture together.
//!
//! A gesture's moves are judged a frame at a time ([`Gestures::flush`], after each batch of steps, or before the next
//! finger lands or lifts): a frame moves both fingers one after the other, and one finger's step alone would look
//! like a pinch.

use super::touch::{Phase, Touch, REMOTE};

/// What Slint's pointer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pointer {
    Down,
    Move,
    Up,
    /// The press ends without a click.
    Cancel,
}

/// A rectangle on the panel, in panel pixels: the trend's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x as f32 && x < (self.x + self.w) as f32 && y >= self.y as f32 && y < (self.y + self.h) as f32
    }
}

/// What two fingers on the trend's grid do, in the grid's own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ChartGesture {
    /// Two fingers began a gesture on the grid.
    Start,
    /// It ended (a finger lifted).
    End,
    /// The time span: `steps` > 0 a shorter span (the fingers apart), < 0 a longer one; `x` the midpoint's column.
    Span { steps: i32, x: i32 },
    /// The midpoint moved `dx` columns across: the time pans, as a one-finger drag does.
    Pan { dx: i32 },
    /// The value axis: the midpoint's row `m` and the fingers' vertical separation `s`, now and when it began (`m0`,
    /// `s0`). The value under `m0` stays under the fingers; `s` == `s0` is a pan.
    Value { m0: f32, s0: f32, m: f32, s: f32 },
}

/// What a finger step comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Out {
    Pointer(Pointer, i32, i32),
    Chart(ChartGesture),
}

/// How far a motion goes before it decides the gesture, px: past the jitter of two fingers set down.
pub(crate) const SLOP: f32 = 16.0;
/// The least separation a scale is taken from, px: two fingers close together make no wild ratios.
const MIN_SEP: f32 = 40.0;
/// The separation factor of one span step.
pub(crate) const STEP: f32 = 1.4;

type P = (f32, f32);

/// What a two-finger gesture turned out to be.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    /// nothing has passed the slop yet
    Open,
    /// the horizontal separation steps the span; `base` the separation of the last step
    Span { base: f32 },
    /// the vertical separation zooms the value axis, from the midpoint row and separation when it began
    Zoom { m0: f32, s0: f32 },
    /// the midpoint pans: across from `x` (whole columns emitted, the rest carried), up and down from `y` once that
    /// passed the slop (`v`)
    Move { x: f32, y: f32, v: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Two {
    a: u32,
    b: u32,
    /// where the fingers were when the gesture began
    start: (P, P),
    /// the grid, when the gesture began on it
    on: Option<Area>,
    mode: Mode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    /// Slint follows this finger
    One { id: u32 },
    Two(Two),
    /// fingers still down after a gesture, or more than two: nothing until all are up or a gesture begins again
    Rest,
}

/// One source's fingers: the panel's, or the remote page's.
#[derive(Debug, Default)]
struct Group {
    down: Vec<(u32, P)>,
    state: State,
    /// a gesture's fingers moved since it was last judged
    moved: bool,
}

impl Group {
    fn at(&self, id: u32) -> P {
        self.down.iter().find(|(i, _)| *i == id).map_or((0.0, 0.0), |&(_, p)| p)
    }

    fn feed(&mut self, t: Touch, chart: Option<Area>, out: &mut Vec<Out>) {
        let p = (t.x as f32, t.y as f32);
        let known = self.down.iter().any(|(i, _)| *i == t.id);
        match t.phase {
            Phase::Down if known => return,
            Phase::Down => self.down.push((t.id, p)),
            _ if !known => return,
            Phase::Move => {
                if let Some(f) = self.down.iter_mut().find(|(i, _)| *i == t.id) {
                    f.1 = p;
                }
            }
            Phase::Up | Phase::Cancel => {}
        }
        // a gesture's moves wait for the rest of their frame
        if t.phase == Phase::Move && matches!(self.state, State::Two(_)) {
            self.moved = true;
            return;
        }
        self.flush(out);
        let lifted = matches!(t.phase, Phase::Up | Phase::Cancel);
        self.state = match self.state {
            State::Idle => {
                out.push(Out::Pointer(Pointer::Down, t.x, t.y));
                State::One { id: t.id }
            }
            State::One { id } if t.id == id => match t.phase {
                Phase::Move => {
                    out.push(Out::Pointer(Pointer::Move, t.x, t.y));
                    State::One { id }
                }
                Phase::Up => {
                    out.push(Out::Pointer(Pointer::Up, t.x, t.y));
                    State::Idle
                }
                Phase::Cancel => {
                    out.push(Out::Pointer(Pointer::Cancel, t.x, t.y));
                    State::Idle
                }
                Phase::Down => State::One { id },
            },
            State::One { id } => {
                // a second finger: the press ends without a click, and the touch is a gesture now
                let (x, y) = self.at(id);
                out.push(Out::Pointer(Pointer::Cancel, x as i32, y as i32));
                self.begin(id, t.id, chart, out)
            }
            State::Two(g) if lifted && (t.id == g.a || t.id == g.b) => {
                if g.on.is_some() {
                    out.push(Out::Chart(ChartGesture::End));
                }
                State::Rest
            }
            State::Two(g) => State::Two(g),
            State::Rest if t.phase == Phase::Down && self.down.len() == 2 => {
                let (a, b) = (self.down[0].0, self.down[1].0);
                self.begin(a, b, chart, out)
            }
            State::Rest => State::Rest,
        };
        if lifted {
            self.down.retain(|(i, _)| *i != t.id);
        }
        if self.down.is_empty() {
            self.state = State::Idle;
        }
    }

    /// Judges a gesture's moves since the last time: what the fingers' places come to now.
    fn flush(&mut self, out: &mut Vec<Out>) {
        if !std::mem::take(&mut self.moved) {
            return;
        }
        if let State::Two(mut g) = self.state {
            g.track(self.at(g.a), self.at(g.b), out);
            self.state = State::Two(g);
        }
    }

    /// Two fingers begin a gesture: on the grid if their midpoint is on it.
    fn begin(&self, a: u32, b: u32, chart: Option<Area>, out: &mut Vec<Out>) -> State {
        let (pa, pb) = (self.at(a), self.at(b));
        let on = chart.filter(|c| c.contains(mid(pa, pb)));
        if on.is_some() {
            out.push(Out::Chart(ChartGesture::Start));
        }
        State::Two(Two { a, b, start: (pa, pb), on, mode: Mode::Open })
    }
}

fn mid(a: P, b: P) -> P {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

impl Two {
    /// The fingers moved: decides the gesture once a motion passes the slop, then reports what it does.
    fn track(&mut self, pa: P, pb: P, out: &mut Vec<Out>) {
        let Some(area) = self.on else { return };
        let (sx, sy) = ((pa.0 - pb.0).abs(), (pa.1 - pb.1).abs());
        let m = mid(pa, pb);
        if self.mode == Mode::Open {
            let (sa, sb) = self.start;
            let (sx0, sy0, m0) = ((sa.0 - sb.0).abs(), (sa.1 - sb.1).abs(), mid(sa, sb));
            let motions = [(sx - sx0).abs(), (sy - sy0).abs(), (m.0 - m0.0).abs(), (m.1 - m0.1).abs()];
            let (k, &d) = motions.iter().enumerate().fold((0, &0.0), |b, (i, d)| if *d > *b.1 { (i, d) } else { b });
            if d <= SLOP {
                return;
            }
            self.mode = match k {
                0 => Mode::Span { base: sx0.max(MIN_SEP) },
                1 => Mode::Zoom { m0: m.1, s0: sy.max(MIN_SEP) },
                _ => Mode::Move { x: m.0, y: m.1, v: k == 3 },
            };
        }
        let col = |x: f32| ((x - area.x as f32) as i32).clamp(0, area.w - 1);
        let row = |y: f32| y - area.y as f32;
        match &mut self.mode {
            Mode::Open => {}
            Mode::Span { base } => {
                let mut steps = 0;
                while sx >= *base * STEP {
                    *base *= STEP;
                    steps += 1;
                }
                while sx.max(MIN_SEP) <= *base / STEP {
                    *base /= STEP;
                    steps -= 1;
                }
                if steps != 0 {
                    out.push(Out::Chart(ChartGesture::Span { steps, x: col(m.0) }));
                }
            }
            Mode::Zoom { m0, s0 } => {
                out.push(Out::Chart(ChartGesture::Value { m0: row(*m0), s0: *s0, m: row(m.1), s: sy.max(MIN_SEP) }));
            }
            Mode::Move { x, y, v } => {
                let dx = (m.0 - *x).trunc();
                if dx != 0.0 {
                    out.push(Out::Chart(ChartGesture::Pan { dx: dx as i32 }));
                    *x += dx;
                }
                if !*v && (m.1 - *y).abs() > SLOP {
                    // the value joins the pan from here, so the axis does not jump
                    (*v, *y) = (true, m.1);
                }
                if *v {
                    out.push(Out::Chart(ChartGesture::Value { m0: row(*y), s0: MIN_SEP, m: row(m.1), s: MIN_SEP }));
                }
            }
        }
    }
}

/// Every source's fingers, turned into pointer steps for Slint and gestures for the chart.
#[derive(Debug, Default)]
pub(crate) struct Gestures {
    /// the panel's fingers, and the remote page's ([`REMOTE`] and up)
    groups: [Group; 2],
}

impl Gestures {
    /// One finger step: what it comes to, given where the trend's grid takes gestures now (`None`: nowhere - another
    /// screen, something open over it, the histogram). A gesture's moves come out at the next [`Self::flush`].
    pub(crate) fn feed(&mut self, t: Touch, chart: Option<Area>) -> Vec<Out> {
        let mut out = Vec::new();
        self.groups[usize::from(t.id >= REMOTE)].feed(t, chart, &mut out);
        out
    }

    /// The end of a batch of steps (a frame or more): what the gestures' moves in it come to.
    pub(crate) fn flush(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        for g in &mut self.groups {
            g.flush(&mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Area = Area { x: 300, y: 300, w: 600, h: 200 };

    fn t(id: u32, phase: Phase, x: i32, y: i32) -> Touch {
        Touch::new(id, phase, x, y)
    }

    /// Feeds steps (all on the grid's screen) and returns everything they came to.
    fn run(g: &mut Gestures, steps: &[Touch]) -> Vec<Out> {
        let mut out: Vec<Out> = steps.iter().flat_map(|&s| g.feed(s, Some(GRID))).collect();
        out.extend(g.flush());
        out
    }

    fn chart(out: &[Out]) -> Vec<ChartGesture> {
        out.iter().filter_map(|o| if let Out::Chart(c) = o { Some(*c) } else { None }).collect()
    }

    /// The span steps a gesture's outputs add up to.
    fn span_steps(out: &[Out]) -> i32 {
        chart(out).iter().map(|c| if let ChartGesture::Span { steps, .. } = c { *steps } else { 0 }).sum()
    }

    fn pointers(out: &[Out]) -> Vec<(Pointer, i32, i32)> {
        out.iter().filter_map(|o| if let Out::Pointer(p, x, y) = o { Some((*p, *x, *y)) } else { None }).collect()
    }

    /// Two fingers at `a` and `b` (panel ids 0 and 1), moved together `n` times by the given steps.
    fn two(g: &mut Gestures, a: P, b: P) -> Vec<Out> {
        run(g, &[t(0, Phase::Down, a.0 as i32, a.1 as i32), t(1, Phase::Down, b.0 as i32, b.1 as i32)])
    }

    /// Fingers 0 and 1 from `a` and `b` moved `n` frames by `da` and `db` a frame.
    fn moves(g: &mut Gestures, a: P, b: P, da: P, db: P, n: i32) -> Vec<Out> {
        let mut out = Vec::new();
        for k in 1..=n {
            let k = k as f32;
            let pa = t(0, Phase::Move, (a.0 + da.0 * k) as i32, (a.1 + da.1 * k) as i32);
            let pb = t(1, Phase::Move, (b.0 + db.0 * k) as i32, (b.1 + db.1 * k) as i32);
            out.extend(run(g, &[pa, pb]));
        }
        out
    }

    #[test]
    fn one_finger_is_the_pointer_at_once() {
        let mut g = Gestures::default();
        let out = run(&mut g, &[t(0, Phase::Down, 10, 20), t(0, Phase::Move, 15, 22), t(0, Phase::Up, 15, 22)]);
        assert_eq!(pointers(&out), [(Pointer::Down, 10, 20), (Pointer::Move, 15, 22), (Pointer::Up, 15, 22)]);
        assert!(chart(&out).is_empty());
        let out = run(&mut g, &[t(3, Phase::Down, 5, 5), t(3, Phase::Cancel, 5, 5)]);
        assert_eq!(pointers(&out), [(Pointer::Down, 5, 5), (Pointer::Cancel, 5, 5)], "a lost finger cancels");
    }

    #[test]
    fn a_second_finger_cancels_the_press_and_nothing_more_reaches_slint() {
        let mut g = Gestures::default();
        let first = [t(0, Phase::Down, 400, 400), t(0, Phase::Move, 402, 401), t(1, Phase::Down, 600, 400)];
        let mut out = run(&mut g, &first);
        out.extend(moves(&mut g, (402.0, 401.0), (600.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 10));
        out.extend(run(&mut g, &[t(1, Phase::Up, 650, 400), t(0, Phase::Move, 300, 300), t(0, Phase::Up, 300, 300)]));
        assert_eq!(
            pointers(&out),
            [(Pointer::Down, 400, 400), (Pointer::Move, 402, 401), (Pointer::Cancel, 402, 401)],
            "one cancel, and lifting the fingers never taps"
        );
        // and the next single finger is the pointer again
        let out = run(&mut g, &[t(2, Phase::Down, 50, 60), t(2, Phase::Up, 50, 60)]);
        assert_eq!(pointers(&out), [(Pointer::Down, 50, 60), (Pointer::Up, 50, 60)]);
    }

    #[test]
    fn a_horizontal_pinch_steps_the_span_by_factors_of_its_step() {
        // 100 px apart, spread to 300: log1.4(3) = 3.26, three shorter spans; the midpoint column in the grid
        let mut g = Gestures::default();
        let mut out = two(&mut g, (550.0, 400.0), (650.0, 400.0));
        out.extend(moves(&mut g, (550.0, 400.0), (650.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 20));
        assert_eq!(span_steps(&out), 3);
        // the midpoint column: both fingers' moves are one frame
        assert!(chart(&out).iter().all(|c| !matches!(c, ChartGesture::Span { x, .. } if *x != 300)), "{out:?}");
        assert_eq!(chart(&out).first(), Some(&ChartGesture::Start));
        // pinched back in to 50 px: log1.4(50/300) = -5.3, five longer spans on the way
        let out = moves(&mut g, (450.0, 400.0), (750.0, 400.0), (12.5, 0.0), (-12.5, 0.0), 10);
        assert_eq!(span_steps(&out), -5);
        assert_eq!(chart(&run(&mut g, &[t(0, Phase::Up, 575, 400)])), [ChartGesture::End]);
    }

    #[test]
    fn a_vertical_pinch_zooms_the_value_from_where_it_engaged() {
        let mut g = Gestures::default();
        two(&mut g, (600.0, 380.0), (600.0, 420.0));
        let out = moves(&mut g, (600.0, 380.0), (600.0, 420.0), (0.0, -2.0), (0.0, 2.0), 20);
        let values: Vec<_> = chart(&out).into_iter().filter(|c| matches!(c, ChartGesture::Value { .. })).collect();
        let ChartGesture::Value { m0, s0, .. } = values[0] else { unreachable!() };
        assert!(values.iter().all(|v| matches!(v, ChartGesture::Value { m0: a, s0: b, .. } if *a == m0 && *b == s0)));
        // the midpoint stays at row 100 (400 on screen), the fingers end 120 px apart
        assert_eq!(m0, 100.0);
        assert_eq!(values.last(), Some(&ChartGesture::Value { m0, s0, m: 100.0, s: 120.0 }));
        assert!(chart(&out).iter().all(|c| !matches!(c, ChartGesture::Span { .. } | ChartGesture::Pan { .. })));
    }

    #[test]
    fn moving_both_fingers_pans_the_time_and_then_the_value() {
        let mut g = Gestures::default();
        two(&mut g, (500.0, 400.0), (600.0, 400.0));
        // across 4 px a step: decided past 16 px, then every whole column after that
        let out = moves(&mut g, (500.0, 400.0), (600.0, 400.0), (4.0, 0.0), (4.0, 0.0), 25);
        let dx: i32 = chart(&out).iter().map(|c| if let ChartGesture::Pan { dx } = c { *dx } else { 0 }).sum();
        assert!((80..=84).contains(&dx), "100 px moved, the slop's worth before it engaged: {dx}");
        assert!(chart(&out).iter().all(|c| !matches!(c, ChartGesture::Value { .. })), "no value pan yet");
        // then down 30 px: the value joins past the slop, as a pan (s == s0)
        let out = moves(&mut g, (600.0, 400.0), (700.0, 400.0), (0.0, 2.0), (0.0, 2.0), 15);
        let v: Vec<_> = chart(&out).into_iter().filter(|c| matches!(c, ChartGesture::Value { .. })).collect();
        assert!(!v.is_empty() && v.iter().all(|c| matches!(c, ChartGesture::Value { s0, s, .. } if s0 == s)));
    }

    #[test]
    fn a_fast_swipe_of_both_fingers_is_a_pan_not_a_pinch() {
        // 25 px a frame: the first finger's step alone would change their separation by more than the slop
        let mut g = Gestures::default();
        two(&mut g, (550.0, 400.0), (650.0, 400.0));
        let out = moves(&mut g, (550.0, 400.0), (650.0, 400.0), (25.0, 0.0), (25.0, 0.0), 8);
        let dx: i32 = chart(&out).iter().map(|c| if let ChartGesture::Pan { dx } = c { *dx } else { 0 }).sum();
        assert_eq!(dx, 175, "200 px moved, the first frame decided it: {out:?}");
        assert_eq!(span_steps(&out), 0);
        // a frame's moves wait for the rest of it: alone, nothing yet (the fingers are at 750 and 850 now)
        assert!(g.feed(t(0, Phase::Move, 775, 400), Some(GRID)).is_empty());
        assert_eq!(chart(&g.flush()), [ChartGesture::Pan { dx: 12 }]);
        // and a lift judges the frame before it ends the gesture (the half column carried)
        g.feed(t(1, Phase::Move, 875, 400), Some(GRID));
        let out = g.feed(t(0, Phase::Up, 775, 400), Some(GRID));
        assert_eq!(chart(&out), [ChartGesture::Pan { dx: 13 }, ChartGesture::End]);
    }

    #[test]
    fn a_gesture_beside_the_grid_or_with_no_grid_does_nothing() {
        let mut g = Gestures::default();
        let mut out: Vec<Out> = [t(0, Phase::Down, 100, 100), t(1, Phase::Down, 200, 100)]
            .into_iter()
            .flat_map(|s| g.feed(s, Some(GRID)))
            .collect();
        for k in 1..20 {
            out.extend(g.feed(t(1, Phase::Move, 200 + 10 * k, 100), Some(GRID)));
        }
        assert!(chart(&out).is_empty(), "{out:?}");
        let mut g = Gestures::default();
        let out: Vec<Out> = [t(0, Phase::Down, 550, 400), t(1, Phase::Down, 650, 400), t(1, Phase::Move, 800, 400)]
            .into_iter()
            .flat_map(|s| g.feed(s, None))
            .collect();
        assert!(chart(&out).is_empty());
        assert_eq!(pointers(&out), [(Pointer::Down, 550, 400), (Pointer::Cancel, 550, 400)]);
    }

    #[test]
    fn a_third_finger_is_ignored_and_a_finger_landing_again_starts_a_new_gesture() {
        let mut g = Gestures::default();
        two(&mut g, (550.0, 400.0), (650.0, 400.0));
        let out = run(&mut g, &[t(2, Phase::Down, 700, 450), t(2, Phase::Move, 900, 450), t(2, Phase::Up, 900, 450)]);
        assert!(out.is_empty(), "{out:?}");
        // one lifts: the gesture ends; the other stays; a new second finger begins another
        assert_eq!(chart(&run(&mut g, &[t(1, Phase::Up, 650, 400)])), [ChartGesture::End]);
        assert!(run(&mut g, &[t(0, Phase::Move, 560, 400)]).is_empty());
        assert_eq!(chart(&run(&mut g, &[t(4, Phase::Down, 700, 400)])), [ChartGesture::Start]);
    }

    #[test]
    fn the_panel_and_the_remote_page_never_make_one_gesture() {
        let mut g = Gestures::default();
        let out = run(&mut g, &[t(0, Phase::Down, 550, 400), t(REMOTE, Phase::Down, 650, 400)]);
        assert_eq!(pointers(&out), [(Pointer::Down, 550, 400), (Pointer::Down, 650, 400)]);
        assert!(chart(&out).is_empty());
        // each source pinches on its own
        let out = run(&mut g, &[t(REMOTE + 1, Phase::Down, 750, 400)]);
        assert_eq!(pointers(&out), [(Pointer::Cancel, 650, 400)]);
        assert_eq!(chart(&out), [ChartGesture::Start]);
    }

    #[test]
    fn steps_follow_the_separation_ratio() {
        // floor(log1.4(ratio)) steps for a spread from 100 px, at any of these ratios
        for ratio in [1.3f32, 1.45, 2.0, 2.8, 4.0, 7.0] {
            let mut g = Gestures::default();
            two(&mut g, (500.0, 400.0), (600.0, 400.0));
            let half = 50.0 * (ratio - 1.0);
            let out = moves(&mut g, (500.0, 400.0), (600.0, 400.0), (-half / 10.0, 0.0), (half / 10.0, 0.0), 10);
            assert_eq!(span_steps(&out), ratio.log(STEP).floor() as i32, "ratio {ratio}");
        }
    }
}
