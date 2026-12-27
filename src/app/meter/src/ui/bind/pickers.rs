// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The date's and the time's pickers (ui/pickers.slint): the month's grid or the year's months, the clock's dial
//! and its hand.

use super::{sync_rows, Binding};
use crate::app::App;
use crate::ui::{DialLabel, Meter as UiMeter, PickCell};
use slint::SharedString;

impl Binding {
    /// The date's or the time's picker (ui/pickers.slint), when one is open: the date's grid of the month on view (or
    /// the year's months), the time's dial - its labels, where the picked one is, the hand to it (drawn again when it
    /// moved).
    pub(super) fn push_picker(&self, g: &UiMeter, app: &App) {
        use crate::app::pickers::{DIAL, INNER, OUTER};
        use crate::app::{DAYS, MONTHS};
        let today = app.clock_is_set().then(|| app.local());
        if let Some(d) = app.date_pick() {
            g.set_picker(1);
            g.set_pick_weekday(DAYS[crate::app::weekday_of(d.year, d.month, d.day) as usize].into());
            g.set_pick_day(d.day.to_string().into());
            g.set_pick_month_year(format!("{} {}", MONTHS[d.month as usize - 1], d.year).into());
            let view = if d.months {
                d.view_year.to_string()
            } else {
                format!("{} {}", MONTHS[d.view_month as usize - 1], d.view_year)
            };
            g.set_pick_view(view.into());
            g.set_pick_months(d.months);
            let (back, on) = d.can_step();
            g.set_pick_back(back);
            g.set_pick_on(on);
            let cells: Vec<PickCell> = if d.months {
                (1..=12u32)
                    .map(|m| PickCell {
                        text: MONTHS[m as usize - 1][..3].into(),
                        on: d.view_year == d.year && m == d.month,
                        now: today.is_some_and(|t| t.year == d.view_year && t.month == m),
                    })
                    .collect()
            } else {
                let shown = d.view_year == d.year && d.view_month == d.month;
                let this =
                    |n: u32| today.is_some_and(|t| t.year == d.view_year && t.month == d.view_month && t.day == n);
                d.grid()
                    .iter()
                    .map(|&n| PickCell {
                        text: if n == 0 { SharedString::new() } else { n.to_string().into() },
                        on: n != 0 && shown && n == d.day,
                        now: n != 0 && this(n),
                    })
                    .collect()
            };
            sync_rows(&self.pick_cells, cells);
        } else if let Some(t) = app.time_pick() {
            g.set_picker(2);
            g.set_pick_hour(format!("{:02}", t.hour).into());
            g.set_pick_minute(format!("{:02}", t.minute).into());
            g.set_pick_minutes(t.minutes);
            let c = DIAL / 2.0;
            let (x, y) = t.place();
            g.set_pick_at_x(c + x);
            g.set_pick_at_y(c + y);
            g.set_pick_dot(t.minutes && t.minute % 5 != 0);
            let label = |v: u32, r: f32, i: u32, text: String| {
                let a = (i as f32 * 30.0).to_radians();
                let on = if t.minutes { v == t.minute } else { v == t.hour };
                DialLabel { x: c + r * a.sin(), y: c - r * a.cos(), text: text.into(), on, inner: r == INNER }
            };
            let labels: Vec<DialLabel> = if t.minutes {
                (0..12).map(|i| label(i * 5, OUTER, i, format!("{:02}", i * 5))).collect()
            } else {
                (0..12)
                    .map(|i| label(if i == 0 { 12 } else { i }, OUTER, i, (if i == 0 { 12 } else { i }).to_string()))
                    .chain((0..12).map(|i| {
                        label(
                            if i == 0 { 0 } else { i + 12 },
                            INNER,
                            i,
                            if i == 0 { "00".into() } else { (i + 12).to_string() },
                        )
                    }))
                    .collect()
            };
            sync_rows(&self.pick_labels, labels);
            if self.pick_hand_at.get() != (x, y) {
                self.pick_hand_at.set((x, y));
                g.set_pick_hand(hand(x, y));
            }
        } else {
            g.set_picker(0);
        }
    }
}

/// The dial's hand: a 2 px line from the dial's middle to (`x`, `y`) from it, white on nothing, its edges smooth - an
/// image the dial's size that Slint colours (the screen has no Path: ui/icons.slint).
pub(super) fn hand(x: f32, y: f32) -> slint::Image {
    use crate::app::pickers::DIAL;
    let n = DIAL as u32;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(n, n);
    let (ax, ay) = (DIAL / 2.0, DIAL / 2.0);
    let (dx, dy) = (x, y);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let span =
        |a: f32, b: f32| ((a.min(b) - 2.0).floor().max(0.0) as u32, (a.max(b) + 2.0).ceil().min(DIAL - 1.0) as u32);
    let ((x0, x1), (y0, y1)) = (span(ax, ax + dx), span(ay, ay + dy));
    let px = buf.make_mut_slice();
    for py in y0..=y1 {
        for qx in x0..=x1 {
            let (cx, cy) = (qx as f32 + 0.5 - ax, py as f32 + 0.5 - ay);
            let t = ((cx * dx + cy * dy) / len2).clamp(0.0, 1.0);
            let d = (cx - t * dx).hypot(cy - t * dy);
            let a = (1.5 - d).clamp(0.0, 1.0);
            if a > 0.0 {
                px[(py * n + qx) as usize] = slint::Rgba8Pixel { r: 255, g: 255, b: 255, a: (a * 255.0).round() as u8 };
            }
        }
    }
    slint::Image::from_rgba8(buf)
}
