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

    /// A tap on the control whose label is `label`, at its centre; `Err` when no control on screen has it.
    fn press(&mut self, app: &mut App, label: &str) -> Result<(), String>;

    /// Two quick taps on the control whose label is `label` (a double tap: the trend's and the value's zoom).
    fn double_press(&mut self, app: &mut App, label: &str) -> Result<(), String>;

    /// The screen for `app`, drawn whole.
    fn canvas(&mut self, app: &App) -> &Canvas;

    /// One step of a finger on the panel.
    fn touch(&mut self, app: &mut App, t: Touch);

    /// The running meter's frame: draws what changed since the last call; returns the rectangles that did, and the
    /// whole frame, one word a pixel: 0x00RRGGBB, the display's XRGB8888.
    fn frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]);

    /// The mouse wheel (or a pinch) at (x, y): zoom in for `scale` > 1, out below. Nothing where nothing zooms.
    fn zoom(&mut self, _app: &mut App, _x: i32, _y: i32, _scale: f32) {}
}
