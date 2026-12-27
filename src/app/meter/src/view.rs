// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What draws the meter and turns a touch into actions (the Slint UI, `ui/`). The scripts, the REPL and the
//! command FIFO go through this.

use opendm858_render::{Canvas, Rect};

use crate::app::App;
use crate::input::touch::Touch;

pub trait View {
    /// A tap at (x, y), as a script gives it: a press and a release at one spot. Applies what it asks for; a tap
    /// that reaches no control says so in the toast.
    fn tap(&mut self, app: &mut App, x: i32, y: i32);

    /// A tap on the control whose label is `label`, at its centre (a list scrolls first to show it); `Err` when no
    /// control on screen has it.
    fn press(&mut self, app: &mut App, label: &str) -> Result<(), String>;

    /// A control labelled `label` is on screen and not scrolled out of its list.
    fn visible(&mut self, app: &App, label: &str) -> bool;

    /// The screen for `app`, drawn whole.
    fn canvas(&mut self, app: &App) -> &Canvas;

    /// One step of a finger on the panel.
    fn touch(&mut self, app: &mut App, t: Touch);

    /// Finger steps in order, as one source delivers them together (the panel's poll, the browser's queue).
    fn touches(&mut self, app: &mut App, batch: &[Touch]) {
        for &t in batch {
            self.touch(app, t);
        }
    }

    /// Something on screen moves by itself (a list still gliding after a flick): the loop draws a frame at every
    /// chance until it stops.
    fn animating(&self) -> bool {
        false
    }

    /// The running meter's frame: draws what changed since the last call; returns the rectangles that did, and the
    /// whole frame, one word a pixel: 0x00RRGGBB, the display's XRGB8888.
    fn frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]);

    /// The curtain's sheet on its way, drawn where it is now, and nothing else that changed: its own frames, at
    /// every chance, between those of the reading and the section, which keep their pace under it.
    fn sheet_frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        self.frame(app)
    }

    /// [`Self::frame`] without the section under the reading (the chart with its scales and marks, the statistics,
    /// the count), which stays as the last `frame` drew it: for the frames between two of the section's own, slower
    /// pace. The reading, the rail, the keys and what is open over the screen are drawn as ever.
    fn frame_between(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        self.frame(app)
    }

    /// The bargraph alone, drawn as soon as its conversion changes; the rest waits for [`Self::frame`]. A view
    /// without one draws the whole frame.
    fn bar_frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        self.frame(app)
    }
}
