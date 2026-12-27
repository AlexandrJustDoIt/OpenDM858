// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The curtain's sheet on its way: between shut and open it follows the finger on its handle, and let go it goes on
//! to the end it is nearer to, or the one it was flicked at.
//!
//! The overlay stack says whether the curtain is open (`Overlay::Curtain`): its tiles work, the screen under it does
//! not. This says how much of the sheet shows meanwhile. On the meter it moves; in a script or a test it is open or
//! shut in one step unless asked to move (`App::animate`), so a picture taken after a tap is the settled screen.

use std::time::{Duration, Instant};

use super::{App, Pane, Screen};

/// The sheet's height, open: from the screen's top to the function keys (ui/curtain.slint).
pub const SHEET: i32 = 528;
/// A finger that moved no further than this tapped the handle.
const SLOP: i32 = 5;
/// Let go faster than this, in px/s, the sheet goes where it was going; slower, to the end it is nearer to.
const FLICK: f32 = 400.0;
/// A finger that has stood this long before it lifts is not flicking, whatever its last step was.
const STOOD: Duration = Duration::from_millis(100);
/// The finger's speed as it lifts is its way over this long before, in no less time than the second: its steps come
/// as the loop gets round to them, several at one instant when a frame took long, and two of them alone say nothing
/// of how fast it went.
const TRAIL: (Duration, Duration) = (Duration::from_millis(80), Duration::from_millis(20));
/// How it closes on its end by itself: what is left of the way falls to 1/e in this time (a third of a second
/// from one end to the other).
const SETTLE: Duration = Duration::from_millis(45);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Motion {
    /// at its end: open or shut, as the overlays have it
    Rest,
    /// under a finger, with this much of it shown
    Held(f32),
    /// let go with this much shown, then: on its way to its end
    Going { from: f32, since: Instant },
}

/// The finger on the handle: where it came down and how much showed then; whether it has moved (else it is a tap);
/// and where it was when, over the last [`TRAIL`] of its way (the newest last).
#[derive(Clone, Debug)]
struct Pull {
    y0: i32,
    h0: f32,
    moved: bool,
    trail: std::collections::VecDeque<(i32, Instant)>,
}

impl Pull {
    /// How fast the finger goes as it lifts at `now`, in px/s, down positive: nothing once it has stood.
    fn speed(&self, now: Instant) -> f32 {
        let (Some(&(y0, t0)), Some(&(y1, t1))) = (self.trail.front(), self.trail.back()) else { return 0.0 };
        if now.duration_since(t1) >= STOOD {
            return 0.0;
        }
        (y1 - y0) as f32 / t1.duration_since(t0).max(TRAIL.1).as_secs_f32()
    }
}

#[derive(Debug)]
pub struct Sheet {
    motion: Motion,
    pull: Option<Pull>,
    /// the pane it showed last: what it still shows on its way up
    pane: Option<Pane>,
}

impl Sheet {
    pub(super) fn new() -> Self {
        Self { motion: Motion::Rest, pull: None, pane: None }
    }
}

/// Where a sheet let go at `from` is after `t` on its way to `to`: there, once less than half a pixel is left.
fn going(from: f32, to: f32, t: Duration) -> f32 {
    let left = (from - to) * (-t.as_secs_f32() / SETTLE.as_secs_f32()).exp();
    if left.abs() < 0.5 {
        to
    } else {
        to + left
    }
}

impl App {
    /// The end the sheet belongs at, as the overlays have it.
    fn sheet_end(&self) -> f32 {
        if self.curtain().is_some() {
            SHEET as f32
        } else {
            0.0
        }
    }

    /// How much of the sheet shows now, in pixels from the screen's top: 0 shut, [`SHEET`] open.
    pub fn curtain_reveal(&self) -> i32 {
        let end = self.sheet_end();
        match self.sheet.motion {
            Motion::Rest => end as i32,
            Motion::Held(h) => h.round() as i32,
            Motion::Going { from, since } => going(from, end, self.clock.now().duration_since(since)).round() as i32,
        }
    }

    /// The sheet is on its way by itself: the screen draws it at every chance until it is there.
    pub fn curtain_moving(&self) -> bool {
        matches!(self.sheet.motion, Motion::Going { .. })
    }

    /// A finger has the sheet by a handle.
    pub fn curtain_held(&self) -> bool {
        self.sheet.pull.is_some()
    }

    /// What the sheet shows while any of it is in sight: the open curtain's pane (`None`: its messages), and on its
    /// way up what it had. `None`: nothing of it shows.
    pub fn curtain_shown(&self) -> Option<Option<Pane>> {
        match self.curtain() {
            Some(pane) => Some(pane),
            None if self.curtain_reveal() > 0 => Some(self.sheet.pane),
            None => None,
        }
    }

    /// A finger came down on the handle, at `y` of the screen. A sheet caught on its way stops under it.
    pub(super) fn pull_start(&mut self, y: i32) {
        let h = self.curtain_reveal() as f32;
        if self.curtain_moving() {
            self.sheet.motion = Motion::Held(h);
        }
        self.sheet.pull = Some(Pull { y0: y, h0: h, moved: false, trail: [(y, self.clock.now())].into() });
    }

    /// The finger on the handle is at `y` now: once it has moved, the sheet's edge goes with it.
    pub(super) fn pull_to(&mut self, y: i32) {
        let now = self.clock.now();
        let Some(p) = self.sheet.pull.as_mut() else { return };
        if (y - p.y0).abs() > SLOP {
            p.moved = true;
        }
        p.trail.push_back((y, now));
        while p.trail.len() > 1 && p.trail.front().is_some_and(|(_, t)| now.duration_since(*t) > TRAIL.0) {
            p.trail.pop_front();
        }
        if p.moved {
            self.sheet.motion = Motion::Held((p.h0 + (y - p.y0) as f32).clamp(0.0, SHEET as f32));
        }
    }

    /// The finger left the handle. One that did not move tapped it: the curtain opens, or closes. One that moved
    /// let the sheet go: flicked, it goes on that way; else to the end it is nearer to. A finger that was lost
    /// (`lifted` false) neither taps nor flicks.
    pub(super) fn pull_end(&mut self, lifted: bool) {
        let Some(p) = self.sheet.pull.take() else { return };
        let now = self.clock.now();
        let open = self.curtain().is_some();
        let h = match self.sheet.motion {
            Motion::Held(h) => h,
            _ => self.sheet_end(),
        };
        let speed = if lifted { p.speed(now) } else { 0.0 };
        let to_open = if !p.moved && !matches!(self.sheet.motion, Motion::Held(_)) {
            open != lifted
        } else if speed > FLICK {
            true
        } else if speed < -FLICK {
            false
        } else {
            h >= SHEET as f32 / 2.0
        };
        if to_open && !open {
            self.open_curtain();
            self.screen = Screen::Main;
        } else if !to_open && open {
            self.close_curtain();
        }
        self.sheet.motion = if self.animate { Motion::Going { from: h, since: now } } else { Motion::Rest };
    }

    /// The sheet's own time (`measure`, every frame). Opened or closed by anything but a finger letting it go - a
    /// tap, a tile, a key, its minute alone - it goes there from the other end; and it comes to rest at its end.
    pub(super) fn watch_sheet(&mut self, was_open: bool) {
        let now = self.clock.now();
        let open = self.curtain().is_some();
        if let Some(pane) = self.curtain() {
            self.sheet.pane = pane;
        }
        if open != was_open && self.sheet.motion == Motion::Rest && self.animate {
            self.sheet.motion = Motion::Going { from: if open { 0.0 } else { SHEET as f32 }, since: now };
        }
        if let Motion::Going { from, since } = self.sheet.motion {
            let end = self.sheet_end();
            if going(from, end, now.duration_since(since)) == end {
                self.sheet.motion = Motion::Rest;
            }
        }
        if !open && self.sheet.motion == Motion::Rest {
            self.sheet.pane = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingers_speed_is_over_its_last_way_not_between_two_steps() {
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let pull = |steps: &[(i32, u64)]| Pull {
            y0: steps[0].0,
            h0: 0.0,
            moved: true,
            trail: steps.iter().map(|&(y, ms)| (y, at(ms))).collect(),
        };
        // 100 px in 50 ms
        assert_eq!(pull(&[(0, 0), (20, 10), (40, 20), (60, 30), (80, 40), (100, 50)]).speed(at(55)), 2000.0);
        // two steps the loop took at one instant, a pixel apart: slow, not the thousands their own times would say
        assert!(pull(&[(100, 0), (101, 0)]).speed(at(1)) <= 50.0);
        // a whole quick stroke taken at one instant: fast
        assert!(pull(&[(20, 0), (60, 0), (110, 0)]).speed(at(0)) > FLICK);
        // stood before it lifted: none
        assert_eq!(pull(&[(0, 0), (100, 50)]).speed(at(150)), 0.0);
    }

    #[test]
    fn a_sheet_let_go_closes_on_its_end_and_stays_there() {
        let at = |ms| going(100.0, 528.0, Duration::from_millis(ms));
        assert_eq!(at(0), 100.0);
        // always on, never past
        let mut last = 100.0;
        for ms in (10..400).step_by(10) {
            let h = at(ms);
            assert!(h >= last && h <= 528.0, "{ms} ms: {h} after {last}");
            last = h;
        }
        // most of the way in a tenth of a second, there in a third
        assert!(at(100) > 480.0, "{}", at(100));
        assert_eq!(at(330), 528.0);
        assert_eq!(going(528.0, 0.0, Duration::from_millis(330)), 0.0);
    }
}
