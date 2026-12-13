// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's screen: the screens of `ui/*.slint`, drawn by Slint's software renderer into a frame of our own
//! (XRGB8888, the display's format) that the meter copies to the display, fed from the [`App`] once per frame (`bind`), with its callbacks turned back
//! into [`Action`]s (`actions`); `layout` says what the lists, menus and screens show and where. No windowing
//! system: the platform below is one window, the panel, and the same platform serves the scripts with time standing
//! still.

mod actions;
mod bench;
mod bind;
mod faces;
pub(crate) mod fonts;
pub(crate) mod layout;
mod plot;
mod stretch;
mod xrgb;

slint::include_modules!();

pub use bench::bench;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use opendm858_render::{Canvas, Rect};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, PlatformError};

use crate::app::{Action, App};
use crate::input::touch::Touch;
use layout::{H, W};
use crate::view::View;
use xrgb::Xrgb8888;

/// The meter as a Slint platform: one window, the panel. Time is real on the meter; in scripts it is stepped by
/// hand, so two runs draw the same.
struct MeterPlatform {
    window: Rc<MinimalSoftwareWindow>,
    start: Instant,
    fixed_time: Rc<Cell<Option<Duration>>>,
}

impl Platform for MeterPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.fixed_time.get().unwrap_or_else(|| self.start.elapsed())
    }
}

pub struct SlintView {
    window: Rc<MinimalSoftwareWindow>,
    ui: MainWindow,
    binding: bind::Binding,
    /// What the callbacks asked for while an event was dispatched; run on the App right after.
    actions: Rc<RefCell<Vec<Action>>>,
    /// The frame Slint draws into. Kept from one frame to the next, so only what changed is drawn again.
    frame: Vec<Xrgb8888>,
    fixed_time: Rc<Cell<Option<Duration>>>,
    cv: Canvas,
    /// The next frame is drawn whole.
    whole: Cell<bool>,
    /// The faces the value can be drawn in (`fonts`).
    faces: Vec<String>,
    /// The chart as it was when the last finger came down (a pinch puts it back).
    chart_at_down: Option<crate::app::Chart>,
}

impl SlintView {
    /// The UI on this thread (one per thread: Slint's platform is set once). `scripted`: time stands still unless
    /// the view steps it, and only the bundled value face is loaded (unless `OPEN_DM_FONTS_DIR` names a folder), for
    /// scripts and shots.
    pub fn new(scripted: bool) -> Result<Self, String> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let fixed_time = Rc::new(Cell::new(scripted.then_some(Duration::ZERO)));
        slint::platform::set_platform(Box::new(MeterPlatform {
            window: window.clone(),
            start: Instant::now(),
            fixed_time: fixed_time.clone(),
        }))
        .map_err(|e| format!("slint platform: {e:?}"))?;
        let mut faces = fonts::register(fonts::dir(scripted).as_deref());
        // the digit faces of value-faces.bin after the TrueType ones (none in scripts and shots)
        faces.extend(faces::load(scripted));
        let ui = MainWindow::new().map_err(|e| format!("slint UI: {e}"))?;
        window.set_size(PhysicalSize::new(W as u32, H as u32));
        ui.show().map_err(|e| format!("slint UI: {e}"))?;
        let actions = Rc::new(RefCell::new(Vec::new()));
        let binding = bind::Binding::new(&ui);
        actions::connect(&ui, &binding.tables, &actions);
        Ok(Self {
            window,
            ui,
            binding,
            actions,
            frame: vec![Xrgb8888::default(); (W * H) as usize],
            fixed_time,
            cv: Canvas::new(W, H),
            whole: Cell::new(false),
            faces,
            chart_at_down: None,
        })
    }

    /// The chart is on show and takes a zoom (the main screen, nothing open over it).
    fn chart_shown(&self, app: &App) -> bool {
        app.screen == crate::app::Screen::Main && app.overlays().is_empty()
    }

    /// The start of a zoom about `x`: where it lies across the chart's grid (the grid starts 318 px from the left:
    /// the panel's 12, the read-out's 240, the scale's 66); outside it the right end.
    fn pinch_start(&self, x: i32) -> Action {
        let points = self.ui.get_trend_points().clamp(2, u16::MAX as i32);
        let frac = (x - 318) as f32 / points as f32;
        let frac = if (0.0..=1.0).contains(&frac) { frac } else { 1.0 };
        Action::ChartPinchStart((frac * 1000.0).round() as u16, points as u16)
    }

    /// The faces the value can be drawn in: the bundled one first.
    pub fn value_faces(&self) -> Vec<String> {
        self.faces.clone()
    }

    /// Shows `app` and draws what changed since the last frame; returns the rectangles drawn (none: nothing changed).
    pub fn render(&mut self, app: &App) -> Vec<Rect> {
        self.binding.push(&self.ui, app);
        slint::platform::update_timers_and_animations();
        let mut drawn = Vec::new();
        let frame = &mut self.frame;
        let whole = self.whole.replace(false);
        self.window.draw_if_needed(|r| {
            if whole {
                r.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            }
            let region = r.render(frame, W as usize);
            if whole {
                r.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
            }
            drawn.extend(region.iter().map(|(p, s)| Rect::new(p.x, p.y, s.width as i32, s.height as i32)));
        });
        drawn
    }

    /// The whole frame next time, not just what changed (the framebuffer was drawn over, or for timing).
    pub fn redraw_all(&self) {
        self.whole.set(true);
        self.window.request_redraw();
    }

    /// The frame as words, one a pixel: 0x00RRGGBB, the display's XRGB8888.
    pub fn frame_words(&self) -> &[u32] {
        xrgb::as_words(&self.frame)
    }

    fn pointer(&self, x: i32, y: i32, ev: Pointer) {
        let position = LogicalPosition::new(x as f32, y as f32);
        let button = PointerEventButton::Left;
        let w = self.window.window();
        match ev {
            Pointer::Down => {
                w.dispatch_event(WindowEvent::PointerMoved { position });
                w.dispatch_event(WindowEvent::PointerPressed { position, button });
            }
            Pointer::Move => w.dispatch_event(WindowEvent::PointerMoved { position }),
            Pointer::Up => {
                w.dispatch_event(WindowEvent::PointerReleased { position, button });
                // a finger leaves no pointer behind to hover
                w.dispatch_event(WindowEvent::PointerExited);
            }
        }
    }

    /// Runs what the callbacks asked for; returns how many actions ran.
    fn run_actions(&mut self, app: &mut App) -> usize {
        let actions: Vec<Action> = self.actions.borrow_mut().drain(..).collect();
        for &a in &actions {
            app.run(a);
        }
        actions.len()
    }

    /// Scripted time moves on a second for each tap, so two taps never count as a double click.
    /// The centre of the control whose label is `label`: the last one with it, the one drawn on top (a list over the
    /// bar, the menu over the screen).
    fn centre_of(&self, app: &App, label: &str) -> Result<(i32, i32), String> {
        use i_slint_backend_testing::{AccessibleRole, ElementQuery};
        self.binding.push(&self.ui, app);
        let buttons = ElementQuery::from_root(&self.ui)
            .match_descendants()
            .match_accessible_role(AccessibleRole::Button)
            .find_all();
        let Some(el) = buttons.iter().rev().find(|b| b.accessible_label().is_some_and(|l| l == label)) else {
            let on_screen: Vec<String> = buttons.iter().filter_map(|b| b.accessible_label()).map(|l| l.to_string()).collect();
            return Err(format!("no button {label:?} on screen; there are: {}", on_screen.join(", ")));
        };
        let (p, s) = (el.absolute_position(), el.size());
        Ok(((p.x + s.width / 2.0) as i32, (p.y + s.height / 2.0) as i32))
    }

        fn step_time(&self) {
        if let Some(t) = self.fixed_time.get() {
            self.fixed_time.set(Some(t + Duration::from_secs(1)));
        }
    }
}

#[derive(Clone, Copy)]
enum Pointer {
    Down,
    Move,
    Up,
}

impl View for SlintView {
    /// The wheel over the main screen zooms the chart about the pointer (`scale` a notch).
    fn zoom(&mut self, app: &mut App, x: i32, _y: i32, scale: f32) {
        if !self.chart_shown(app) || scale == 1.0 {
            return;
        }
        app.run(self.pinch_start(x));
        app.run(Action::ChartPinch((scale * 1000.0).round().max(1.0) as u32));
    }

    fn tap(&mut self, app: &mut App, x: i32, y: i32) {
        self.step_time();
        slint::platform::update_timers_and_animations();
        self.binding.push(&self.ui, app);
        self.pointer(x, y, Pointer::Down);
        self.pointer(x, y, Pointer::Up);
        if self.run_actions(app) == 0 {
            app.toast = format!("no control at {x},{y}");
        }
    }

    fn press(&mut self, app: &mut App, label: &str) -> Result<(), String> {
        let (x, y) = self.centre_of(app, label)?;
        self.tap(app, x, y);
        Ok(())
    }

    fn double_press(&mut self, app: &mut App, label: &str) -> Result<(), String> {
        let (x, y) = self.centre_of(app, label)?;
        // one step of the script's clock (Slint reads it at its timer tick: a tap before is that far back), then
        // both taps at the same moment: a double tap
        self.step_time();
        slint::platform::update_timers_and_animations();
        self.binding.push(&self.ui, app);
        for _ in 0..2 {
            self.pointer(x, y, Pointer::Down);
            self.pointer(x, y, Pointer::Up);
        }
        if self.run_actions(app) == 0 {
            app.toast = format!("no control at {x},{y}");
        }
        Ok(())
    }

        // the last button with the label is the one drawn on top (a list over the bar, the menu over the screen)

    fn canvas(&mut self, app: &App) -> &Canvas {
        self.render(app);
        self.cv.px.copy_from_slice(xrgb::as_words(&self.frame));
        &self.cv
    }

    /// What the finger reaches answers (a held button shows it), and the actions it asks for run on `app`.
    fn touch(&mut self, app: &mut App, t: Touch) {
        match t {
            // two fingers zoom the chart about the point between them; the first finger may have dragged it a little
            // before the second came down: the chart goes back to how it was then
            Touch::PinchStart(x, _) => {
                if let Some(c) = self.chart_at_down.take() {
                    app.chart = c;
                }
                if self.chart_shown(app) {
                    app.run(self.pinch_start(x));
                }
                return;
            }
            Touch::Pinch(_, _, permille) => {
                if self.chart_shown(app) {
                    app.run(Action::ChartPinch(permille.max(1) as u32));
                }
                return;
            }
            Touch::Down(..) => {
                self.step_time();
                self.chart_at_down = Some(app.chart.clone());
            }
            _ => {}
        }
        self.binding.push(&self.ui, app);
        let (x, y, ev) = match t {
            Touch::Down(x, y) => (x, y, Pointer::Down),
            Touch::Move(x, y) => (x, y, Pointer::Move),
            Touch::Up(x, y) => (x, y, Pointer::Up),
            Touch::Pinch(..) | Touch::PinchStart(..) => return,
        };
        self.pointer(x, y, ev);
        self.run_actions(app);
    }

    fn frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        let drawn = self.render(app);
        (drawn, self.frame_words())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{MenuPage, Overlay, Screen};
    use opendm858_dmm::Function;

    fn view() -> SlintView {
        SlintView::new(true).expect("the Slint UI starts")
    }

    #[test]
    fn run_held_two_seconds_starts_the_game_and_no_hold() {
        let mut app = App::new();
        let mut v = view();
        let _ = v.frame(&app);
        let t0 = v.fixed_time.get().unwrap_or_default();
        v.touch(&mut app, Touch::Down(40, 30));
        // a frame with the finger down (the timer starts with it), then held 2.1 s: Slint's timer fires
        let _ = v.frame(&app);
        let t0 = v.fixed_time.get().unwrap_or(t0);
        v.fixed_time.set(Some(t0 + std::time::Duration::from_millis(2100)));
        let _ = v.frame(&app);
        v.touch(&mut app, Touch::Up(40, 30));
        assert!(app.game_pick, "the game picker is up");
        assert!(!app.meter.is_holding(), "the release after the long press is no RUN/HOLD");
        // a short press is RUN/HOLD as ever (the game ended by the key first)
        app.run(Action::GameExit);
        let t1 = v.fixed_time.get().unwrap_or_default();
        v.touch(&mut app, Touch::Down(40, 30));
        v.fixed_time.set(Some(t1 + std::time::Duration::from_millis(200)));
        let _ = v.frame(&app);
        v.touch(&mut app, Touch::Up(40, 30));
        assert!(app.game.is_none());
        assert!(app.meter.is_holding());
    }

    #[test]
    fn a_pinch_zooms_about_the_fingers_and_clicks_nothing() {
        use crate::input::touch::NOWHERE;
        let mut app = App::new();
        let mut v = view();
        let t0 = std::time::Instant::now();
        // a long history: zoomed out so the window is 2025 samples, live
        app.trend.clear();
        app.trend_t.clear();
        for i in 0..20_000 {
            app.push_trend(i as f32, t0 + std::time::Duration::from_millis(100 * i as u64));
        }
        let _ = v.frame(&app);
        let points = v.ui.get_trend_points() as usize;
        app.run(Action::ChartZoom(-3, points as u16));
        let before = app.chart_window(points);
        let mid_x = 318 + points as i32 / 2;
        for round in 0..2 {
            let (s0, e0) = app.chart_window(points);
            // the first finger lands on the chart and drags a little before the second one comes
            v.touch(&mut app, Touch::Down(mid_x - 100, 420));
            v.touch(&mut app, Touch::Move(mid_x - 60, 420));
            assert_ne!(app.chart_window(points), (s0, e0), "round {round}: the finger alone pans");
            v.touch(&mut app, Touch::Move(NOWHERE, NOWHERE));
            v.touch(&mut app, Touch::Up(NOWHERE, NOWHERE));
            v.touch(&mut app, Touch::PinchStart(mid_x, 420));
            assert_eq!(app.chart_window(points), (s0, e0), "round {round}: the pan before the pinch is undone");
            v.touch(&mut app, Touch::Pinch(mid_x, 420, 2000));
            let (s, e) = app.chart_window(points);
            assert_eq!(e - s, (e0 - s0) / 2 + (e0 - s0) % 2, "round {round}: twice as far apart, half the window");
            assert!(((s + e) as i64 - (s0 + e0) as i64).abs() <= 2, "round {round}: about the fingers' middle");
            assert_eq!(app.screen, Screen::Main);
            assert!(app.toast.is_empty(), "round {round}: nothing was tapped: {:?}", app.toast);
        }
        assert!(!app.chart_live(), "no double tap took the chart back to live");
        assert_ne!(app.chart_window(points), before);
    }

    #[test]
    fn a_press_runs_what_the_button_stands_for() {
        let (mut v, mut app) = (view(), App::new());
        v.press(&mut app, "ACV").unwrap();
        assert_eq!(app.meter.settings().function, Function::Acv);
        v.press(&mut app, "Math").unwrap();
        assert_eq!(app.screen, Screen::Math);
        // the stand-in for the screen not drawn yet leads back
        v.press(&mut app, "Back").unwrap();
        assert_eq!(app.screen, Screen::Main);
        let err = v.press(&mut app, "No such button").unwrap_err();
        assert!(err.contains("there are: RUN, SINGLE"), "{err}");
    }

    #[test]
    fn every_screen_in_the_body_has_its_buttons_and_leads_back() {
        let (mut v, mut app) = (view(), App::new());
        for s in [Screen::Functions, Screen::Math, Screen::Trigger, Screen::Second, Screen::About, Screen::Save, Screen::Help] {
            app.run(Action::Screen(s));
            v.press(&mut app, "Back").unwrap_or_else(|e| panic!("{s:?}: {e}"));
            assert_eq!(app.screen, Screen::Main, "{s:?}");
        }
        // a screen's own button acts: the 2ND's ACV starts the 2ND measurement, not the main function
        app.run(Action::Screen(Screen::Second));
        v.press(&mut app, "ACV").unwrap();
        assert_eq!(app.second.as_ref().map(|s| s.meter.settings().function), Some(Function::Acv));
        assert_eq!(app.meter.settings().function, Function::Dcv);
    }

    #[test]
    fn the_brightness_follows_the_finger_and_stays_where_it_lifts() {
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::MenuOpen(MenuPage::Display));
        // the row's name is no slider
        v.tap(&mut app, 640, 124);
        assert_eq!(app.brightness, 100);
        assert_eq!(app.toast, "no control at 640,124");
        // the track starts at x 766 and is 136 px wide
        v.touch(&mut app, Touch::Down(780, 124));
        assert_eq!(app.brightness, 10);
        v.touch(&mut app, Touch::Move(834, 124));
        assert_eq!(app.brightness, 50);
        // past the end of the track: the most there is
        v.touch(&mut app, Touch::Move(1000, 130));
        assert_eq!(app.brightness, 100);
        v.touch(&mut app, Touch::Up(900, 130));
        assert_eq!(app.brightness, 98);
        assert_eq!(app.menu_page(), Some(MenuPage::Display));
    }

    #[test]
    fn the_keyboard_types_into_its_field() {
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::MenuOpen(MenuPage::Limits));
        v.press(&mut app, "Low").unwrap();
        assert!(app.keyboard().is_some());
        // the menu stays under the keyboard; only the keys act
        v.tap(&mut app, 700, 124);
        assert!(app.keyboard().is_some());
        for key in ["C", "1", ".", "5", "OK"] {
            v.press(&mut app, key).unwrap();
        }
        assert!(app.keyboard().is_none());
        assert_eq!(app.limit_lo, 1.5);
        assert_eq!(app.menu_page(), Some(MenuPage::Limits));
    }

    #[test]
    fn the_update_browser_asks_before_it_installs() {
        let (mut v, mut app) = (view(), App::new());
        app.screen = Screen::Browse;
        app.browse_dir = "/nonexistent".into();
        app.browse_entries = vec![("opendm858-update.img".into(), false)];
        v.press(&mut app, "opendm858-update.img").unwrap();
        assert_eq!(app.install_confirm(), Some("opendm858-update.img"));
        // only Install and Cancel act while it asks; a tap beside them is taken without a word
        v.tap(&mut app, 700, 160);
        assert_eq!(app.install_confirm(), Some("opendm858-update.img"));
        assert!(app.toast.is_empty(), "{}", app.toast);
        v.press(&mut app, "Cancel").unwrap();
        assert_eq!(app.install_confirm(), None);
        assert_eq!(app.screen, Screen::Browse);
        v.press(&mut app, "Close").unwrap();
        assert_eq!(app.screen, Screen::Main);
    }

    #[test]
    fn a_font_file_in_the_folder_becomes_a_value_face() {
        let (mut v, mut app) = (view(), App::new());
        let dir = std::env::temp_dir().join(format!("opendm858-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/fonts/Roboto-Medium.ttf"), dir.join("a.ttf")).unwrap();
        std::fs::write(dir.join("b.ttf"), b"not a font").unwrap();
        std::fs::write(dir.join("c.txt"), b"not looked at").unwrap();
        let faces = fonts::register(Some(&dir));
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(faces, ["DSEG7 Classic", "Roboto"]);
        // the value is drawn in the face picked
        app.set_value_faces(faces);
        let dseg = v.canvas(&app).px.clone();
        app.run(Action::ValueFaceSet(1));
        assert_eq!(app.value_face, "Roboto");
        assert_ne!(dseg, v.canvas(&app).px);
    }

    #[test]
    fn a_tap_beside_an_open_list_only_closes_it() {
        let (mut v, mut app) = (view(), App::new());
        v.press(&mut app, "AUTO").unwrap();
        assert!(matches!(app.overlays(), [Overlay::List(_)]));
        // on the bottom row: the list takes the tap, the function stays
        v.tap(&mut app, 400, 560);
        assert!(app.overlays().is_empty());
        assert_eq!(app.meter.settings().function, Function::Dcv);
        // a tap on nothing says so
        // (the left column's captions: the trend and the value are controls now, a tap zooms them)
        v.tap(&mut app, 120, 470);
        assert_eq!(app.toast, "no control at 120,470");
    }

    #[test]
    fn a_held_finger_shows_before_it_lifts_and_acts_once() {
        let (mut v, mut app) = (view(), App::new());
        let before = v.canvas(&app).px.clone();
        // the ACV button, held: drawn pressed, nothing run yet
        v.touch(&mut app, Touch::Down(130, 566));
        let held = v.canvas(&app).px.clone();
        assert_ne!(before, held);
        assert_eq!(app.meter.settings().function, Function::Dcv);
        v.touch(&mut app, Touch::Up(130, 566));
        assert_eq!(app.meter.settings().function, Function::Acv);
    }

    #[test]
    fn a_frame_draws_only_what_changed() {
        let (mut v, mut app) = (view(), App::new());
        let first = v.render(&app);
        assert_eq!(first.iter().map(|r| r.w * r.h).sum::<i32>(), W * H, "the first frame is whole");
        assert!(v.render(&app).is_empty(), "nothing changed, nothing drawn");
        // a reading after the trend has started: the read-out changes, the top and bottom bars do not
        app.set_input(0.05);
        app.measure();
        v.render(&app);
        app.set_input(0.06);
        app.measure();
        let rects = v.render(&app);
        assert!(!rects.is_empty());
        for r in &rects {
            assert!(r.y >= 46 && r.y + r.h <= 532, "a new reading redraws only the read-out: {rects:?}");
        }
    }

    #[test]
    fn the_same_state_draws_the_same_screen() {
        let mut app = App::new();
        app.set_input(0.0123);
        for _ in 0..20 {
            app.measure();
        }
        let mut v = view();
        let a = v.canvas(&app).px.clone();
        v.redraw_all();
        assert_eq!(a, v.canvas(&app).px, "a whole redraw matches the partial frames");
    }
}
