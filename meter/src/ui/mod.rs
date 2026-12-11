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

use crate::app::{Action, App, Screen};
use crate::input::gesture::{Area, ChartGesture, Gestures, Out, Pointer};
use crate::input::touch::{Phase, Touch};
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
    /// The fingers: one is Slint's pointer, two a gesture on the trend (`crate::input::gesture`).
    gestures: Gestures,
    /// The value axis a vertical gesture took hold on (low, high): `Some(None)` when none was on show (no readings
    /// yet), and then the gesture does nothing.
    value_from: Option<Option<(f64, f64)>>,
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
            gestures: Gestures::default(),
            value_from: None,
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
            Pointer::Cancel => {
                // the press goes without a click: Exit drops what holds it (a TouchArea cancels), and a release far off
                // the window clears a press a scrolling list still holds back (Slint delivers it only with a release
                // of the same button, and off the window it clicks nothing)
                w.dispatch_event(WindowEvent::PointerExited);
                let off = LogicalPosition::new(-1000.0, -1000.0);
                w.dispatch_event(WindowEvent::PointerReleased { position: off, button });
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

    /// Where the trend's grid takes two-finger gestures now: on the main screen, with nothing open over it and the
    /// time chart on show (not the histogram).
    fn chart_area(&self, app: &App) -> Option<Area> {
        (app.screen == Screen::Main && app.overlays().is_empty() && !app.trend.hist).then(|| Area {
            x: self.ui.get_trend_grid_x().round() as i32,
            y: self.ui.get_trend_grid_y().round() as i32,
            w: self.ui.get_trend_points(),
            h: self.ui.get_trend_rows(),
        })
    }

    /// What two fingers on the trend's grid ask the chart for.
    fn chart_gesture(&mut self, app: &App, c: ChartGesture) {
        let (w, h) = (self.ui.get_trend_points(), self.ui.get_trend_rows());
        let action = match c {
            ChartGesture::Start | ChartGesture::End => {
                self.value_from = None;
                None
            }
            ChartGesture::Span { steps, x } => Some(Action::TrendSpanStep { steps, x, width: w }),
            ChartGesture::Pan { dx } => Some(Action::TrendPan { dx, width: w }),
            ChartGesture::Value { m0, s0, m, s } => {
                // from the axis on show when the gesture took hold, so the values under the fingers stay there
                let from = *self.value_from.get_or_insert_with(|| self.binding.shown_axis());
                from.map(|from| {
                    let wide = (from.1 - from.0).abs() * 1000.0;
                    let last = (h - 1) as f64;
                    let (lo, hi) = scale::by_fingers(from, last, (m0, s0), (m, s), (bind::trend_min_span(app), wide));
                    Action::TrendAxis { lo, hi }
                })
            }
        };
        if let Some(a) = action {
            self.actions.borrow_mut().push(a);
        }
    }

    /// Every button on screen, in the order they are drawn.
    fn buttons(&self) -> Vec<i_slint_backend_testing::ElementHandle> {
        use i_slint_backend_testing::{AccessibleRole, ElementQuery};
        ElementQuery::from_root(&self.ui).match_descendants().match_accessible_role(AccessibleRole::Button).find_all()
    }

    /// The list that scrolls holding button `el`, and where its room is on screen (top, bottom).
    fn list_holding(&self, el: &i_slint_backend_testing::ElementHandle) -> Option<(bind::List, f32, f32)> {
        use i_slint_backend_testing::{AccessibleRole, ElementQuery};
        let (p, label) = (el.absolute_position(), el.accessible_label());
        bind::List::ALL.into_iter().find_map(|list| {
            let flick = ElementQuery::from_root(&self.ui).match_descendants().match_id(list.element_id()).find_first()?;
            let inside = flick.query_descendants().match_accessible_role(AccessibleRole::Button).find_all();
            inside.iter().any(|b| b.accessible_label() == label && b.absolute_position() == p).then(|| {
                let (fp, fs) = (flick.absolute_position(), flick.size());
                (list, fp.y, fp.y + fs.height)
            })
        })
    }

    /// Scripted time moves on a second for each tap, so two taps never count as a double click.
    fn step_time(&self) {
        if let Some(t) = self.fixed_time.get() {
            self.fixed_time.set(Some(t + Duration::from_secs(1)));
        }
    }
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
        self.binding.push(&self.ui, app);
        let mut buttons = self.buttons();
        let find = |buttons: &[i_slint_backend_testing::ElementHandle]| {
            buttons.iter().rposition(|b| b.accessible_label().is_some_and(|l| l == label))
        };
        // scrolled out of its list: the list scrolls until it shows, as a finger would scroll it
        if find(&buttons).is_none() && self.binding.reveal(&self.ui, label) {
            buttons = self.buttons();
        }
        // the last button with the label is the one drawn on top (a list over the bar, the menu over the screen)
        let Some(el) = find(&buttons).map(|i| &buttons[i]) else {
            let on_screen: Vec<String> = buttons.iter().filter_map(|b| b.accessible_label()).map(|l| l.to_string()).collect();
            return Err(format!("no button {label:?} on screen; there are: {}", on_screen.join(", ")));
        };
        // partly out of its list: the rest of it scrolls in
        let (mut p, s) = (el.absolute_position(), el.size());
        if let Some((list, top, bottom)) = self.list_holding(el) {
            let by = if p.y < top { top - p.y } else { (bottom - (p.y + s.height)).min(0.0) };
            if by != 0.0 {
                list.set_scroll(&self.ui, list.scroll(&self.ui) + by);
                p = el.absolute_position();
            }
        }
        self.tap(app, (p.x + s.width / 2.0) as i32, (p.y + s.height / 2.0) as i32);
        Ok(())
    }

    fn visible(&mut self, app: &App, label: &str) -> bool {
        self.binding.push(&self.ui, app);
        self.buttons().iter().filter(|b| b.accessible_label().is_some_and(|l| l == label)).any(|b| {
            let (p, s) = (b.absolute_position(), b.size());
            let mid = p.y + s.height / 2.0;
            self.list_holding(b).is_none_or(|(_, top, bottom)| (top..bottom).contains(&mid))
        })
    }

    fn canvas(&mut self, app: &App) -> &Canvas {
        self.render(app);
        self.cv.px.copy_from_slice(xrgb::as_words(&self.frame));
        &self.cv
    }

    fn touch(&mut self, app: &mut App, t: Touch) {
        self.touches(app, &[t]);
    }

    /// What the fingers reach answers (a held button shows it), and the actions they ask for run on `app`: one finger
    /// is Slint's pointer, two on the trend's grid a gesture (`crate::input::gesture`). Slint sees the app as it is
    /// before the first step, and again before a step of its pointer, or a new finger, once an action changed it (a
    /// tap that opened a list, then the next press); a gesture's own steps draw nothing in between.
    fn touches(&mut self, app: &mut App, batch: &[Touch]) {
        let mut stale = true;
        for &t in batch {
            if t.phase == Phase::Down {
                self.step_time();
                if std::mem::take(&mut stale) {
                    self.binding.push(&self.ui, app);
                }
            }
            for out in self.gestures.feed(t, self.chart_area(app)) {
                match out {
                    Out::Pointer(p, x, y) => {
                        if std::mem::take(&mut stale) {
                            self.binding.push(&self.ui, app);
                        }
                        self.pointer(x, y, p);
                    }
                    Out::Chart(c) => self.chart_gesture(app, c),
                }
            }
            if self.run_actions(app) > 0 {
                stale = true;
            }
        }
        // the gestures' moves in the batch, judged as one frame
        for out in self.gestures.flush() {
            if let Out::Chart(c) = out {
                self.chart_gesture(app, c);
            }
        }
        self.run_actions(app);
    }

    fn animating(&self) -> bool {
        self.window.has_active_animations()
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
        v.touch(&mut app, Touch::new(0, Phase::Down, 780, 124));
        assert_eq!(app.brightness, 10);
        v.touch(&mut app, Touch::new(0, Phase::Move, 834, 124));
        assert_eq!(app.brightness, 50);
        // past the end of the track: the most there is
        v.touch(&mut app, Touch::new(0, Phase::Move, 1000, 130));
        assert_eq!(app.brightness, 100);
        v.touch(&mut app, Touch::new(0, Phase::Up, 900, 130));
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
        v.touch(&mut app, Touch::new(0, Phase::Down, 130, 566));
        let held = v.canvas(&app).px.clone();
        assert_ne!(before, held);
        assert_eq!(app.meter.settings().function, Function::Dcv);
        v.touch(&mut app, Touch::new(0, Phase::Up, 130, 566));
        assert_eq!(app.meter.settings().function, Function::Acv);
    }

    /// A finger's steps with time between them, as on the panel: Slint's Flickable tells a drag from a press by it.
    fn finger_drag(v: &mut SlintView, app: &mut App, (x, y0): (i32, i32), y1: i32) {
        v.touch(app, Touch::new(0, Phase::Down, x, y0));
        for k in 1..=10 {
            v.fixed_time.set(v.fixed_time.get().map(|t| t + Duration::from_millis(16)));
            v.touch(app, Touch::new(0, Phase::Move, x, y0 + (y1 - y0) * k / 10));
        }
        v.touch(app, Touch::new(0, Phase::Up, x, y1));
        v.fixed_time.set(v.fixed_time.get().map(|t| t + Duration::from_secs(5)));
        v.render(app);
    }

    /// The update browser on a folder of `n` update files.
    fn long_folder(n: usize) -> App {
        let mut app = App::new();
        app.screen = Screen::Browse;
        app.browse_dir = "/nonexistent".into();
        app.browse_entries = (0..n).map(|i| (format!("update-{i:02}.img"), false)).collect();
        app
    }

    #[test]
    fn a_long_folder_scrolls_and_a_drag_through_it_installs_nothing() {
        let (mut v, mut app) = (view(), long_folder(30));
        // two entries a row, eight rows in the room: the last ones and Close are below it
        assert!(v.visible(&app, "update-00.img"));
        assert!(!v.visible(&app, "update-29.img"));
        assert!(!v.visible(&app, "Close"));
        // a finger dragged up through the entries scrolls them, and nothing is installed
        finger_drag(&mut v, &mut app, (700, 400), 150);
        assert_eq!(app.install_confirm(), None);
        assert!(!v.visible(&app, "update-00.img"), "the first rows went up out of the room");
        // a tap on an entry in a list that scrolls still asks (the press held back, then let go with the lift)
        v.press(&mut app, "update-29.img").unwrap();
        assert_eq!(app.install_confirm(), Some("update-29.img"));
        v.press(&mut app, "Cancel").unwrap();
        // press scrolls to what it presses
        v.press(&mut app, "update-00.img").unwrap();
        assert_eq!(app.install_confirm(), Some("update-00.img"));
        v.press(&mut app, "Cancel").unwrap();
        v.press(&mut app, "Close").unwrap();
        assert_eq!(app.screen, Screen::Main);
        v.render(&app);
        assert!(!v.visible(&app, "update-00.img"));
        // opened again (Close scrolled it to the end), it starts at the top
        app.screen = Screen::Browse;
        assert!(v.visible(&app, "update-00.img"));
        assert!(!v.visible(&app, "Close"));
    }

    #[test]
    fn a_second_finger_cancels_a_press_the_list_still_holds_back() {
        let (mut v, mut app) = (view(), long_folder(30));
        // the list scrolls, so it holds a press back for a moment: a second finger lands within it
        v.touch(&mut app, Touch::new(0, Phase::Down, 700, 140));
        v.touch(&mut app, Touch::new(1, Phase::Down, 800, 300));
        v.touch(&mut app, Touch::new(0, Phase::Up, 700, 140));
        v.touch(&mut app, Touch::new(1, Phase::Up, 800, 300));
        v.fixed_time.set(v.fixed_time.get().map(|t| t + Duration::from_secs(1)));
        v.render(&app);
        assert_eq!(app.install_confirm(), None, "the held-back press never clicks");
        // and the next finger taps as ever
        v.press(&mut app, "update-01.img").unwrap();
        assert_eq!(app.install_confirm(), Some("update-01.img"));
    }

    #[test]
    fn the_slider_keeps_its_value_when_a_second_finger_cancels_it() {
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::MenuOpen(MenuPage::Display));
        v.touch(&mut app, Touch::new(0, Phase::Down, 834, 124));
        assert_eq!(app.brightness, 50);
        v.touch(&mut app, Touch::new(1, Phase::Down, 600, 400));
        v.touch(&mut app, Touch::new(0, Phase::Move, 900, 124));
        v.touch(&mut app, Touch::new(0, Phase::Up, 900, 124));
        v.touch(&mut app, Touch::new(1, Phase::Up, 600, 400));
        assert_eq!(app.brightness, 50, "kept where it was when the press ended");
        assert_eq!(app.menu_page(), Some(MenuPage::Display));
    }

    #[test]
    fn the_grid_takes_gestures_on_the_main_screen_only() {
        let (v, mut app) = (view(), App::new());
        let mut v = v;
        v.render(&app);
        let a = v.chart_area(&app).expect("the main screen's grid");
        assert!(a.w > 400 && a.h > 100 && a.x + a.w <= W && a.y + a.h <= H, "{a:?}");
        // with the 2ND the trend has less room, and a pinch on its grid still steps the span
        app.run(Action::Second(Some(Function::Acv)));
        v.render(&app);
        let b = v.chart_area(&app).expect("the grid beside the 2ND");
        assert_ne!(a, b);
        let (cx, cy) = (b.x + b.w / 2, b.y + b.h / 2);
        v.touches(&mut app, &[Touch::new(0, Phase::Down, cx - 50, cy)]);
        v.touches(&mut app, &[Touch::new(1, Phase::Down, cx + 50, cy)]);
        for k in 1..=8 {
            let d = 50 + 7 * k;
            v.touches(&mut app, &[Touch::new(0, Phase::Move, cx - d, cy), Touch::new(1, Phase::Move, cx + d, cy)]);
        }
        v.touches(&mut app, &[Touch::new(0, Phase::Up, cx - 106, cy), Touch::new(1, Phase::Up, cx + 106, cy)]);
        assert_eq!(app.trend.span, crate::app::TrendSpan::S10, "two steps shorter");
        // nothing open over it, and the time chart on show
        app.run(Action::MenuOpen(MenuPage::Display));
        assert_eq!(v.chart_area(&app), None);
        app.run(Action::MenuToggle);
        app.trend.hist = true;
        assert_eq!(v.chart_area(&app), None);
    }

    #[test]
    fn the_value_under_the_fingers_stays_under_them() {
        let mut app = scripted_app();
        let mut v = view();
        app.set_input(0.05);
        for _ in 0..50 {
            app.measure();
        }
        app.set_input(0.07);
        for _ in 0..50 {
            app.measure();
        }
        v.render(&app);
        let a = v.chart_area(&app).unwrap();
        let (lo0, hi0) = v.binding.shown_axis().unwrap();
        let last = (a.h - 1) as f64;
        // the fingers about row 60 of the grid, 50 px apart, spread to 125
        let (cx, cy) = (a.x + a.w / 2, a.y + 60);
        let value_at = |(lo, hi): (f64, f64), row: f64| hi - row / last * (hi - lo);
        let before = value_at((lo0, hi0), 60.0);
        v.touches(&mut app, &[Touch::new(0, Phase::Down, cx, cy - 25)]);
        v.touches(&mut app, &[Touch::new(1, Phase::Down, cx, cy + 25)]);
        for k in 1..=10 {
            let d = 25 + 5 * k;
            v.touches(&mut app, &[Touch::new(0, Phase::Move, cx, cy - d), Touch::new(1, Phase::Move, cx, cy + d)]);
        }
        assert_eq!(app.trend.scale, crate::app::TrendScale::Manual);
        let (lo, hi) = app.trend.manual;
        assert!((value_at((lo, hi), 60.0) - before).abs() < (hi0 - lo0) * 1e-9, "{before} moved");
        assert!(hi - lo < hi0 - lo0, "zoomed in: {lo}..{hi} from {lo0}..{hi0}");
        // moved down together 30 px: the value moves down with them
        for k in 1..=6 {
            let y = cy + 5 * k;
            v.touches(&mut app, &[Touch::new(0, Phase::Move, cx, y - 75), Touch::new(1, Phase::Move, cx, y + 75)]);
        }
        let (lo1, hi1) = app.trend.manual;
        assert!((value_at((lo1, hi1), 90.0) - before).abs() < (hi0 - lo0) * 1e-9);
        v.touches(&mut app, &[Touch::new(0, Phase::Up, cx, cy - 45), Touch::new(1, Phase::Up, cx, cy + 105)]);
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
