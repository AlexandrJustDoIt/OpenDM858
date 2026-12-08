// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What draws the meter and turns a touch into actions: the hand-drawn screen (`screen.rs`) or the Slint UI (`ui/`).
//! The scripts, the REPL and the command FIFO go through this, so they run unchanged on either.

use opendm858_render::{Canvas, Fonts, Rect};

use crate::app::App;
use crate::input::touch::Touch;
use crate::screen;

pub trait View {
    /// A tap at (x, y), as a script gives it: a press and a release at one spot. Applies what it asks for; a tap
    /// that reaches no control says so in the toast.
    fn tap(&mut self, app: &mut App, x: i32, y: i32);

    /// A tap on the control whose label is `label`, at its centre; `Err` when no control on screen has it.
    fn press(&mut self, app: &mut App, label: &str) -> Result<(), String>;

    /// The screen for `app`, drawn whole.
    fn canvas(&mut self, app: &App) -> &Canvas;

    /// One step of a finger on the panel.
    fn touch(&mut self, app: &mut App, t: Touch);

    /// The running meter's frame: draws what changed since the last call; returns the rectangles that did, and the
    /// whole frame, three bytes a pixel in the panel's order (red, green, blue).
    fn frame(&mut self, app: &App) -> (Vec<Rect>, &[u8]);
}

/// The hand-drawn screen of `screen.rs`.
pub struct Classic {
    fonts: Fonts,
    cv: Canvas,
    bytes: Vec<u8>,
}

impl Classic {
    pub fn new() -> Self {
        Self { fonts: Fonts::load(), cv: Canvas::new(screen::W, screen::H), bytes: Vec::new() }
    }
}

impl View for Classic {
    fn tap(&mut self, app: &mut App, x: i32, y: i32) {
        match screen::hit(app, x, y) {
            Some(a) => app.run(a),
            None => app.toast = format!("no control at {x},{y}"),
        }
    }

    fn press(&mut self, app: &mut App, label: &str) -> Result<(), String> {
        let controls = screen::labelled(app);
        let Some((_, r)) = controls.iter().find(|(l, _)| l == label) else {
            let names: Vec<&str> = controls.iter().map(|(l, _)| l.as_str()).collect();
            return Err(format!("no button {label:?} on screen; there are: {}", names.join(", ")));
        };
        let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
        self.tap(app, x, y);
        Ok(())
    }

    fn canvas(&mut self, app: &App) -> &Canvas {
        screen::draw(app, &mut self.cv, &self.fonts);
        &self.cv
    }

    /// A tap where the finger lifts, as before the Slint UI.
    fn touch(&mut self, app: &mut App, t: Touch) {
        if let Touch::Up(x, y) = t {
            self.tap(app, x, y);
        }
    }

    /// Always the whole screen: the hand-drawn screen does not know what changed.
    fn frame(&mut self, app: &App) -> (Vec<Rect>, &[u8]) {
        screen::draw(app, &mut self.cv, &self.fonts);
        self.bytes.clear();
        self.bytes.extend(self.cv.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        (vec![Rect::new(0, 0, screen::W, screen::H)], &self.bytes)
    }
}
