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
pub(crate) mod fonts;
mod hist;
pub(crate) mod layout;
mod plot;
mod scale;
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
        let faces = fonts::register(fonts::dir(scripted).as_deref());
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
        })
    }

    /// The faces the value can be drawn in: the bundled one first.
    pub fn value_faces(&self) -> Vec<String> {
        self.faces.clone()
    }

    /// Shows `app` and draws what changed since the last frame; returns the rectangles drawn (none: nothing changed).
    pub fn render(&mut self, app: &App) -> Vec<Rect> {
        self.binding.push(&self.ui, app);
        slint::platform::update_timers_and_animations();
        self.draw()
    }

    /// Draws what changed since the last frame; the rectangles drawn.
    fn draw(&mut self) -> Vec<Rect> {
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
    fn tap(&mut self, app: &mut App, x: i32, y: i32) {
        self.step_time();
        self.binding.push(&self.ui, app);
        self.pointer(x, y, Pointer::Down);
        self.pointer(x, y, Pointer::Up);
        if self.run_actions(app) == 0 {
            app.toast = format!("no control at {x},{y}");
        }
    }

    fn press(&mut self, app: &mut App, label: &str) -> Result<(), String> {
        use i_slint_backend_testing::{AccessibleRole, ElementQuery};
        self.binding.push(&self.ui, app);
        // the last button with the label is the one drawn on top (a list over the bar, the menu over the screen)
        let buttons = ElementQuery::from_root(&self.ui)
            .match_descendants()
            .match_accessible_role(AccessibleRole::Button)
            .find_all();
        let Some(el) = buttons.iter().rev().find(|b| b.accessible_label().is_some_and(|l| l == label)) else {
            let on_screen: Vec<String> = buttons.iter().filter_map(|b| b.accessible_label()).map(|l| l.to_string()).collect();
            return Err(format!("no button {label:?} on screen; there are: {}", on_screen.join(", ")));
        };
        let (p, s) = (el.absolute_position(), el.size());
        self.tap(app, (p.x + s.width / 2.0) as i32, (p.y + s.height / 2.0) as i32);
        Ok(())
    }

    fn canvas(&mut self, app: &App) -> &Canvas {
        self.render(app);
        self.cv.px.copy_from_slice(xrgb::as_words(&self.frame));
        &self.cv
    }

    /// What the finger reaches answers (a held button shows it), and the actions it asks for run on `app`.
    fn touch(&mut self, app: &mut App, t: Touch) {
        if matches!(t, Touch::Down(..)) {
            self.step_time();
        }
        self.binding.push(&self.ui, app);
        let (x, y, ev) = match t {
            Touch::Down(x, y) => (x, y, Pointer::Down),
            Touch::Move(x, y) => (x, y, Pointer::Move),
            Touch::Up(x, y) => (x, y, Pointer::Up),
        };
        self.pointer(x, y, ev);
        self.run_actions(app);
    }

    fn frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        let drawn = self.render(app);
        (drawn, self.frame_words())
    }

    fn bar_frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        self.binding.push_bar(&self.ui, app);
        let drawn = self.draw();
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
        for s in [Screen::Functions, Screen::Math, Screen::Trigger, Screen::Second, Screen::About] {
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
        // a tap on nothing (the digits) says so
        v.tap(&mut app, 600, 150);
        assert_eq!(app.toast, "no control at 600,150");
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
    fn a_new_reading_redraws_only_the_digits_that_changed() {
        let (mut v, mut app) = (view(), App::new());
        app.set_input(0.0512);
        for _ in 0..3 {
            app.measure();
        }
        v.render(&app);
        // the same shape, other digits: the left column, the unit and the unchanged digits stay (the trend box, which
        // takes every reading as it comes, redraws apart)
        app.set_input(0.0517);
        app.measure();
        let in_trend = |r: &&crate::ui::Rect| r.x >= 300 && r.y >= 280 && r.y + r.h <= 525;
        let area: i32 = v.render(&app).iter().filter(|r| !in_trend(r)).map(|r| r.w * r.h).sum();
        assert!(area > 0 && area < 60_000, "a new last digit redraws {area} px");
    }

    #[test]
    fn the_frames_add_up_to_what_a_whole_frame_draws() {
        // what each frame leaves on the screen is what drawing it whole gives: no ink of a cell drawn before stays
        // behind, in the bundled face or in another (whose cells reach further), in the main read-out and the 2ND.
        // The readings: every digit, the point moving, both signs, the ranges changing, the overload.
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::Second(Some(Function::Freq)));
        let mut seed = 12345u32;
        for face in ["DSEG7 Classic", "Roboto"] {
            app.value_face = face.into();
            v.render(&app);
            for _ in 0..150 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let mantissa = (seed >> 8) as f64 / (1u32 << 24) as f64 * 2.0 - 1.0;
                let x = mantissa * 10f64.powi((seed % 7) as i32 - 3);
                app.set_input(x);
                app.measure();
                let partial = v.canvas(&app).px.clone();
                v.redraw_all();
                assert!(partial == v.canvas(&app).px, "{face}, input {x}: the frames differ from a whole frame");
            }
        }
    }

    /// A meter on the simulated clock: a reading every 100 ms, as in the scripts.
    fn scripted_app() -> App {
        App::start(
            crate::app::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Ideal, crate::app::SIM_INPUT),
            None,
            crate::app::Clock::sim(crate::script::FRAME),
        )
    }

    #[test]
    fn a_scroll_redraws_only_the_trend_box() {
        // a steady input: the value stays, the trend's readings move left under the grid
        let (mut v, mut app) = (view(), scripted_app());
        app.set_input(0.05);
        for _ in 0..30 {
            app.measure();
        }
        v.render(&app);
        let mut drawn = 0;
        for _ in 0..20 {
            app.measure();
            for r in v.render(&app) {
                drawn += r.w * r.h;
                assert!(r.x >= 300 && r.y >= 280 && r.y + r.h <= 525, "a scroll redraws the trend only: {r:?}");
            }
        }
        assert!(drawn > 0, "the readings moved");
    }

    #[test]
    fn the_trend_frames_add_up_to_a_whole_frame() {
        // every span, a noisy input with overloads and holds: what the frames leave is what a whole frame draws
        let (mut v, mut app) = (view(), scripted_app());
        app.set_noise(0.01).unwrap();
        let mut seed = 777u32;
        for span in crate::app::TrendSpan::ALL {
            app.run(Action::TrendSpanSet(span));
            for i in 0..120 {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                match seed >> 28 {
                    0 => app.set_input(2000.0),
                    1 if i % 2 == 0 => app.run(Action::RunHold),
                    _ => app.set_input(0.04 + (seed >> 8) as f64 / (1u32 << 24) as f64 * 0.02),
                }
                app.measure();
                if i % 30 == 29 {
                    let partial = v.canvas(&app).px.clone();
                    v.redraw_all();
                    assert!(partial == v.canvas(&app).px, "{}: the frames differ from a whole frame", span.label());
                }
            }
            if app.meter.is_holding() {
                app.run(Action::RunHold);
            }
        }
    }

    #[test]
    fn an_overload_is_a_red_tick_at_the_top_of_the_trend() {
        let (mut v, mut app) = (view(), scripted_app());
        app.set_input(0.05);
        for _ in 0..20 {
            app.measure();
        }
        app.set_input(2000.0);
        for _ in 0..5 {
            app.measure();
        }
        let px = v.canvas(&app).px.clone();
        let danger = app.theme.danger;
        let ticks = (300..906).filter(|&x| (280..330).any(|y| px[(y * W + x) as usize] == danger)).count();
        assert!(ticks > 0, "a red tick at the top of the chart");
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
