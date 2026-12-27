// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Fingers to what they mean (docs/ui.md, Fingers). One finger is Slint's pointer, as it always was: its steps go out
//! at once, so a tap, a drag, a slider or a scrolling list never waits. A second finger ends that press without a
//! click ([`Pointer::Cancel`]) and makes the touch a two-finger gesture that never reaches Slint; lifting the fingers
//! never taps, a third is ignored, and once a gesture ends nothing happens until every finger is up (or a second one
//! lands again: a new gesture). One finger that comes down on the trend's grid is the chart's, not Slint's: lifted
//! on the grid before it moved [`DRAG`] across it taps ([`ChartGesture::Tap`]), moved across further it pans the time
//! (a press Slint followed there had it draw the grid's place again at every step of the finger).
//!
//! A gesture whose midpoint starts on the trend's grid acts on the chart; anywhere else it does nothing. Two fingers
//! are a spread across, a spread up and down, and a midpoint, and each of three motions acts on its own once it has
//! passed [`SLOP`], at any moment of the gesture and from where it is then, until a finger lifts: the spread across
//! zooms the time span, the spread up and down magnifies the values, the midpoint moving across pans the time. A
//! pinch across, then up and down, then on a slant, is one gesture. The value axis is fitted to the readings always:
//! the midpoint moving up and down does nothing, and fingers that drift as they pan stay within the slop. The panel's
//! fingers and the remote page's never make one gesture together.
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
    pub(crate) fn contains(&self, (x, y): (f32, f32)) -> bool {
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
    /// The time span: the fingers' spread across `s` now and `s0` when the zoom joined - the span then times `s0 / s`
    /// (apart: shorter); `x` the midpoint's column.
    Zoom { s0: f32, s: f32, x: i32 },
    /// The midpoint, or the one finger, moved `dx` columns across: the time pans.
    Pan { dx: i32 },
    /// One finger lifted on the grid before it moved [`DRAG`] across, at the column `x` it came down on: a tap.
    Tap { x: i32 },
    /// The values: the fingers' spread up and down `s` now and `s0` when the magnification joined - the values
    /// magnified then, times `s / s0` (apart: more).
    Values { s0: f32, s: f32 },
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
/// How far one finger on the grid goes across before it drags (pans) rather than taps, px.
pub(crate) const DRAG: f32 = 6.0;

type P = (f32, f32);

/// What a two-finger gesture does: each motion, once it has passed the slop, from where it was then.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Moves {
    /// the pan: the midpoint's x it goes on from (whole columns emitted, the rest carried)
    pan: Option<f32>,
    /// the span: the spread across it took hold at, and the one last reported
    span: Option<(f32, f32)>,
    /// the values: the spread up and down they took hold at, and the one last reported
    values: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Two {
    a: u32,
    b: u32,
    /// where the fingers were when the gesture began
    start: (P, P),
    /// the grid, when the gesture began on it
    on: Option<Area>,
    moves: Moves,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    /// Slint follows this finger
    One {
        id: u32,
    },
    /// a finger on the trend's grid: the chart's - where it came down, the x the pan goes on from (whole columns
    /// emitted, the rest carried), whether it has dragged, and the grid
    Chart {
        id: u32,
        start: P,
        x: f32,
        dragged: bool,
        area: Area,
    },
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
            State::Idle => match chart.filter(|c| c.contains(p)) {
                Some(area) => State::Chart { id: t.id, start: p, x: p.0, dragged: false, area },
                None => {
                    out.push(Out::Pointer(Pointer::Down, t.x, t.y));
                    State::One { id: t.id }
                }
            },
            State::Chart { id, start, mut x, mut dragged, area } if t.id == id => {
                let col = |x: f32| ((x - area.x as f32) as i32).clamp(0, area.w - 1);
                match t.phase {
                    Phase::Move => {
                        dragged |= (p.0 - start.0).abs() > DRAG;
                        let dx = if dragged { (p.0 - x).trunc() } else { 0.0 };
                        if dx != 0.0 {
                            out.push(Out::Chart(ChartGesture::Pan { dx: dx as i32 }));
                            x += dx;
                        }
                        State::Chart { id, start, x, dragged, area }
                    }
                    // (lifted off the grid it is no tap, as a press of the screen's is no click there)
                    Phase::Up if !dragged && area.contains(p) => {
                        out.push(Out::Chart(ChartGesture::Tap { x: col(start.0) }));
                        State::Idle
                    }
                    Phase::Up | Phase::Cancel => State::Idle,
                    Phase::Down => State::Chart { id, start, x, dragged, area },
                }
            }
            // a second finger: the gesture of two, from where both are (Slint never had the first)
            State::Chart { id, .. } => self.begin(id, t.id, chart, out),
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
        State::Two(Two { a, b, start: (pa, pb), on, moves: Moves::default() })
    }
}

fn mid(a: P, b: P) -> P {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// Two fingers' spreads across and up and down: a scale is taken from [`MIN_SEP`] at least.
fn spread(a: P, b: P) -> (f32, f32) {
    ((a.0 - b.0).abs().max(MIN_SEP), (a.1 - b.1).abs().max(MIN_SEP))
}

impl Two {
    /// The fingers moved: each motion that has passed the slop joins, and reports what it does.
    fn track(&mut self, pa: P, pb: P, out: &mut Vec<Out>) {
        let Some(area) = self.on else { return };
        let (sa, sb) = self.start;
        let ((wide, high), (wide0, high0)) = (spread(pa, pb), spread(sa, sb));
        let (m, m0) = (mid(pa, pb), mid(sa, sb));
        let mv = &mut self.moves;
        // each joins from where it is when it passes the slop, so nothing jumps
        if mv.pan.is_none() && (m.0 - m0.0).abs() > SLOP {
            mv.pan = Some(m.0);
        }
        if mv.span.is_none() && (wide - wide0).abs() > SLOP {
            mv.span = Some((wide, wide));
        }
        if mv.values.is_none() && (high - high0).abs() > SLOP {
            mv.values = Some((high, high));
        }
        let col = |x: f32| ((x - area.x as f32) as i32).clamp(0, area.w - 1);
        // the pan first: the time under the fingers comes with them, then the span zooms about it
        if let Some(x) = &mut mv.pan {
            let dx = (m.0 - *x).trunc();
            if dx != 0.0 {
                out.push(Out::Chart(ChartGesture::Pan { dx: dx as i32 }));
                *x += dx;
            }
        }
        // the span and the values follow their spreads, a pixel's change at a time
        if let Some((s0, last)) = &mut mv.span {
            if (wide - *last).abs() >= 1.0 {
                *last = wide;
                out.push(Out::Chart(ChartGesture::Zoom { s0: *s0, s: wide, x: col(m.0) }));
            }
        }
        if let Some((s0, last)) = &mut mv.values {
            if (high - *last).abs() >= 1.0 {
                *last = high;
                out.push(Out::Chart(ChartGesture::Values { s0: *s0, s: high }));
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
    /// The last zoom of the span: the distances it was taken from and to, and the midpoint's column.
    fn last_zoom(out: &[Out]) -> Option<(f32, f32, i32)> {
        chart(out).iter().rev().find_map(|c| {
            if let ChartGesture::Zoom { s0, s, x } = c {
                Some((*s0, *s, *x))
            } else {
                None
            }
        })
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
        // (the first finger beside the grid: Slint's)
        let mut g = Gestures::default();
        let first = [t(0, Phase::Down, 200, 400), t(0, Phase::Move, 202, 401), t(1, Phase::Down, 600, 400)];
        let mut out = run(&mut g, &first);
        out.extend(moves(&mut g, (202.0, 401.0), (600.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 10));
        out.extend(run(&mut g, &[t(1, Phase::Up, 650, 400), t(0, Phase::Move, 300, 300), t(0, Phase::Up, 300, 300)]));
        assert_eq!(
            pointers(&out),
            [(Pointer::Down, 200, 400), (Pointer::Move, 202, 401), (Pointer::Cancel, 202, 401)],
            "one cancel, and lifting the fingers never taps"
        );
        // and the next single finger is the pointer again
        let out = run(&mut g, &[t(2, Phase::Down, 50, 60), t(2, Phase::Up, 50, 60)]);
        assert_eq!(pointers(&out), [(Pointer::Down, 50, 60), (Pointer::Up, 50, 60)]);
    }

    #[test]
    fn a_pinch_across_zooms_the_span_by_the_fingers_distance() {
        // 100 px apart, spread to 300 at 10 px a frame: it takes hold at 120 px, and the span follows the distance
        // from there, a zoom each frame it changes; the midpoint column in the grid
        let mut g = Gestures::default();
        let mut out = two(&mut g, (550.0, 400.0), (650.0, 400.0));
        out.extend(moves(&mut g, (550.0, 400.0), (650.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 20));
        assert_eq!(chart(&out).first(), Some(&ChartGesture::Start));
        assert_eq!(last_zoom(&out), Some((120.0, 300.0, 300)), "both fingers' moves are one frame");
        assert_eq!(chart(&out).iter().filter(|c| matches!(c, ChartGesture::Zoom { .. })).count(), 18);
        assert_eq!(pan(&out), 0);
        // pinched back in to 50 px
        let out = moves(&mut g, (450.0, 400.0), (750.0, 400.0), (12.5, 0.0), (-12.5, 0.0), 10);
        assert_eq!(last_zoom(&out), Some((120.0, 50.0, 300)));
        assert_eq!(chart(&run(&mut g, &[t(0, Phase::Up, 575, 400)])), [ChartGesture::End]);
    }

    #[test]
    fn a_pinch_up_and_down_magnifies_the_values_and_never_pans_them() {
        // 40 px apart up and down, spread to 120 at 4 px a frame: it joins at 60 px, past the slop
        let mut g = Gestures::default();
        two(&mut g, (600.0, 380.0), (600.0, 420.0));
        let out = moves(&mut g, (600.0, 380.0), (600.0, 420.0), (0.0, -2.0), (0.0, 2.0), 20);
        assert_eq!(last_value(&out), Some((60.0, 120.0)));
        assert!(chart(&out).iter().all(|c| matches!(c, ChartGesture::Values { .. })), "{out:?}");
        // moved down together 40 px: nothing - the values are fitted, never panned
        let out = moves(&mut g, (600.0, 340.0), (600.0, 460.0), (0.0, 4.0), (0.0, 4.0), 10);
        assert!(chart(&out).is_empty(), "{out:?}");
    }

    fn pan(out: &[Out]) -> i32 {
        chart(out).iter().map(|c| if let ChartGesture::Pan { dx } = c { *dx } else { 0 }).sum()
    }

    #[test]
    fn moving_both_fingers_pans_the_time_and_never_the_value() {
        let mut g = Gestures::default();
        two(&mut g, (500.0, 400.0), (600.0, 400.0));
        // across 4 px a step: decided past 16 px, then every whole column after that
        let out = moves(&mut g, (500.0, 400.0), (600.0, 400.0), (4.0, 0.0), (4.0, 0.0), 25);
        let dx = pan(&out);
        assert!((80..=84).contains(&dx), "100 px moved, the slop's worth before it engaged: {dx}");
        // then down 30 px and on across: the time goes on panning, the value axis is left alone
        let mut out = moves(&mut g, (600.0, 400.0), (700.0, 400.0), (0.0, 2.0), (0.0, 2.0), 15);
        out.extend(moves(&mut g, (600.0, 430.0), (700.0, 430.0), (-4.0, 1.0), (-4.0, 1.0), 10));
        assert_eq!(pan(&out), -40);
        assert!(chart(&out).iter().all(|c| matches!(c, ChartGesture::Pan { .. })), "{out:?}");
    }

    #[test]
    fn two_fingers_moved_up_and_down_together_do_nothing() {
        let mut g = Gestures::default();
        two(&mut g, (500.0, 300.0), (600.0, 300.0));
        let out = moves(&mut g, (500.0, 300.0), (600.0, 300.0), (0.0, 5.0), (0.0, 5.0), 30);
        assert!(chart(&out).is_empty(), "{out:?}");
        // and they still can do what they would have: here a pinch across, from where they are
        let out = moves(&mut g, (500.0, 450.0), (600.0, 450.0), (-5.0, 0.0), (5.0, 0.0), 10);
        assert_eq!(last_zoom(&out), Some((120.0, 200.0, 250)), "100 to 200 px: {out:?}");
    }

    #[test]
    fn a_pinch_pans_and_a_pan_pinches_without_lifting_the_fingers() {
        // a pinch first: apart across, 100 to 300 px, the midpoint still - the span and no pan
        let mut g = Gestures::default();
        two(&mut g, (550.0, 400.0), (650.0, 400.0));
        let out = moves(&mut g, (550.0, 400.0), (650.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 20);
        assert_eq!((last_zoom(&out), pan(&out)), (Some((120.0, 300.0, 300)), 0));
        // then both across 100 px, 4 a frame: the pan joins past the slop and follows them, the span holds
        let out = moves(&mut g, (450.0, 400.0), (750.0, 400.0), (4.0, 0.0), (4.0, 0.0), 25);
        assert!((80..=84).contains(&pan(&out)) && last_zoom(&out).is_none(), "{out:?}");
        // and together again, moving back: the span while the time pans, about the midpoint where it is now
        let out = moves(&mut g, (550.0, 400.0), (850.0, 400.0), (8.0, 0.0), (-12.0, 0.0), 10);
        assert_eq!(pan(&out), -20);
        assert_eq!(last_zoom(&out), Some((120.0, 100.0, 380)), "300 to 100 px");
        // a pan first, then a pinch: the span in the same gesture, from the spread it joined at
        let mut g = Gestures::default();
        two(&mut g, (500.0, 400.0), (600.0, 400.0));
        let mut out = moves(&mut g, (500.0, 400.0), (600.0, 400.0), (-5.0, 0.0), (-5.0, 0.0), 10);
        out.extend(moves(&mut g, (450.0, 400.0), (550.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 10));
        // (50 px back, the slop's worth before it engaged)
        assert_eq!((pan(&out), last_zoom(&out)), (-30, Some((120.0, 200.0, 200))), "{out:?}");
    }

    /// Fingers 0 and 1 on a line through `c` at `deg` degrees from across, `d` px apart.
    fn on_line(g: &mut Gestures, c: P, deg: f32, d: f32, phase: Phase) -> Vec<Out> {
        let (s, k) = deg.to_radians().sin_cos();
        let (hx, hy) = (k * d / 2.0, s * d / 2.0);
        let at = |f: f32| (c.0 + f * hx).round() as i32;
        let up = |f: f32| (c.1 + f * hy).round() as i32;
        run(g, &[t(0, phase, at(-1.0), up(-1.0)), t(1, phase, at(1.0), up(1.0))])
    }

    #[test]
    fn a_pinch_across_then_up_and_down_is_one_gesture() {
        // apart across, 100 to 200 px: the span
        let mut g = Gestures::default();
        two(&mut g, (550.0, 400.0), (650.0, 400.0));
        let out = moves(&mut g, (550.0, 400.0), (650.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 10);
        assert_eq!((last_zoom(&out), last_value(&out)), (Some((120.0, 200.0, 300)), None));
        // then, without a lift, apart up and down by 100 px as well: the values join, the span holds
        let out = moves(&mut g, (500.0, 400.0), (700.0, 400.0), (0.0, -5.0), (0.0, 5.0), 10);
        assert_eq!((last_zoom(&out), last_value(&out)), (None, Some((60.0, 100.0))), "{out:?}");
        // and together on a slant: both at once
        let out = moves(&mut g, (500.0, 350.0), (700.0, 450.0), (5.0, 2.5), (-5.0, -2.5), 10);
        assert_eq!((last_zoom(&out), last_value(&out)), (Some((120.0, 100.0, 300)), Some((60.0, 50.0))), "{out:?}");
    }

    /// The last magnification of the values: the spreads up and down it was taken from and to.
    fn last_value(out: &[Out]) -> Option<(f32, f32)> {
        chart(out)
            .iter()
            .rev()
            .find_map(|c| if let ChartGesture::Values { s0, s } = c { Some((*s0, *s)) } else { None })
    }

    #[test]
    fn each_axis_follows_the_fingers_spread_along_it() {
        // spread from 100 to 200 px about the same midpoint, along a line `deg` degrees from across
        let pinch = |deg: f32| {
            let mut g = Gestures::default();
            let mut out = on_line(&mut g, (600.0, 400.0), deg, 100.0, Phase::Down);
            for k in 1..=10 {
                out.extend(on_line(&mut g, (600.0, 400.0), deg, 100.0 + 10.0 * k as f32, Phase::Move));
            }
            out
        };
        // 10 degrees: up and down they stay within 40 px of each other, a scale's least spread - the span alone
        let out = pinch(10.0);
        assert!(
            last_zoom(&out).is_some_and(|(_, s, _)| (s - 197.0).abs() < 1.5) && last_value(&out).is_none(),
            "{out:?}"
        );
        // 80: the values alone
        let out = pinch(80.0);
        assert!(last_zoom(&out).is_none() && last_value(&out).is_some_and(|(_, s)| (s - 197.0).abs() < 1.5), "{out:?}");
        // 45: both, each by the spread along it - 141 px across and up and down
        let out = pinch(45.0);
        assert!(last_zoom(&out).is_some_and(|(_, s, _)| (s - 141.4).abs() < 1.5), "{out:?}");
        assert!(last_value(&out).is_some_and(|(_, s)| (s - 141.4).abs() < 1.5), "{out:?}");
        assert_eq!(pan(&out), 0, "the midpoint still");
    }

    #[test]
    fn a_fast_swipe_of_both_fingers_is_a_pan_not_a_pinch() {
        // 25 px a frame: the first finger's step alone would change their separation by more than the slop
        let mut g = Gestures::default();
        two(&mut g, (550.0, 400.0), (650.0, 400.0));
        let out = moves(&mut g, (550.0, 400.0), (650.0, 400.0), (25.0, 0.0), (25.0, 0.0), 8);
        let dx: i32 = chart(&out).iter().map(|c| if let ChartGesture::Pan { dx } = c { *dx } else { 0 }).sum();
        assert_eq!(dx, 175, "200 px moved, the first frame decided it: {out:?}");
        assert_eq!(last_zoom(&out), None);
        // a frame's moves wait for the rest of it: one finger's alone is nothing yet (they are at 750 and 850 now)
        assert!(g.feed(t(0, Phase::Move, 775, 400), Some(GRID)).is_empty());
        assert!(g.feed(t(1, Phase::Move, 875, 400), Some(GRID)).is_empty());
        assert_eq!(chart(&g.flush()), [ChartGesture::Pan { dx: 25 }]);
        // and a lift judges the frame before it ends the gesture (the half column carried)
        g.feed(t(0, Phase::Move, 787, 400), Some(GRID));
        g.feed(t(1, Phase::Move, 888, 400), Some(GRID));
        let out = g.feed(t(0, Phase::Up, 787, 400), Some(GRID));
        assert_eq!(chart(&out), [ChartGesture::Pan { dx: 12 }, ChartGesture::End]);
    }

    #[test]
    fn fingers_that_drift_apart_a_little_as_they_pan_leave_the_span_alone() {
        // across together, their distance wandering up to 12 px either way: a pan and no zoom
        let mut g = Gestures::default();
        two(&mut g, (500.0, 400.0), (600.0, 400.0));
        let mut out = Vec::new();
        for k in 1..=30 {
            let w = [0, 6, 12, 6, 0, -6, -12, -6][k % 8];
            out.extend(run(
                &mut g,
                &[
                    t(0, Phase::Move, 500 + 4 * k as i32 - w / 2, 400),
                    t(1, Phase::Move, 600 + 4 * k as i32 + w / 2, 400),
                ],
            ));
        }
        assert!(pan(&out) > 90 && last_zoom(&out).is_none(), "{out:?}");
        // then apart past the slop: the span follows, from the spread it joined at
        let out = moves(&mut g, (620.0, 400.0), (720.0, 400.0), (-3.0, 0.0), (3.0, 0.0), 10);
        assert_eq!(last_zoom(&out), Some((118.0, 160.0, 370)));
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
        // (beside the grid: Slint's presses, one each)
        let mut g = Gestures::default();
        let out = run(&mut g, &[t(0, Phase::Down, 150, 400), t(REMOTE, Phase::Down, 250, 400)]);
        assert_eq!(pointers(&out), [(Pointer::Down, 150, 400), (Pointer::Down, 250, 400)]);
        assert!(chart(&out).is_empty());
        // each source pinches on its own: the page's two fingers, on the grid
        let out = run(&mut g, &[t(REMOTE + 1, Phase::Down, 450, 400)]);
        assert_eq!(pointers(&out), [(Pointer::Cancel, 250, 400)]);
        assert_eq!(chart(&out), [ChartGesture::Start]);
    }

    #[test]
    fn one_finger_on_the_grid_taps_or_pans_and_slint_never_sees_it() {
        let mut g = Gestures::default();
        // down and up within the drag's 6 px: a tap at the column it came down on
        let out = run(&mut g, &[t(0, Phase::Down, 420, 400), t(0, Phase::Move, 424, 402), t(0, Phase::Up, 424, 402)]);
        assert_eq!((pointers(&out), chart(&out)), (vec![], vec![ChartGesture::Tap { x: 120 }]));
        // across 30 px, 4 at a time: past the 6 px it pans, from where it came down
        let mut out = run(&mut g, &[t(0, Phase::Down, 420, 400)]);
        for k in 1..=8 {
            out.extend(run(&mut g, &[t(0, Phase::Move, 420 + 4 * k, 400)]));
        }
        out.extend(run(&mut g, &[t(0, Phase::Up, 452, 400)]));
        assert_eq!(pointers(&out), [], "Slint sees none of it");
        assert_eq!(pan(&out), 32);
        assert!(chart(&out).iter().all(|c| matches!(c, ChartGesture::Pan { .. })), "and no tap: {out:?}");
        // a cancel: nothing; nor a finger that went up off the grid and lifted there
        let out = run(&mut g, &[t(0, Phase::Down, 420, 400), t(0, Phase::Cancel, 420, 400)]);
        assert!(out.is_empty());
        let out = run(&mut g, &[t(0, Phase::Down, 420, 320), t(0, Phase::Move, 421, 250), t(0, Phase::Up, 421, 250)]);
        assert!(out.is_empty(), "{out:?}");
        // beside the grid: Slint's
        let out = run(&mut g, &[t(0, Phase::Down, 100, 400), t(0, Phase::Up, 100, 400)]);
        assert_eq!(pointers(&out), [(Pointer::Down, 100, 400), (Pointer::Up, 100, 400)]);
    }

    #[test]
    fn a_second_finger_makes_a_finger_on_the_grid_a_gesture_of_two() {
        let mut g = Gestures::default();
        let mut out = run(&mut g, &[t(0, Phase::Down, 500, 400), t(0, Phase::Move, 520, 400)]);
        assert_eq!(pan(&out), 20, "it dragged first");
        out = run(&mut g, &[t(1, Phase::Down, 620, 400)]);
        assert_eq!((pointers(&out), chart(&out)), (vec![], vec![ChartGesture::Start]), "no cancel: Slint never had it");
        let out = moves(&mut g, (520.0, 400.0), (620.0, 400.0), (-5.0, 0.0), (5.0, 0.0), 10);
        assert_eq!(last_zoom(&out), Some((120.0, 200.0, 270)), "a pinch from there");
        let out = run(&mut g, &[t(0, Phase::Up, 470, 400), t(1, Phase::Up, 670, 400)]);
        assert_eq!(chart(&out), [ChartGesture::End], "and no tap at the end");
    }

    #[test]
    fn the_span_follows_the_distance_at_any_spread() {
        // from 100 px apart to 100 x ratio in ten frames: the last zoom is to the distance they end at, from the one
        // where it took hold (past the slop, within a frame's spread of it)
        for ratio in [1.3f32, 1.45, 2.0, 2.8, 4.0, 7.0] {
            let mut g = Gestures::default();
            two(&mut g, (500.0, 400.0), (600.0, 400.0));
            let half = 50.0 * (ratio - 1.0);
            let out = moves(&mut g, (500.0, 400.0), (600.0, 400.0), (-half / 10.0, 0.0), (half / 10.0, 0.0), 10);
            let (s0, s, _) = last_zoom(&out).expect("a zoom");
            assert!((s - 100.0 * ratio).abs() <= 1.0, "ratio {ratio}: {s}");
            assert!(s0 > 116.0 && s0 <= 117.0 + half / 5.0, "ratio {ratio}: took hold at {s0}");
        }
    }
}
