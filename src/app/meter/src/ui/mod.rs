// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter's screen: the screens of `ui/*.slint`, drawn by Slint's software renderer into a frame of our own
//! (XRGB8888, the display's format) that the meter copies to the display, fed from the [`App`] once per frame (`bind`),
//! with its callbacks turned back into [`Action`]s (`actions`); `layout` says what the lists, menus and screens show
//! and where. No windowing system: the platform below is one window, the panel, and the same platform serves the
//! scripts with time standing still.

mod actions;
mod bar;
mod bench;
mod bind;
mod circuit;
pub(crate) mod fonts;
#[cfg(test)]
mod fuzz;
mod glyphs;
mod help;
mod hist;
mod icons;
pub(crate) mod layout;
mod plot;
mod qr;
mod scale;
mod under;
mod uscurve;
mod wiring;
mod xrgb;

slint::include_modules!();

pub use bench::bench;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use i_slint_core::input::{TouchHistory, TouchPhase};
use i_slint_core::lengths::LogicalPoint;
use i_slint_core::platform::InternalEvent;
use opendm858_render::{Canvas, Rect};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, PhysicalSize, PlatformError};

use crate::app::{Action, App, Screen};
use crate::input::gesture::{Area, ChartGesture, Gestures, Out, Pointer};
use crate::input::touch::{Phase, Touch, REMOTE};
use crate::view::View;
use layout::{H, W};
use xrgb::Xrgb8888;

/// The meter as a Slint platform: one window, the panel. Time is real on the meter; in scripts it is stepped by
/// hand, so two runs draw the same.
struct MeterPlatform {
    window: Rc<MinimalSoftwareWindow>,
    /// a window for the next component made, in place of the meter's: the icons' sheet has its own (`icons`)
    aside: icons::Aside,
    start: Instant,
    fixed_time: Rc<Cell<Option<Duration>>>,
}

impl Platform for MeterPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.aside.borrow_mut().take().unwrap_or_else(|| self.window.clone()))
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
    /// The lines of the frame an item was drawn on in the screen's last drawing (`under::Frame`).
    lines: Vec<bool>,
    fixed_time: Rc<Cell<Option<Duration>>>,
    /// The platform's start, which Slint's time counts from.
    start: Instant,
    /// When the finger the pointer follows was where its step says, on Slint's time: the step's own time, so that a
    /// flick's speed is the finger's however its steps were delivered (`touches`).
    pointer_at: Cell<Option<Duration>>,
    cv: Canvas,
    /// The next frame is drawn whole.
    whole: Cell<bool>,
    /// A frame has been drawn: the first one is whole by itself.
    started: Cell<bool>,
    /// How much of the curtain's sheet the last frame showed.
    reveal_was: Cell<i32>,
    /// The faces the value can be drawn in (`fonts`).
    faces: Vec<String>,
    /// The fingers: one is Slint's pointer, two a gesture on the trend (`crate::input::gesture`).
    gestures: Gestures,
    /// The values' magnification a gesture up and down took hold on: the fingers' spreads scale it.
    zoom_y_from: Option<f64>,
    /// The span, in seconds, a gesture across took hold on: the fingers' distances scale it.
    span_from: Option<f64>,
    /// The panel's fingers that came down on a locked touch screen ([`SlintView::shut_out`]), and the one of them
    /// that holds the curtain's handle.
    shut_out: Vec<u32>,
    holder: Option<u32>,
    /// The finger that has the curtain's sheet by its handle ([`SlintView::pull`]).
    puller: Option<u32>,
    /// The fingers that woke a dimmed screen ([`SlintView::waking`]).
    woken: Vec<u32>,
}

impl SlintView {
    /// The UI on this thread (one per thread: Slint's platform is set once). `scripted`: time stands still unless
    /// the view steps it, and only the bundled value face is loaded (unless `OPEN_DM_FONTS_DIR` names a folder), for
    /// scripts and shots.
    pub fn new(scripted: bool) -> Result<Self, String> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        let fixed_time = Rc::new(Cell::new(scripted.then_some(Duration::ZERO)));
        let aside = icons::Aside::default();
        let start = Instant::now();
        slint::platform::set_platform(Box::new(MeterPlatform {
            window: window.clone(),
            aside: aside.clone(),
            start,
            fixed_time: fixed_time.clone(),
        }))
        .map_err(|e| format!("slint platform: {e:?}"))?;
        let faces = fonts::register(fonts::dir(scripted).as_deref());
        // the icons, drawn once (after the fonts: the keys' symbols have letters)
        let sheet = icons::sheet(&aside)?;
        let ui = MainWindow::new().map_err(|e| format!("slint UI: {e}"))?;
        ui.global::<Meter>().set_icon_sheet(sheet);
        window.set_size(PhysicalSize::new(W as u32, H as u32));
        ui.show().map_err(|e| format!("slint UI: {e}"))?;
        let actions = Rc::new(RefCell::new(Vec::new()));
        let binding = bind::Binding::new(&ui, aside.clone());
        actions::connect(&ui, &binding.tables, &actions);
        Ok(Self {
            window,
            ui,
            binding,
            actions,
            frame: vec![Xrgb8888::default(); (W * H) as usize],
            lines: vec![false; H as usize],
            fixed_time,
            start,
            pointer_at: Cell::new(None),
            cv: Canvas::new(W, H),
            whole: Cell::new(false),
            started: Cell::new(false),
            reveal_was: Cell::new(0),
            faces,
            gestures: Gestures::default(),
            zoom_y_from: None,
            span_from: None,
            shut_out: Vec::new(),
            holder: None,
            puller: None,
            woken: Vec::new(),
        })
    }

    /// The touch lock (the curtain's switch): a finger that comes down on the panel while it is on reaches nothing,
    /// whatever it does until it lifts - also once the screen is unlocked under it. Down on the curtain's handle it
    /// starts the hold that unlocks (`App::watch_curtain` times it), which ends when it leaves the handle or lifts;
    /// down anywhere else the toast says how to unlock. True: the step is not the screen's.
    fn shut_out(&mut self, app: &mut App, t: Touch) -> bool {
        if t.phase == Phase::Down {
            self.shut_out.retain(|id| *id != t.id);
            // (the power menu takes a finger even so: the key that opened it was pressed on purpose)
            if !app.touch_lock || app.power_menu_open() {
                return false;
            }
            self.shut_out.push(t.id);
            if layout::HANDLE.contains(t.x, t.y) {
                self.holder = Some(t.id);
                app.lock_hold = Some(app.clock.now());
            } else {
                app.say(crate::app::LOCKED);
            }
            return true;
        }
        if !self.shut_out.contains(&t.id) {
            return false;
        }
        let lifted = matches!(t.phase, Phase::Up | Phase::Cancel);
        if lifted {
            self.shut_out.retain(|id| *id != t.id);
        }
        if self.holder == Some(t.id) && (lifted || !layout::HANDLE.contains(t.x, t.y)) {
            self.holder = None;
            app.lock_hold = None;
        }
        true
    }

    /// Display > Dim when idle: a finger of the panel that comes down on a dimmed screen only wakes it - it presses
    /// nothing it could not see, whatever it does until it lifts. Every other step of a finger keeps the screen awake
    /// and is the screen's: a finger already down when the screen dimmed moves and lifts as it would, and a browser's
    /// touch - its screen was never dark - acts at once. True: the step is not the screen's.
    fn waking(&mut self, app: &mut App, t: Touch) -> bool {
        if self.woken.contains(&t.id) {
            if matches!(t.phase, Phase::Up | Phase::Cancel) {
                self.woken.retain(|id| *id != t.id);
            }
            return true;
        }
        if app.touched() && t.phase == Phase::Down && t.id < REMOTE {
            self.woken.push(t.id);
            return true;
        }
        false
    }

    /// The curtain's handles: the rail's while the sheet is up, and the sheet's own along its lower edge while any
    /// of it shows. A finger that comes down on one has the sheet, whatever it does until it lifts: the sheet's edge
    /// goes with it, and a tap opens or closes (`app/sheet.rs`). Only with nothing open over the screen, or over the
    /// curtain: a touch there closes that first, like a touch anywhere else. True: the step is not the screen's.
    fn pull(&mut self, app: &mut App, t: Touch) -> bool {
        match t.phase {
            Phase::Down => {
                let reveal = app.curtain_reveal();
                let handle = if reveal > 0 { layout::sheet_handle(reveal) } else { layout::HANDLE };
                let free = matches!(app.overlays().last(), None | Some(crate::app::Overlay::Curtain(_)));
                if self.puller.is_some() || !free || !handle.contains(t.x, t.y) {
                    return false;
                }
                self.puller = Some(t.id);
                app.run(Action::CurtainPullStart(t.y as i16));
            }
            Phase::Move if self.puller == Some(t.id) => app.run(Action::CurtainPull(t.y as i16)),
            Phase::Up | Phase::Cancel if self.puller == Some(t.id) => {
                self.puller = None;
                app.run(Action::CurtainPullEnd(t.phase == Phase::Up));
            }
            _ => return false,
        }
        true
    }

    /// The faces the value can be drawn in: the bundled one first.
    pub fn value_faces(&self) -> Vec<String> {
        self.faces.clone()
    }

    /// Shows `app` and draws what changed since the last frame; returns the rectangles drawn (none: nothing changed).
    /// A whole frame is one drawing; what changed is drawn a part of the screen at a time (`bind::Part`), so the
    /// changes of one part are not merged with another's across the screen between them.
    pub fn render(&mut self, app: &App) -> Vec<Rect> {
        self.render_parts(app, true)
    }

    /// [`Self::render`]; without `section`, the section under the reading stays as it was drawn last (the running
    /// meter gives it its own, slower pace: `View::frame_between`).
    fn render_parts(&mut self, app: &App, section: bool) -> Vec<Rect> {
        // (the curtain all the way down too is one drawing, and so are the frames it gets there and leaves in: it
        // covers the reading and the section, and what changes with it lies inside its own rectangle. On its way,
        // with the screen in sight under it, the parts are drawn apart as ever)
        let reveal = app.curtain_reveal();
        let down = reveal == crate::app::SHEET || self.reveal_was.get() == crate::app::SHEET;
        self.reveal_was.set(reveal);
        if self.whole.get() || !self.started.replace(true) || down {
            self.binding.push(&self.ui, app);
            slint::platform::update_timers_and_animations();
            return self.draw();
        }
        let mut drawn = Vec::new();
        self.binding.push_under(&self.ui, app);
        for part in bind::Part::ALL {
            if part == bind::Part::Rest && !section {
                self.binding.push_over(&self.ui, app);
            } else {
                self.binding.push_part(&self.ui, app, part);
            }
            slint::platform::update_timers_and_animations();
            drawn.extend(self.draw());
        }
        drawn
    }

    /// Draws what changed since the last frame; the rectangles drawn.
    fn draw(&mut self) -> Vec<Rect> {
        let mut drawn = Vec::new();
        // the bar graph's track first. What of it was painted anew goes straight into the frame where the frame
        // shows its band's pixels as they are: no drawing of the screen, which would walk its every item for a
        // column or two of the track. Where an item lies over them, the screen is told to draw the place again (a
        // whole frame draws it with all the rest)
        let whole = self.whole.replace(false);
        // (with the curtain's sheet down over the track there is nothing of it to draw: it is in its band for when
        // the sheet goes up, which draws those lines again)
        let covered = self.binding.bar_covered(self.reveal_was.get());
        if let Some(r) = self.binding.take_bar().filter(|_| !whole && !covered) {
            let band = self.binding.bar_under.borrow();
            if band.bare(r) {
                band.copy(&mut self.frame, W as usize, r);
                drawn.push(r);
            } else {
                drop(band);
                self.binding.redraw_bar(&self.ui, r);
            }
        }
        // the trend's picture likewise - its plot and its labels across the section's band - so a frame of a gesture
        // is one copy of the band and no drawing of the screen (where something lies over it, a cursor's read-out or a
        // list, the screen draws the band's place again)
        if let Some(r) = self.binding.take_chart().filter(|_| !whole) {
            let band = self.binding.under.borrow();
            if band.bare(r) {
                band.copy(&mut self.frame, W as usize, r);
                drawn.push(r);
            } else {
                drop(band);
                self.binding.redraw_chart(&self.ui);
            }
        }
        let (frame, lines, binding) = (&mut self.frame, &mut self.lines, &self.binding);
        self.window.draw_if_needed(|r| {
            if whole {
                r.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            }
            lines.fill(false);
            let boxes: Vec<Rect> = {
                // what the screen has under its items: the frame fills its own background from it
                let (charts, bar) = (binding.under.borrow(), binding.bar_under.borrow());
                let mut frame = under::Frame { px: frame, w: W as usize, under: [&charts, &bar], lines };
                let region = r.render_into_buffer(&mut frame);
                region.iter().map(|(p, s)| Rect::new(p.x, p.y, s.width as i32, s.height as i32)).collect()
            };
            if whole {
                r.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
            }
            // what of the bands the frame shows as they are now: where no item was drawn over them
            binding.bar_under.borrow_mut().drawn(&boxes, lines);
            binding.under.borrow_mut().drawn(&boxes, lines);
            drawn.extend(boxes);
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

    /// The pointer's step, as Slint's touch: its press, move and release - with the step's own time where there is
    /// one, from which a scrolling list takes a flick's speed - and a lift leaves no pointer behind to hover.
    fn pointer(&self, x: i32, y: i32, ev: Pointer) {
        let w = self.window.window();
        let touch = |phase, position| {
            WindowEvent::internal(InternalEvent::Touch {
                id: 0,
                position,
                phase,
                event_time: self.pointer_at.get().map(Into::into),
                history: TouchHistory::default(),
            })
        };
        let position = LogicalPoint::new(x as f32, y as f32);
        match ev {
            Pointer::Down => w.dispatch_event(touch(TouchPhase::Started, position)),
            Pointer::Move => w.dispatch_event(touch(TouchPhase::Moved, position)),
            Pointer::Up => w.dispatch_event(touch(TouchPhase::Ended, position)),
            Pointer::Cancel => {
                // the press goes without a click: Exit drops what holds it (a TouchArea cancels), and the finger ends
                // far off the window, where its release clicks nothing and clears a press a scrolling list still
                // holds back (Slint's cancel is a release where the finger is)
                w.dispatch_event(WindowEvent::PointerExited);
                w.dispatch_event(touch(TouchPhase::Cancelled, LogicalPoint::new(-1000.0, -1000.0)));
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
    /// trend on show (not another view of its section; the trend that stands for a view the function has not).
    fn chart_area(&self, app: &App) -> Option<Area> {
        let trend = app.section_shown() == crate::app::Section::Trend;
        (app.screen == Screen::Main && app.overlays().is_empty() && trend).then(|| Area {
            x: self.ui.get_trend_grid_x().round() as i32,
            y: self.ui.get_trend_grid_y().round() as i32,
            w: self.ui.get_trend_points(),
            h: self.ui.get_trend_rows(),
        })
    }

    /// What two fingers on the trend's grid ask the chart for.
    fn chart_gesture(&mut self, app: &App, c: ChartGesture) {
        let w = self.ui.get_trend_points();
        let action = match c {
            ChartGesture::Start | ChartGesture::End => {
                (self.zoom_y_from, self.span_from) = (None, None);
                None
            }
            ChartGesture::Zoom { s0, s, x } => {
                // from the span on show when the gesture took hold, so the time under the fingers stays there
                let from = *self.span_from.get_or_insert_with(|| app.trend.shown_seconds(&app.chart_at(w)));
                Some(Action::TrendZoom { seconds: from * f64::from(s0) / f64::from(s), x, width: w })
            }
            ChartGesture::Pan { dx } => Some(Action::TrendPan { dx, width: w }),
            ChartGesture::Tap { x } => Some(Action::TrendTap { x, width: w }),
            ChartGesture::Values { s0, s } => {
                // from the magnification when the gesture took hold, twice as far apart twice as much - no further in
                // than the fitted scale's span over the least a scale spans (a count), where it would draw no finer
                let from = *self.zoom_y_from.get_or_insert(app.trend.zoom_y);
                let most =
                    self.binding.fitted_axis().map_or(1.0, |(lo, hi)| ((hi - lo) / bind::trend_min_span(app)).max(1.0));
                Some(Action::TrendValueZoom { zoom: (from * f64::from(s) / f64::from(s0)).min(most) })
            }
        };
        if let Some(a) = action {
            self.actions.borrow_mut().push(a);
        }
    }

    /// Every button on screen, in the order they are drawn, each once (the query finds one under a `visible` binding
    /// twice: as it is and through the binding's wrapper).
    fn buttons(&self) -> Vec<i_slint_backend_testing::ElementHandle> {
        use i_slint_backend_testing::{AccessibleRole, ElementQuery};
        let all = ElementQuery::from_root(&self.ui)
            .match_descendants()
            .match_accessible_role(AccessibleRole::Button)
            .find_all();
        let key = |b: &i_slint_backend_testing::ElementHandle| {
            let (p, s) = (b.absolute_position(), b.size());
            (b.accessible_label(), p.x.to_bits(), p.y.to_bits(), s.width.to_bits(), s.height.to_bits())
        };
        let mut seen = std::collections::HashSet::new();
        all.into_iter().filter(|b| seen.insert(key(b))).collect()
    }

    /// The list that scrolls holding button `el`, and where its room is on screen (top, bottom).
    fn list_holding(&self, el: &i_slint_backend_testing::ElementHandle) -> Option<(bind::List, f32, f32)> {
        use i_slint_backend_testing::{AccessibleRole, ElementQuery};
        let (p, label) = (el.absolute_position(), el.accessible_label());
        bind::List::ALL.into_iter().find_map(|list| {
            let flick =
                ElementQuery::from_root(&self.ui).match_descendants().match_id(list.element_id()).find_first()?;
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
        // on the trend's grid a finger is the chart's: the tap goes the way a finger's does
        if self.chart_area(app).is_some_and(|a| a.contains((x as f32, y as f32))) {
            self.touches(app, &[Touch::new(0, Phase::Down, x, y), Touch::new(0, Phase::Up, x, y)]);
            return;
        }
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
            let on_screen: Vec<String> =
                buttons.iter().filter_map(|b| b.accessible_label()).map(|l| l.to_string()).collect();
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
        // each step at its own time on Slint's: the batch's steps are its age before now - a burst a frame gathered
        // keeps the time between them, where its delivery a millisecond apart read as a flick far faster than the
        // finger
        let now = self.fixed_time.get().unwrap_or_else(|| self.start.elapsed());
        for &t in batch {
            self.pointer_at.set(t.age.map(|a| now.saturating_sub(a)));
            if self.waking(app, t) {
                continue;
            }
            if t.id < REMOTE && self.shut_out(app, t) {
                continue;
            }
            if self.pull(app, t) {
                stale = true;
                continue;
            }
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
        self.pointer_at.set(None);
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

    fn sheet_frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        // between two places on its way the sheet alone is shown anew, with what else is open over the screen: one
        // drawing, of the lines it has or had in sight. Where it comes into sight, gets all the way down or leaves
        // there, the frame is everything's (the parts under it come and go with it)
        let (reveal, was) = (app.curtain_reveal(), self.reveal_was.get());
        let on_its_way = |h: i32| h > 0 && h < crate::app::SHEET;
        if !on_its_way(reveal) || !on_its_way(was) || self.whole.get() {
            return self.frame(app);
        }
        self.reveal_was.set(reveal);
        self.binding.push_over(&self.ui, app);
        slint::platform::update_timers_and_animations();
        let drawn = self.draw();
        (drawn, self.frame_words())
    }

    fn frame_between(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        let drawn = self.render_parts(app, false);
        (drawn, self.frame_words())
    }

    fn bar_frame(&mut self, app: &App) -> (Vec<Rect>, &[u32]) {
        // the first frame of all is a whole one: everything is shown before anything is drawn
        if !self.started.get() {
            return self.frame(app);
        }
        // out of sight - a page in the reading's place, the curtain's sheet all the way down - the bar has no frame
        // of its own: a drawing of the screen for every conversion would walk its items for nothing. The frame
        // that brings the reading back shows it as it is then
        if !bind::Binding::body_in_sight(app) {
            return (Vec::new(), self.frame_words());
        }
        self.binding.push_bar(&self.ui, app);
        // (so it is with the curtain's sheet down over the track: the track is painted into its band, where the
        // screen finds it when the sheet goes up, and nothing is drawn)
        if self.binding.bar_covered(app.curtain_reveal()) {
            self.binding.take_bar();
            return (Vec::new(), self.frame_words());
        }
        let drawn = self.draw();
        (drawn, self.frame_words())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Overlay, Page, Screen, SettingsSection};
    use opendm858_dmm::Function;

    fn view() -> SlintView {
        SlintView::new(true).expect("the Slint UI starts")
    }

    #[test]
    fn a_press_runs_what_the_button_stands_for() {
        let (mut v, mut app) = (view(), App::new());
        v.press(&mut app, "ACV").unwrap();
        assert_eq!(app.meter.settings().function, Function::Acv);
        // MATH: the calculations' list under its button; a pick (on a fixed range) sets it and closes the list
        app.run(Action::Range(1));
        v.press(&mut app, "Math").unwrap();
        assert!(app.list_open(crate::app::ListKind::Math));
        v.press(&mut app, "MAX").unwrap();
        assert_eq!(app.meter.calculation(), opendm858_dmm::core::math::Calculation::Max);
        assert!(!app.list_open(crate::app::ListKind::Math));
        // the stand-in for a screen not drawn yet leads back
        app.run(Action::Screen(Screen::Functions));
        v.press(&mut app, "Back").unwrap();
        assert_eq!(app.screen, Screen::Main);
        let err = v.press(&mut app, "No such button").unwrap_err();
        assert!(err.contains("there are: RUN, SINGLE"), "{err}");
    }

    #[test]
    fn the_power_keys_menu_answers_its_buttons_and_draws_as_a_whole_frame() {
        let (mut v, mut app) = (view(), App::new());
        let mut shift = false;
        // the panel's power key (its press) is the menu's key
        let key = opendm858_hal::dm858::panel::Frame::new(1, opendm858_hal::dm858::panel::key::POWER, 0x0a);
        let a = crate::input::panel::panel_action(&app, key, &mut shift).expect("the power key acts");
        assert!(matches!(a, Action::PowerKey));
        v.render(&app);
        app.run(a);
        // opening and closing it, the frames add up to what a whole frame draws
        for _ in 0..2 {
            let partial = v.canvas(&app).px.clone();
            v.redraw_all();
            assert!(partial == v.canvas(&app).px, "the frames differ from a whole frame ({})", app.overlay_words());
            app.run(Action::PowerMenuCancel);
        }
        app.run(Action::PowerKey);
        v.press(&mut app, "CANCEL").unwrap();
        assert!(!app.power_menu_open());
        app.run(Action::PowerKey);
        v.press(&mut app, "RESTART").unwrap();
        assert!(!app.power_menu_open() && app.toast.contains("Reboot"), "{}", app.toast);
        app.run(Action::PowerKey);
        v.press(&mut app, "SHUT DOWN").unwrap();
        assert!(!app.power_menu_open() && app.toast.contains("Shut down"), "{}", app.toast);
    }

    #[test]
    fn every_screen_in_the_body_has_its_buttons_and_leads_back() {
        let (mut v, mut app) = (view(), App::new());
        for s in [Screen::Functions, Screen::Second] {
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

    /// The brightness slider of Display: its track from 10 px into its four keys' room to 62 px before their end
    /// (1004); its value at `x` on the screen.
    fn slider_value(x: f32) -> u8 {
        let (x0, x1) = (1004.0 - layout::W4 + 10.0, 1004.0 - 62.0);
        ((x - x0) * 100.0 / (x1 - x0)).round().clamp(0.0, 100.0) as u8
    }

    /// The slider's row: Display's first, under its group's title (18 px and 8 under it) and its card's padding, the
    /// middle of its 56 px.
    const SLIDER_Y: i32 = 46 + 26 + 8 + 28;

    #[test]
    fn the_brightness_follows_the_finger_and_stays_where_it_lifts() {
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Display)));
        // the row's name is no slider
        v.tap(&mut app, 400, SLIDER_Y);
        assert_eq!(app.brightness, 100);
        assert_eq!(app.toast, format!("no control at 400,{SLIDER_Y}"));
        v.touch(&mut app, Touch::new(0, Phase::Down, 707, SLIDER_Y));
        assert_eq!(app.brightness, slider_value(707.0));
        assert_eq!(app.brightness, 10);
        v.touch(&mut app, Touch::new(0, Phase::Move, 811, SLIDER_Y));
        assert_eq!(app.brightness, 50);
        // past the end of the track: the most there is
        v.touch(&mut app, Touch::new(0, Phase::Move, 1000, SLIDER_Y + 6));
        assert_eq!(app.brightness, 100);
        v.touch(&mut app, Touch::new(0, Phase::Up, 920, SLIDER_Y + 6));
        assert_eq!(app.brightness, slider_value(920.0));
        assert_eq!(app.settings_page(), Some(Page::section(SettingsSection::Display)));
    }

    #[test]
    fn the_keyboard_types_into_its_field() {
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Measurement)));
        // the limits do nothing while the test is off
        v.press(&mut app, "Low limit").unwrap();
        assert!(app.keyboard().is_none());
        v.press(&mut app, "Test the reading").unwrap();
        v.press(&mut app, "Low limit").unwrap();
        assert!(app.keyboard().is_some());
        // the settings stay under the keyboard; a touch beside it lets it go
        v.tap(&mut app, 120, 128);
        assert!(app.keyboard().is_none());
        assert_eq!(app.settings_page(), Some(Page::section(SettingsSection::Measurement)));
        // the first key replaces what stood there; a unit's key picks the unit
        v.press(&mut app, "Low limit").unwrap();
        for key in ["1", "Point", "5", "mV", "OK"] {
            v.press(&mut app, key).unwrap();
        }
        assert!(app.keyboard().is_none());
        assert!((app.meter.limits().lo - 0.0015).abs() < 1e-12, "{}", app.meter.limits().lo);
        assert_eq!(app.settings_page(), Some(Page::section(SettingsSection::Measurement)));
    }

    /// A folder of the temp dir as the USB stick, with `files` in it: each `name` written `ago` seconds back.
    fn stick_with(tag: &str, files: &[(String, u64)]) -> App {
        let root = std::env::temp_dir().join(format!("opendm858-ui-stick-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for (name, ago) in files {
            let p = root.join(name);
            std::fs::write(&p, b"update").unwrap();
            let t = std::time::SystemTime::now() - Duration::from_secs(*ago);
            std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        }
        let mut app = App::new();
        app.usb
            .put(Some(crate::app::Stick { root, name: "KINGSTON".into(), free: 14_200_000_000, total: 16_000_000_000 }))
            .unwrap();
        app.run(crate::app::Action::FilesOpen);
        app
    }

    #[test]
    fn an_update_on_the_stick_asks_before_it_installs() {
        let mut v = view();
        let mut app = stick_with("install", &[("OpenDM858Update.GEL".into(), 5)]);
        v.press(&mut app, "OpenDM858Update.GEL").unwrap();
        assert_eq!(app.files_view.target.as_deref(), Some("OpenDM858Update.GEL"), "its menu");
        v.press(&mut app, "Install").unwrap();
        assert_eq!(app.install_confirm(), Some("OpenDM858Update.GEL"));
        // only Install and Cancel act while it asks, over the settings; a tap beside them is taken without a word
        v.tap(&mut app, 700, 160);
        assert_eq!(app.install_confirm(), Some("OpenDM858Update.GEL"));
        assert!(app.toast.is_empty(), "{}", app.toast);
        v.press(&mut app, "Cancel").unwrap();
        assert_eq!(app.install_confirm(), None);
        assert!(app.settings_page().is_some(), "back on the stick's files");
        v.press(&mut app, "Close").unwrap();
        assert!(app.settings_page().is_none());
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

    /// The Limits tab: Off with no counts while the test is off; its switch and limits are the settings' rows, pressed
    /// where they stand. On, the lamp outlined while a verdict settles and filled once it has held for the steady
    /// time - a part judged, counted by the side it failed on, with the passed share; why in the reading's unit; the
    /// window ruler's needle, or the end it is past, and the parts' spread; the parts on the tab row, which CLEAR
    /// starts over; and the verdict's dot on the tab's name from the trend.
    #[test]
    fn the_limits_tab_judges_parts_and_holds_the_test() {
        use crate::app::{Clock, CoreMeter, Section, SIM_INPUT};
        use slint::Model;
        // the simulated clock: a frame's time a measurement, so a verdict holds in frames
        let mut app = App::start(
            CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Ideal, SIM_INPUT),
            None,
            Clock::sim(Duration::from_millis(100)),
        );
        let mut v = view();
        let lamp = |v: &SlintView| {
            let g = v.ui.global::<Meter>();
            (g.get_limit_word().to_string(), g.get_limit_lamp(), g.get_limit_state())
        };
        let why = |v: &SlintView| v.ui.global::<Meter>().get_limit_why().to_string();
        let cells = |v: &SlintView| {
            let c = v.ui.global::<Meter>().get_limit_cells();
            c.iter().map(|c| format!("{} {}", c.value, c.unit).trim().to_string()).collect::<Vec<_>>()
        };
        // a part on the probes for two seconds, past the steady second
        let part = |app: &mut App, v: &mut SlintView, input: f64| {
            app.set_input(input);
            for _ in 0..20 {
                app.measure();
            }
            v.render(app);
        };
        app.set_input(0.25);
        app.run(Action::Section(Section::Limits));
        app.settle();
        v.render(&app);
        assert_eq!(lamp(&v), ("Off".to_string(), 0, 0));
        assert_eq!(cells(&v), ["---", "---", "---"]);
        // the test on its own row (its limits 0 V to 1 V): PASS outlined while it settles, then filled - one part
        v.press(&mut app, "Limit test").unwrap();
        assert!(app.meter.limits().on);
        app.settle();
        v.render(&app);
        assert_eq!(lamp(&v), ("PASS".to_string(), 1, 1));
        assert!(why(&v).ends_with(" V inside the low limit") && why(&v).starts_with("0.25"), "{}", why(&v));
        part(&mut app, &mut v, 0.25);
        assert_eq!(lamp(&v), ("PASS".to_string(), 3, 1));
        assert_eq!(cells(&v), ["1 100.0 %", "0", "0"]);
        // one over the high limit, one good, one under the low limit: each its own part
        part(&mut app, &mut v, 1.2);
        assert_eq!(lamp(&v), ("FAIL".to_string(), 4, 2));
        assert!(why(&v).ends_with(" V over the high limit"), "{}", why(&v));
        // the ruler: the window in its middle two thirds, the reading (1.2 V) inside its right end
        let r = v.ui.global::<Meter>().get_limit_ruler();
        assert!((r.lo - 1.0 / 6.0).abs() < 1e-6 && (r.hi - 5.0 / 6.0).abs() < 1e-6, "{r:?}");
        assert!(r.needle_on && (r.needle - 1.45 / 1.5).abs() < 1e-3 && r.pin == 0, "{r:?}");
        part(&mut app, &mut v, 0.5);
        part(&mut app, &mut v, -0.5);
        assert_eq!(cells(&v), ["2 50.0 %", "1", "1"]);
        // past the ruler's left end: no needle, the arrow; the spread from the lowest part (held to the ruler) on
        let r = v.ui.global::<Meter>().get_limit_ruler();
        assert_eq!((r.needle_on, r.pin), (false, -1));
        assert!(r.spread_on && r.spread_from == 0.0 && (r.spread_to - 1.45 / 1.5).abs() < 1e-3, "{r:?}");
        // the tab row counts the parts
        assert!(v.ui.global::<Meter>().get_section_count().starts_with("4 parts in"));
        // the trend on show: the verdict stays in the state the tab's dot is drawn from
        app.run(Action::Section(Section::Trend));
        v.render(&app);
        assert_eq!(lamp(&v).2, 2);
        assert!(v.visible(&app, "Limits"), "the tab, with its dot");
        // CLEAR starts the parts over with the readings
        app.run(Action::TrendClear);
        app.measure();
        assert_eq!(app.limit.parts.total(), 0);
    }

    /// The limits and the value they judge are drawn only where they belong: in decibels they are not on the bar, whose
    /// scale is volts, and an overload, which nothing judges, is nowhere on the ruler.
    #[test]
    fn the_limits_are_drawn_on_their_own_scale_only() {
        use crate::app::Section;
        use opendm858_dmm::Calculation;
        let (mut v, mut app) = (view(), App::new());
        app.set_input(0.5);
        app.run(Action::Range(1));
        app.run(Action::Section(Section::Limits));
        app.run(Action::LimitToggle);
        // what the frame says: the limits on the bar, the row of their values over it, the needle or an arrow
        let mut shown = |app: &mut App| {
            (0..12).for_each(|_| app.measure());
            v.render(app);
            let g = v.ui.global::<Meter>();
            let r = g.get_limit_ruler();
            ((g.get_bar_lo().shown, g.get_bar_hi().shown, g.get_bar_labels()), (r.needle_on, r.pin))
        };
        assert_eq!(shown(&mut app), ((true, true, true), (true, 0)), "0.5 V between 0 V and 1 V");
        app.run(Action::Calc(Calculation::Dbm));
        assert_eq!(shown(&mut app), ((false, false, false), (false, -1)), "-3.8 dBm under 0 dBm to 1 dBm");
        assert!(app.bar.is_some_and(|b| (b.value - 0.5).abs() < 0.01), "the bar in volts still: {:?}", app.bar);
        app.run(Action::Calc(Calculation::None));
        app.run(Action::Range(0));
        assert_eq!(shown(&mut app), ((true, true, true), (false, 0)), "over the 100 mV range");
    }

    /// The statistics, grouped: where the readings are, how far they spread, how they came. The readings' own values
    /// carry a figure space for the place more the average and the deviation have; under the highest and the lowest
    /// when they came; the readings left out only while there are any.
    #[test]
    fn the_statistics_line_up_and_say_when() {
        use crate::app::{Clock, CoreMeter, Section, SIM_INPUT};
        use slint::Model;
        let mut app = App::start(
            CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Ideal, SIM_INPUT),
            None,
            Clock::sim(Duration::from_millis(100)),
        );
        let mut v = view();
        app.run(Action::Section(Section::Statistics));
        for input in [0.25, 0.75, 0.5] {
            app.set_input(input);
            for _ in 0..10 {
                app.measure();
            }
        }
        v.render(&app);
        let cells: Vec<_> = v.ui.global::<Meter>().get_stat_cells().iter().collect();
        let names: Vec<_> = cells.iter().map(|c| c.name.to_string()).collect();
        assert_eq!(names, ["Max", "Average", "Min", "Peak to peak", "Std deviation", "", "Drift", "Rate", ""]);
        let (max, avg) = (cells[0].value.to_string(), cells[1].value.to_string());
        assert!(max.ends_with('\u{2007}'), "{max:?}");
        // the points line up: as many characters after the point, the figure space for the place more
        let after = |t: &str| t.split('.').nth(1).map(|f| f.chars().count());
        assert_eq!(after(&max), after(&avg), "{max:?} {avg:?}");
        assert!(cells[0].note.starts_with("at 0:0") && cells[2].note.starts_with("at 0:0"), "{:?}", cells[2].note);
        assert_eq!(cells[1].note, "");
        // an overload: left out, said so
        app.set_input(2000.0);
        for _ in 0..10 {
            app.measure();
        }
        v.render(&app);
        let left = v.ui.global::<Meter>().get_stat_cells().row_data(8).unwrap();
        assert_eq!(left.name, "Left out");
        assert!(left.unit == "overload" || left.unit == "overloads", "{left:?}");
    }

    /// A flick on the settings' Calibration section, 80 px up at 1000 px/s - a step every 8 ms, the lift 8 ms after
    /// the last - read as the panel's steps reach the meter: the press alone, then its moves in batches a 35 ms frame
    /// apart; `timed`, each step with its age, else at its delivery, a millisecond after the one before. How far the
    /// list went when it came to rest.
    fn flick(v: &mut SlintView, app: &mut App, timed: bool) -> f32 {
        let list = bind::List::Settings;
        list.set_scroll(&v.ui, 0.0);
        v.render(app);
        let later =
            |v: &SlintView, ms: u64| v.fixed_time.set(v.fixed_time.get().map(|t| t + Duration::from_millis(ms)));
        v.touches(app, &[Touch { age: timed.then_some(Duration::ZERO), ..Touch::new(0, Phase::Down, 640, 450) }]);
        let mut steps: Vec<(u64, Touch)> =
            (1..=10).map(|k| (8 * k, Touch::new(0, Phase::Move, 640, 450 - 8 * k as i32))).collect();
        steps.push((88, Touch::new(0, Phase::Up, 640, 370)));
        // (a frame apart, the clock moving on from wherever it is: a scripted press steps it a second)
        for at in [35u64, 70, 105] {
            let batch: Vec<Touch> = steps
                .iter()
                .filter(|(ms, _)| *ms <= at && *ms + 35 > at)
                .map(|&(ms, t)| Touch { age: timed.then(|| Duration::from_millis(at - ms)), ..t })
                .collect();
            later(v, 35);
            if timed {
                v.touches(app, &batch);
            } else {
                for t in batch {
                    v.touch(app, t);
                    later(v, 1);
                }
            }
            v.render(app);
        }
        for _ in 0..300 {
            later(v, 16);
            v.render(app);
        }
        -list.scroll(&v.ui)
    }

    /// The settings glide after a flick as far as the finger was fast: 1000 px/s carries the Measurement section
    /// (a long one) about as far as Android's fling does (some 200 px past the 80 the finger drew), wherever the
    /// frame's batches fall. Timed by their delivery the same steps read as 8000 px/s - what flung the list to its end
    /// on the meter.
    #[test]
    fn a_flick_glides_as_far_as_the_finger_was_fast() {
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Measurement)));
        let timed = flick(&mut v, &mut app, true);
        let delivered = flick(&mut v, &mut app, false);
        assert!((150.0..450.0).contains(&timed), "{timed} px");
        assert!(delivered > 3.0 * timed, "{delivered} px");
    }

    /// The USB stick's Files on a folder of `n` update files, the first the newest (on top).
    fn long_folder(n: usize) -> App {
        stick_with(
            &format!("long{n}"),
            &(0..n).map(|i| (format!("update-{i:02}.gel"), 60 + i as u64)).collect::<Vec<_>>(),
        )
    }

    fn on_page(app: &App) -> Option<crate::app::settings::Sub> {
        app.settings_page().and_then(|p| p.sub)
    }

    #[test]
    fn a_long_folder_scrolls_and_a_drag_through_it_opens_nothing() {
        use crate::app::settings::Sub;
        let (mut v, mut app) = (view(), long_folder(30));
        // a file a row: the last ones are below the room
        assert!(v.visible(&app, "update-00.gel"));
        assert!(!v.visible(&app, "update-29.gel"));
        // a finger dragged up through the entries scrolls them, and opens nothing
        finger_drag(&mut v, &mut app, (700, 400), 150);
        assert_eq!(on_page(&app), Some(Sub::Files));
        assert!(!v.visible(&app, "update-00.gel"), "the first rows went up out of the room");
        // a tap on an entry in a list that scrolls still opens it (the press held back, then let go with the lift)
        v.press(&mut app, "update-29.gel").unwrap();
        assert_eq!((on_page(&app), app.files_view.target.as_deref()), (Some(Sub::Files), Some("update-29.gel")));
        // (its menu again: shut)
        v.press(&mut app, "update-29.gel: menu").unwrap();
        assert!(!app.list_open(crate::app::ListKind::FileMenu));
        // press scrolls to what it presses
        v.press(&mut app, "update-00.gel").unwrap();
        assert_eq!(app.files_view.target.as_deref(), Some("update-00.gel"));
        // (a touch outside an open menu only shuts it: shut, then CLOSE)
        v.press(&mut app, "update-00.gel: menu").unwrap();
        v.press(&mut app, "Close").unwrap();
        assert!(app.settings_page().is_none());
        // opened again, it starts at the top
        app.run(crate::app::Action::FilesOpen);
        assert!(v.visible(&app, "update-00.gel"));
        assert!(!v.visible(&app, "update-29.gel"));
    }

    #[test]
    fn a_second_finger_cancels_a_press_the_list_still_holds_back() {
        use crate::app::settings::Sub;
        let (mut v, mut app) = (view(), long_folder(30));
        v.render(&app);
        // the list scrolls, so it holds a press back for a moment: a second finger lands within it
        v.touch(&mut app, Touch::new(0, Phase::Down, 700, 230));
        v.touch(&mut app, Touch::new(1, Phase::Down, 800, 400));
        v.touch(&mut app, Touch::new(0, Phase::Up, 700, 230));
        v.touch(&mut app, Touch::new(1, Phase::Up, 800, 400));
        v.fixed_time.set(v.fixed_time.get().map(|t| t + Duration::from_secs(1)));
        v.render(&app);
        assert_eq!(on_page(&app), Some(Sub::Files), "the held-back press never clicks");
        // and the next finger taps as ever
        v.press(&mut app, "update-01.gel").unwrap();
        assert_eq!(app.files_view.target.as_deref(), Some("update-01.gel"));
    }

    #[test]
    fn the_slider_keeps_its_value_when_a_second_finger_cancels_it() {
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Display)));
        v.touch(&mut app, Touch::new(0, Phase::Down, 811, SLIDER_Y));
        assert_eq!(app.brightness, 50);
        v.touch(&mut app, Touch::new(1, Phase::Down, 600, 400));
        v.touch(&mut app, Touch::new(0, Phase::Move, 900, SLIDER_Y));
        v.touch(&mut app, Touch::new(0, Phase::Up, 900, SLIDER_Y));
        v.touch(&mut app, Touch::new(1, Phase::Up, 600, 400));
        assert_eq!(app.brightness, 50, "kept where it was when the press ended");
        assert_eq!(app.settings_page(), Some(Page::section(SettingsSection::Display)));
    }

    #[test]
    fn the_trend_takes_gestures_while_it_is_on_show() {
        let (v, mut app) = (view(), App::new());
        let mut v = v;
        v.render(&app);
        let a = v.chart_area(&app).expect("the trend's plot");
        // (the limit test off: the reading card 217 px tall, the plot 25 px higher and taller than with its row)
        assert_eq!((a.x, a.y, a.w, a.h), (70, 328, 858, 160), "the plot of the section's frame");
        // a pinch across it steps the span
        let (cx, cy) = (a.x + a.w / 2, a.y + a.h / 2);
        v.touches(&mut app, &[Touch::new(0, Phase::Down, cx - 50, cy)]);
        v.touches(&mut app, &[Touch::new(1, Phase::Down, cx + 50, cy)]);
        for k in 1..=8 {
            let d = 50 + 7 * k;
            v.touches(&mut app, &[Touch::new(0, Phase::Move, cx - d, cy), Touch::new(1, Phase::Move, cx + d, cy)]);
        }
        v.touches(&mut app, &[Touch::new(0, Phase::Up, cx - 106, cy), Touch::new(1, Phase::Up, cx + 106, cy)]);
        // it took hold 128 px apart (past the slop), and they ended 212 apart: the minute by 128/212, live
        let s = app.trend.seconds().unwrap();
        assert!((s / (60.0 * 128.0 / 212.0) - 1.0).abs() < 0.012 && !app.trend.is_paused(), "{s}");
        // nothing open over it, and no other view of the section in its place
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Display)));
        assert_eq!(v.chart_area(&app), None);
        app.run(Action::SettingsToggle);
        assert!(v.chart_area(&app).is_some());
        for section in [crate::app::Section::Histogram, crate::app::Section::Statistics, crate::app::Section::Second] {
            app.run(Action::Section(section));
            assert_eq!(v.chart_area(&app), None, "{section:?}");
        }
        // the energy's view, picked: the trend stands for it outside the power functions, and takes the gestures
        app.run(Action::Section(crate::app::Section::Energy));
        assert!(v.chart_area(&app).is_some(), "DC volts: the trend in the energy's place");
        app.run(Action::Key(opendm858_dmm::Function::DcPower));
        assert_eq!(v.chart_area(&app), None, "DC power: the energy");
        app.run(Action::Key(opendm858_dmm::Function::Dcv));
        app.run(Action::Section(crate::app::Section::Trend));
        assert!(v.chart_area(&app).is_some());
    }

    #[test]
    fn a_pinch_up_and_down_magnifies_the_values_about_the_readings_average() {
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
        // the fingers about row 60 of the grid, 50 px apart up and down, spread to 150
        let (cx, cy) = (a.x + a.w / 2, a.y + 60);
        v.touches(&mut app, &[Touch::new(0, Phase::Down, cx, cy - 25)]);
        v.touches(&mut app, &[Touch::new(1, Phase::Down, cx, cy + 25)]);
        for k in 1..=10 {
            let d = 25 + 5 * k;
            v.touches(&mut app, &[Touch::new(0, Phase::Move, cx, cy - d), Touch::new(1, Phase::Move, cx, cy + d)]);
        }
        // it joined past the slop, 70 px apart: the values magnified 150/70 about the average of the readings on
        // show (half at 50 mV, half at 70), the scale still automatic
        v.render(&app);
        assert_eq!(app.trend.scale, crate::app::TrendScale::Auto);
        assert!((app.trend.zoom_y - 150.0 / 70.0).abs() < 1e-9, "{}", app.trend.zoom_y);
        let (fit, shown) = (v.binding.fitted_axis().unwrap(), v.binding.shown_axis().unwrap());
        let mid = |(lo, hi): (f64, f64)| (lo + hi) / 2.0;
        let span = |(lo, hi): (f64, f64)| hi - lo;
        let (cols, _, _) = v.binding.trend_columns();
        let average = cols.iter().map(|c| c.sum).sum::<f64>() / cols.iter().map(|c| f64::from(c.n)).sum::<f64>();
        assert!(
            average > 0.055 && average < 0.065 && (mid(shown) - average).abs() < 1e-9,
            "about {average}: {shown:?}"
        );
        assert!((span(shown) / span(fit) - 70.0 / 150.0).abs() < 1e-9, "magnified: {shown:?} of {fit:?}");
        // moved down together 30 px: nothing pans
        for k in 1..=6 {
            let y = cy + 5 * k;
            v.touches(&mut app, &[Touch::new(0, Phase::Move, cx, y - 75), Touch::new(1, Phase::Move, cx, y + 75)]);
        }
        v.render(&app);
        assert_eq!(v.binding.shown_axis(), Some(shown));
        v.touches(&mut app, &[Touch::new(0, Phase::Up, cx, cy - 45), Touch::new(1, Phase::Up, cx, cy + 105)]);
        // and a double tap shows the fitted scale again
        app.run(Action::TrendTap { x: 100, width: a.w });
        app.run(Action::TrendTap { x: 100, width: a.w });
        v.render(&app);
        assert_eq!((app.trend.zoom_y, v.binding.shown_axis()), (1.0, v.binding.fitted_axis()));
    }

    #[test]
    fn a_pinch_on_a_slant_zooms_the_span_and_the_values_at_once() {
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
        // two fingers on a line 45 degrees from across about row 60 of the grid, 50 px apart each way, spread to 150
        let (cx, cy) = (a.x + a.w / 2, a.y + 60);
        v.touches(&mut app, &[Touch::new(0, Phase::Down, cx - 25, cy - 25)]);
        v.touches(&mut app, &[Touch::new(1, Phase::Down, cx + 25, cy + 25)]);
        for k in 1..=10 {
            let h = 25 + 5 * k;
            v.touches(
                &mut app,
                &[Touch::new(0, Phase::Move, cx - h, cy - h), Touch::new(1, Phase::Move, cx + h, cy + h)],
            );
        }
        // across, from 70 px (where it took hold) to 150: the minute by 70/150, still live
        let s = app.trend.seconds().unwrap();
        assert!((s / (60.0 * 70.0 / 150.0) - 1.0).abs() < 0.012 && !app.trend.is_paused(), "{s}");
        // up and down as much: the values magnified about the readings' average, the scale still automatic
        v.render(&app);
        assert_eq!(app.trend.scale, crate::app::TrendScale::Auto);
        assert!((app.trend.zoom_y - 150.0 / 70.0).abs() < 1e-9, "{}", app.trend.zoom_y);
        let (fit, shown) = (v.binding.fitted_axis().unwrap(), v.binding.shown_axis().unwrap());
        let (cols, _, _) = v.binding.trend_columns();
        let average = cols.iter().map(|c| c.sum).sum::<f64>() / cols.iter().map(|c| f64::from(c.n)).sum::<f64>();
        assert!(((shown.0 + shown.1) / 2.0 - average).abs() < 1e-9, "about {average}: {shown:?}");
        assert!(((shown.1 - shown.0) / (fit.1 - fit.0) - 70.0 / 150.0).abs() < 1e-9, "{shown:?} of {fit:?}");
        v.touches(&mut app, &[Touch::new(0, Phase::Up, cx - 75, cy - 75), Touch::new(1, Phase::Up, cx + 75, cy + 75)]);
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
        // the same shape, other digits: the unit and the unchanged digits stay (the section under the card, which takes
        // every reading as it comes, redraws apart)
        app.set_input(0.0517);
        app.measure();
        // (the limit test off: the card 217 px tall, the section's tab row from 266)
        let in_section = |r: &&crate::ui::Rect| r.y >= 266 && r.y + r.h <= 525;
        let rects = v.render(&app);
        let area: i32 = rects.iter().filter(|r| !in_section(r)).map(|r| r.w * r.h).sum();
        // and the section takes its own, not the screen up to the digits
        assert!(rects.iter().all(|r| in_section(&r) || r.y + r.h <= 266), "{rects:?}");
        assert!(area > 0 && area < 60_000, "a new last digit redraws {area} px");
    }

    #[test]
    fn a_move_of_the_bar_redraws_where_it_moved() {
        // the bar's own frames, between the readings: the fill's end moves, and what is drawn is the columns it moved
        // over, not the fill from zero; a conversion that leaves the end on its pixel draws nothing
        let (mut v, mut app) = (view(), App::new());
        let bar = bar_at;
        bar(&mut app, 0.0850);
        v.render(&app);
        let area = |r: &[Rect]| r.iter().map(|r| r.w * r.h).sum::<i32>();
        // 100 mV, 140 mV each way: 0.28 mV a pixel
        bar(&mut app, 0.0851);
        assert!(v.bar_frame(&app).0.is_empty(), "a tenth of a millivolt is not a pixel of the bar");
        bar(&mut app, 0.0860);
        let rects = v.bar_frame(&app).0;
        // (the limit test off: the track's rows from 200, with no limits' row over the bar)
        assert_eq!(rects, [Rect::new(20 + 791, 200, 3, 18)], "a millivolt: three columns of the track's rows");
        // across the zero: from the one end to the other, and still not the track
        bar(&mut app, -0.0910);
        let rects = v.bar_frame(&app).0;
        assert!(area(&rects) <= 984 * 18 && rects.iter().all(|r| r.h == 18), "{rects:?}");
        // the frames leave what a whole frame draws
        for value in [0.05, -0.03, 0.119, 0.0, -0.2, 0.0004] {
            bar(&mut app, value);
            v.bar_frame(&app);
            let partial = v.canvas(&app).px.clone();
            v.redraw_all();
            assert!(partial == v.canvas(&app).px, "the bar at {value}: the frames differ from a whole frame");
        }
    }

    /// A conversion for the bar: DC volts on the 100 mV range, whose track is 0.28 mV a pixel from -140 to 140 mV.
    fn bar_at(app: &mut App, value: f64) {
        app.bar = Some(opendm858_dmm::core::bar::Bar { function: Function::Dcv, value, overload: false, range: 0 });
    }

    #[test]
    fn the_bars_track_is_drawn_as_the_screen_drew_it() {
        // the track is pixels of ours under the screen's items (bar.rs): the card's colour about it, what the range
        // shows past the data sheet's span at both ends (a darker shade), the span, the fill from the zero in the
        // middle, the limits' lines
        let (mut v, mut app) = (view(), App::new());
        bar_at(&mut app, 0.0600);
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { on: true, lo: -0.03, hi: 0.09 });
        v.render(&app);
        let t = app.theme;
        let px = |v: &SlintView, x: usize, y: usize| v.frame_words()[y * W as usize + x];
        let mix = |a: u32, b: u32, f: f32| {
            let c = |v: u32| slint::Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8);
            let m = c(a).mix(&c(b), f);
            (m.red() as u32) << 16 | (m.green() as u32) << 8 | m.blue() as u32
        };
        // the track's rows are 225 to 242, its columns 20 to 1003: 492 of them to the zero and 140 mV, 422 to the
        // data sheet's 120 mV
        let past = mix(t.unlit, t.panel, 0.45);
        for y in [225, 242] {
            assert_eq!(px(&v, 19, y), t.panel, "the card, left of the track");
            assert_eq!(px(&v, 1004, y), t.panel, "and right of it");
            assert_eq!(px(&v, 20, y), past, "past the data sheet's span, what the range shows to -140 mV");
            assert_eq!(px(&v, 20 + 69, y), past);
            assert_eq!(px(&v, 20 + 70, y), t.unlit, "the span, from -120 mV");
            assert_eq!(px(&v, 20 + 491, y), t.unlit, "up to the zero");
            assert_eq!(px(&v, 20 + 492, y), t.bar_fill, "the fill, from the zero");
            assert_eq!(px(&v, 20 + 702, y), t.bar_fill, "to 60 mV");
            assert_eq!(px(&v, 20 + 703, y), t.unlit);
            assert_eq!(px(&v, 20 + 913, y), t.unlit, "the span, to 120 mV");
            assert_eq!(px(&v, 20 + 914, y), past);
            assert_eq!(px(&v, 1003, y), past, "to 140 mV");
        }
        for x in [20, 500, 1003] {
            assert_eq!((px(&v, x, 224), px(&v, x, 243)), (t.panel, t.panel), "the card over and under the track");
        }
        // the limits: a line of two columns in a cut of four, three rows past the track either way
        for (value, column) in [(-0.03, 387), (0.09, 808)] {
            for y in [222, 230, 245] {
                let line: Vec<u32> = (column - 3..column + 3).map(|c| px(&v, 20 + c, y)).collect();
                let beside = |c: usize| if (225..243).contains(&y) { px(&v, 20 + c, 228) } else { t.panel };
                assert_eq!(
                    line,
                    [beside(column - 3), t.panel, t.limit, t.limit, t.panel, beside(column + 2)],
                    "{value} V, row {y}"
                );
            }
            // (under it the scale's ticks begin)
            assert!(px(&v, 20 + column, 221) == t.panel && px(&v, 20 + column, 246) != t.limit, "no further");
        }
        // a limit failed: the fill a quieter red; an overload: the danger colour over the whole track
        bar_at(&mut app, 0.1000);
        app.limit.pass = Some(false);
        v.bar_frame(&app);
        assert_eq!(px(&v, 20 + 600, 230), mix(t.fail, t.unlit, 0.72));
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { on: false, ..app.meter.limits() });
        // past the data sheet's span, short of what the range shows: the fill orange
        bar_at(&mut app, 0.1300);
        v.bar_frame(&app);
        assert_eq!(px(&v, 20 + 930, 230), t.warn, "130 mV: orange");
        app.bar = app.bar.map(|b| opendm858_dmm::core::bar::Bar { overload: true, ..b });
        v.bar_frame(&app);
        assert!((0..984).all(|c| px(&v, 20 + c, 230) == t.danger), "from end to end");
        assert_eq!(px(&v, 19, 230), t.panel);
        // a function without a range to fill has no bar: the card's colour where the track was
        app.run(Action::Function(Function::Freq));
        v.render(&app);
        assert!((4..1020).all(|x| px(&v, x, 225) == t.panel && px(&v, x, 242) == t.panel));
    }

    #[test]
    fn a_move_of_the_bar_under_nothing_is_no_drawing_of_the_screen() {
        // the frame shows the track's pixels as they are wherever no item lies over them: a move there is copied
        // into it, and the screen - which would walk its every item to draw a column or two - is not asked. Under a
        // list or the menu's shade the screen draws the place again, with what lies there
        let (mut v, mut app) = (view(), App::new());
        bar_at(&mut app, -0.0600);
        v.render(&app);
        // whether the screen was told to draw a part of the track again: the mark's colour is another one each time
        let told = |v: &SlintView| v.ui.global::<Meter>().get_bar_drawn();
        fn whole(v: &mut SlintView, app: &App, what: &str) {
            let partial = v.frame_words().to_vec();
            v.redraw_all();
            assert!(partial == v.canvas(app).px, "{what}: the frames differ from a whole frame");
        }
        let mark = told(&v);
        bar_at(&mut app, -0.0650);
        // 5 mV: the seventeen columns from 264 to 280 (the limit test off: the track's rows from 200)
        assert_eq!(v.bar_frame(&app).0, [Rect::new(20 + 264, 200, 17, 18)]);
        assert_eq!(told(&v), mark, "copied: the screen drew nothing");
        whole(&mut v, &app, "copied");
        // the range's list hangs from its button over the track's columns 197 to 294, the fill's end among them
        app.run(Action::RangeDropdown);
        v.render(&app);
        let mark = told(&v);
        bar_at(&mut app, -0.0600);
        let rects = v.bar_frame(&app).0;
        assert!(!rects.is_empty() && told(&v) != mark, "under the list: the screen's to draw, {rects:?}");
        whole(&mut v, &app, "under the list");
        // beside the list, and across its edge: whichever way, what a whole frame draws (the frame knows the lines
        // an item was drawn on, not where on them: a line with the list on it is the screen's from end to end)
        for value in [0.0, 0.0500, -0.0600, 0.1100, -0.0450] {
            bar_at(&mut app, value);
            v.bar_frame(&app);
            whole(&mut v, &app, "beside the list");
        }
        // the list closed: bare again from end to end
        app.run(Action::RangeDropdown);
        v.render(&app);
        bar_at(&mut app, -0.0600);
        v.bar_frame(&app);
        let mark = told(&v);
        bar_at(&mut app, -0.0650);
        assert_eq!(v.bar_frame(&app).0, [Rect::new(20 + 264, 200, 17, 18)]);
        assert_eq!(told(&v), mark, "the list is gone: copied");
        whole(&mut v, &app, "after the list");
        // the settings take the whole screen: the bar is out of sight, and a move of it draws nothing
        app.run(Action::SettingsToggle);
        v.render(&app);
        bar_at(&mut app, 0.1000);
        assert!(v.bar_frame(&app).0.is_empty(), "no frame of the bar's under the settings");
        whole(&mut v, &app, "under the settings");
        app.run(Action::SettingsToggle);
        v.render(&app);
        whole(&mut v, &app, "the settings gone");
        // a page in the reading's place, and back: the track as it is now, under nothing
        app.run(Action::Screen(Screen::Functions));
        v.render(&app);
        bar_at(&mut app, -0.0200);
        v.bar_frame(&app);
        whole(&mut v, &app, "behind a page");
        app.run(Action::Back);
        v.render(&app);
        whole(&mut v, &app, "back from the page");
        let mark = told(&v);
        bar_at(&mut app, -0.0100);
        assert_eq!(v.bar_frame(&app).0, [Rect::new(20 + 422, 200, 35, 18)]);
        assert_eq!(told(&v), mark);
        whole(&mut v, &app, "copied again");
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

    #[test]
    fn the_trends_labels_are_the_pixels_the_screen_draws_for_the_same_labels() {
        // the histogram's labels are items of the screen, in the trend's place and of its kind - its unit, its scale's
        // values, the values under it. Drawn the trend's way (bind/charts.rs `chart_labels`, glyphs.rs) into the
        // panel's colour they are the screen's pixels: everywhere in the band but the plot, which is the histogram's
        // own
        let mut app = scripted_app();
        let mut v = view();
        for k in 0..400 {
            app.set_input(0.05 + 0.03 * ((k * 7919 % 101) as f64 / 100.0 - 0.5));
            app.measure();
        }
        app.run(Action::Section(crate::app::Section::Histogram));
        v.redraw_all();
        let frame: Vec<u32> = v.canvas(&app).px.clone();
        let g = v.ui.global::<Meter>();
        use slint::Model;
        let ylabels: Vec<AxisLabel> = g.get_trend_ylabels().iter().collect();
        let xlabels: Vec<BarLabel> = g.get_trend_xlabels().iter().collect();
        let unit = g.get_trend_unit().to_string();
        assert!(!ylabels.is_empty() && xlabels.len() >= 2 && !unit.is_empty(), "{ylabels:?} {xlabels:?} {unit:?}");
        let rgb = |c: slint::Color| [c.red(), c.green(), c.blue()];
        let theme = v.ui.global::<Theme>();
        let (dim, panel) = (rgb(theme.get_dim()), under::word(rgb(theme.get_panel())));
        let band = v.binding.under.borrow().band();
        let (gx, gy) = (v.ui.get_trend_grid_x().round() as i32, v.ui.get_trend_grid_y().round() as i32);
        let (n, rows) = (v.ui.get_trend_points() as usize, v.ui.get_trend_rows() as u32);
        let glyphs = &v.binding.glyphs;
        let (bw, bh) = (band.w as usize, band.h as usize);
        let mut px = vec![panel; bw * bh];
        for l in bind::chart_labels(
            glyphs,
            ((gx - band.x) as f32, (gy - band.y) as f32),
            (n, rows),
            &unit,
            &ylabels,
            &xlabels,
            dim,
        ) {
            glyphs.draw(&mut px, bw, (bw, bh), l.x, l.base, &l.text, l.size, l.rgb);
        }
        let plot = |x: i32, y: i32| (gx..gx + n as i32).contains(&x) && (gy..gy + rows as i32).contains(&y);
        let mut ink = 0;
        for y in 0..band.h {
            for x in 0..band.w {
                let (sx, sy) = (band.x + x, band.y + y);
                if plot(sx, sy) {
                    continue;
                }
                let ours = px[y as usize * bw + x as usize];
                assert_eq!(frame[sy as usize * W as usize + sx as usize], ours, "at {sx},{sy}");
                ink += usize::from(ours != panel);
            }
        }
        assert!(ink > 300, "the labels' ink: {ink} px");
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
    fn a_scroll_redraws_only_the_section() {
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
                // (the limit test off: the section from 266)
                assert!(r.y >= 266 && r.y + r.h <= 525, "a scroll redraws the section only: {r:?}");
            }
        }
        assert!(drawn > 0, "the readings moved");
    }

    #[test]
    fn a_press_reaches_the_last_choice_of_a_long_list_by_scrolling_to_it() {
        // the fourteen themes under their button scroll; a press finds the last one where the list has it
        let (mut v, mut app) = (view(), App::new());
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Display)));
        v.render(&app);
        v.press(&mut app, "Theme").unwrap();
        let last = *crate::theme::ThemeId::ALL.last().unwrap();
        v.press(&mut app, last.name()).unwrap();
        assert_eq!(app.theme_id, last);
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
                    let whole = v.canvas(&app).px.clone();
                    assert!(partial == whole, "{}: the frames differ from a whole frame", span.label());
                }
            }
            if app.meter.is_holding() {
                app.run(Action::RunHold);
            }
        }
    }

    #[test]
    fn a_trend_looked_back_at_fits_its_scale_once_the_finger_stops() {
        // half a minute of wide swings, then twenty seconds of quiet; ten seconds on show (the simulated DM858: its
        // noise)
        let mut v = view();
        let mut app = App::start(
            crate::app::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Dm858, crate::app::SIM_INPUT),
            None,
            crate::app::Clock::sim(crate::script::FRAME),
        );
        app.set_input(0.05);
        app.set_noise(0.02).unwrap();
        // on 100 mV by hand: swings this wide reach past the range, and autorange would take them to 1 V
        app.run(Action::Range(0));
        app.run(Action::TrendSpanSet(crate::app::TrendSpan::S10));
        for _ in 0..300 {
            app.measure();
        }
        app.set_noise(1e-4).unwrap();
        for _ in 0..200 {
            app.measure();
        }
        let shown = |v: &mut SlintView, app: &mut App, readings: usize| {
            for _ in 0..readings {
                app.measure();
            }
            v.render(app);
            let (lo, hi) = v.binding.shown_axis().expect("a scale");
            hi - lo
        };
        let quiet = shown(&mut v, &mut app, 1);
        // two spans back, among the swings: the scale grows at once
        let w = v.ui.get_trend_points();
        app.run(Action::TrendPan { dx: 2 * w, width: w });
        let wide = shown(&mut v, &mut app, 1);
        assert!(wide > 20.0 * quiet, "the swings' scale: {wide} against {quiet}");
        // on to the quiet: held while the finger may still move, fitted once it has stood still
        app.run(Action::TrendPan { dx: -3 * w / 2, width: w });
        assert_eq!(shown(&mut v, &mut app, 1), wide);
        let mut waited = 1;
        while shown(&mut v, &mut app, 1) == wide {
            waited += 1;
            assert!(waited < 10, "still the swings' scale after {waited} readings");
        }
        assert!(waited >= 3, "fitted before the view had stood still: after {waited} readings");
        assert!(shown(&mut v, &mut app, 0) < 2.0 * quiet, "the quiet's scale");
        // and back to now at once: the scale of the readings coming in, without the wait either
        app.run(Action::TrendPan { dx: 2 * w, width: w });
        assert_eq!(shown(&mut v, &mut app, 1), wide);
        app.run(Action::TrendLive);
        assert!(shown(&mut v, &mut app, 1) < 2.0 * quiet, "live again");
    }

    #[test]
    fn the_trend_scale_goes_by_the_readings_since_a_range_set_by_hand() {
        // 10 mV with noise of a hundred-thousandth of the range: microvolts on 100 mV, ten millivolts on 1000 V (the
        // simulated meter with the DM858's noise and timing)
        let mut v = view();
        let mut app = App::start(
            crate::app::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Dm858, crate::app::SIM_INPUT),
            None,
            crate::app::Clock::sim(crate::script::FRAME),
        );
        app.set_noise(1e-5).unwrap();
        app.set_input(0.01);
        for _ in 0..5 {
            app.measure();
        }
        app.run(Action::TrendClear);
        fn span(v: &mut SlintView, app: &mut App, readings: usize) -> (f64, f64) {
            for _ in 0..readings {
                app.measure();
            }
            v.render(app);
            v.binding.shown_axis().expect("a scale")
        }
        let (lo, hi) = span(&mut v, &mut app, 60);
        assert!(hi - lo < 1e-4, "the noise of 100 mV: {lo}..{hi}");
        app.run(Action::Range(4));
        let (lo, hi) = span(&mut v, &mut app, 60);
        assert!(hi - lo > 5e-3 && lo < 0.01 && hi > 0.01, "the scatter of 1000 V: {lo}..{hi}");
        let mem = app.meter.memory();
        let scatter = mem.range(mem.span().first, mem.span().total).map(|r| (r.value - 0.01).abs()).fold(0.0, f64::max);
        assert!(scatter > 1e-3, "which is on show: a reading {scatter} V off");
        // back by hand: the scale of the readings since, at once - not that of the scatter still on show
        app.run(Action::Range(0));
        let (lo, hi) = span(&mut v, &mut app, 3);
        assert!(hi - lo < 1e-4 && lo < 0.01 && hi > 0.01, "the noise of 100 mV again: {lo}..{hi}");
        // what the frames leave is what a whole frame draws: the readings before run off the scale
        let partial = v.canvas(&app).px.clone();
        v.redraw_all();
        assert!(partial == v.canvas(&app).px, "the frames differ from a whole frame");
        // set by hand into an overload: no reading with a value to go by yet, and the scale stays as it is
        app.run(Action::Range(4));
        app.set_input(5.0);
        let on_1000 = span(&mut v, &mut app, 20);
        app.run(Action::Range(0));
        assert_eq!(span(&mut v, &mut app, 10), on_1000);
        assert_eq!(app.main_text(), "OL mV");
        // autorange switched on finds 10 V: by hand still. The range it takes after that follows the signal: the
        // readings before it stay on the scale
        app.run(Action::Auto);
        let (lo, hi) = span(&mut v, &mut app, 20);
        assert_eq!(app.meter.snapshot().range, 2);
        assert!(hi - lo < 0.01 && lo < 5.0 && hi > 5.0, "the noise of 10 V: {lo}..{hi}");
        app.set_input(0.5);
        let (lo, hi) = span(&mut v, &mut app, 30);
        assert_eq!(app.meter.snapshot().range, 1, "on 1 V by itself");
        assert!(lo < 0.5 && hi > 5.0, "5 V and 0.5 V on one scale: {lo}..{hi}");
    }

    #[test]
    fn the_bar_may_be_the_first_thing_drawn() {
        // the running meter draws the bar as soon as a conversion is there, which may be before its first frame: that
        // one is a whole frame all the same, the band under the section in its colour from edge to edge
        let (mut v, mut app) = (view(), scripted_app());
        app.measure();
        let first = v.bar_frame(&app).0;
        assert_eq!(first.iter().map(|r| r.w * r.h).sum::<i32>(), W * H, "the first frame is whole");
        let partial = v.canvas(&app).px.clone();
        v.redraw_all();
        assert!(partial == v.canvas(&app).px, "the frames differ from a whole frame");
        // another theme: the band under the section is another colour from edge to edge, though no item is there
        app.run(Action::Theme(crate::theme::ThemeId::Light));
        let partial = v.canvas(&app).px.clone();
        let edge = partial[(layout::H as usize - 180) * W as usize + 8];
        assert_eq!(edge, app.theme.panel, "the band's edge is the panel's colour");
        v.redraw_all();
        assert!(partial == v.canvas(&app).px, "after another theme the frames differ from a whole frame");
    }

    #[test]
    fn the_charts_lie_under_what_is_open_over_them() {
        // the charts are drawn into the pixels the screen has under its items (under.rs): what opens over one is drawn
        // over it and goes without a trace, and another view, another theme, the menu's shade and a page in the
        // section's place all leave what a whole frame draws
        let (mut v, mut app) = (view(), scripted_app());
        app.set_noise(0.01).unwrap();
        for _ in 0..40 {
            app.measure();
        }
        fn step(v: &mut SlintView, app: &mut App, what: &str) -> Vec<u32> {
            for _ in 0..3 {
                app.measure();
            }
            let partial = v.canvas(app).px.clone();
            v.redraw_all();
            assert!(partial == v.canvas(app).px, "{what}: the frames differ from a whole frame");
            partial
        }
        // rows of the chart's top that the range list covers when it is open, under its last button
        let covered = |px: &[u32]| {
            (354..362).flat_map(|y| px[y * W as usize + 230..y * W as usize + 410].to_vec()).collect::<Vec<u32>>()
        };
        let trend = step(&mut v, &mut app, "the trend");
        v.press(&mut app, "AUTO").unwrap();
        let open = step(&mut v, &mut app, "a list over the trend");
        assert_ne!(covered(&trend), covered(&open), "the list covers the chart's grid");
        app.run(Action::Section(crate::app::Section::Statistics));
        let over_statistics = step(&mut v, &mut app, "the list over the statistics");
        assert_eq!(covered(&open), covered(&over_statistics), "and is the same list over anything");
        app.run(Action::Section(crate::app::Section::Trend));
        v.tap(&mut app, 400, 560);
        assert!(app.overlays().is_empty());
        step(&mut v, &mut app, "the list gone");
        for section in crate::app::Section::ALL {
            app.run(Action::Section(section));
            step(&mut v, &mut app, section.word());
            // the settings take the screen, the chart with it
            app.run(Action::SettingsToggle);
            step(&mut v, &mut app, "the settings");
            app.run(Action::SettingsToggle);
            step(&mut v, &mut app, "the settings gone");
            app.toast = "A toast at the section's foot".into();
            step(&mut v, &mut app, "a toast");
            app.toast.clear();
            for id in [crate::theme::ThemeId::Light, crate::theme::ThemeId::Dark] {
                app.run(Action::Theme(id));
                step(&mut v, &mut app, id.name());
            }
            // a page takes the section's place: the window's own colour between its cards, no chart
            app.run(Action::Screen(Screen::Functions));
            step(&mut v, &mut app, "a page");
            app.run(Action::Back);
            step(&mut v, &mut app, "the page gone");
        }
    }

    #[test]
    fn the_curtain_is_drawn_alone_and_leaves_what_a_whole_frame_draws() {
        // open, the curtain covers the rail, the reading and the section, which are not drawn under it (the charts'
        // pixels are off as under a page); what it shows, what opens over it and the screen it leaves are what a
        // whole frame draws
        let (mut v, mut app) = (view(), scripted_app());
        app.set_noise(0.01).unwrap();
        for _ in 0..40 {
            app.measure();
        }
        fn step(v: &mut SlintView, app: &mut App, what: &str) -> Vec<u32> {
            for _ in 0..3 {
                app.measure();
            }
            let partial = v.canvas(app).px.clone();
            v.redraw_all();
            assert!(partial == v.canvas(app).px, "{what}: the frames differ from a whole frame");
            partial
        }
        let shut = step(&mut v, &mut app, "the screen");
        app.note(crate::app::Severity::Error, "Front end: no answer", None);
        app.note(crate::app::Severity::Info, "Warm-up done: the specification holds", Some(crate::app::Pane::Accuracy));
        v.press(&mut app, "Curtain").unwrap();
        assert_eq!(app.curtain(), Some(None));
        let open = step(&mut v, &mut app, "the curtain");
        // the sheet is the window's ground from its top to the function keys, which stay
        let row = |px: &[u32], y: usize| px[y * W as usize..(y + 1) * W as usize].to_vec();
        assert_ne!(row(&shut, 150), row(&open, 150), "the reading is covered");
        assert_eq!(row(&shut, 560), row(&open, 560), "the keys are not");
        // the bar graph is out of sight: a conversion that would move it is no frame of its own (the frame that
        // brings the reading back shows it where it is then: "the screen again", below)
        bar_at(&mut app, 0.08);
        assert!(v.bar_frame(&app).0.is_empty(), "no frame of the bar's under the curtain");
        for pane in crate::app::Pane::ALL {
            app.run(Action::CurtainPane(pane));
            step(&mut v, &mut app, pane.title());
        }
        app.run(Action::CurtainPaneClose);
        step(&mut v, &mut app, "the messages again");
        // a list over it, and another theme under both
        v.press(&mut app, "Theme").unwrap();
        assert_eq!(app.overlay_words(), "curtain list:theme");
        step(&mut v, &mut app, "the theme list over the curtain");
        v.press(&mut app, "Light").unwrap();
        assert_eq!(app.overlay_words(), "curtain");
        step(&mut v, &mut app, "the curtain in another theme");
        app.run(Action::Theme(crate::theme::ThemeId::Dark));
        // the brightness under a finger, a toast over it, a key of the row under it
        v.touch(&mut app, Touch::new(0, Phase::Down, 150, 268));
        step(&mut v, &mut app, "the slider held");
        v.touch(&mut app, Touch::new(0, Phase::Up, 150, 268));
        step(&mut v, &mut app, "the slider let go");
        app.toast = "A toast over the curtain".into();
        step(&mut v, &mut app, "a toast");
        v.press(&mut app, "ACV").unwrap();
        assert_eq!(
            (app.curtain(), app.meter.settings().function),
            (Some(None), Function::Acv),
            "a key works under the open curtain"
        );
        step(&mut v, &mut app, "another function under the curtain");
        v.press(&mut app, "Close curtain").unwrap();
        assert_eq!(app.curtain(), None);
        let after = step(&mut v, &mut app, "the screen again");
        assert_ne!(row(&open, 150), row(&after, 150), "the reading is back");
        // locked: the padlock in the handle's place, and its bar while the handle is held
        app.run(Action::CurtainToggle);
        v.press(&mut app, "Touch lock").unwrap();
        assert!(app.touch_lock && app.curtain().is_none());
        step(&mut v, &mut app, "the rail, locked");
        v.touch(&mut app, Touch::new(0, Phase::Down, 512, 20));
        for _ in 0..3 {
            step(&mut v, &mut app, "the handle held");
        }
        v.touch(&mut app, Touch::new(0, Phase::Up, 512, 20));
        step(&mut v, &mut app, "the handle let go");
    }

    #[test]
    fn the_sheet_follows_the_finger_and_every_frame_of_its_way_is_whole() {
        // on its way the sheet is drawn as far as it shows, its handle along its edge, the screen under it in use
        // below that: what each frame leaves is what a whole frame draws
        use crate::app::SHEET;
        let clock = crate::app::Clock::sim(Duration::from_millis(10));
        let mut app = App::start(
            crate::app::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Ideal, crate::app::SIM_INPUT),
            None,
            clock,
        );
        app.animate = true;
        let mut v = view();
        for _ in 0..40 {
            app.measure();
        }
        fn step(v: &mut SlintView, app: &mut App, what: &str) -> Vec<u32> {
            let partial = v.canvas(app).px.clone();
            v.redraw_all();
            assert!(partial == v.canvas(app).px, "{what}: the frames differ from a whole frame");
            partial
        }
        let row = |px: &[u32], y: usize| px[y * W as usize..(y + 1) * W as usize].to_vec();
        let one_colour = |line: &[u32]| line.iter().all(|p| *p == line[0]);
        let keys = row(&step(&mut v, &mut app, "the screen"), 560);
        // the rail's handle, pulled down: the sheet's edge under the finger, a line along it
        v.touch(&mut app, Touch::new(0, Phase::Down, 512, 20));
        for y in [30, 60, 140, 250, 300, 420, 500, 590] {
            v.touch(&mut app, Touch::new(0, Phase::Move, 512, y));
            let h = (y - 20).min(SHEET) as usize;
            assert_eq!(app.curtain_reveal() as usize, h);
            assert_eq!(app.curtain(), None, "not open before it is let go");
            let px = step(&mut v, &mut app, &format!("pulled down to {y}"));
            assert!(one_colour(&row(&px, h - 1)) && row(&px, h - 1) != row(&px, h - 2), "{y}: the line along the edge");
            assert!(h == SHEET as usize || !one_colour(&row(&px, h + 20)) || h + 20 >= 532, "{y}: the screen under it");
            assert_eq!(row(&px, 560), keys, "{y}: the keys stay");
        }
        // the bar graph's track under the sheet: a conversion that moves it draws nothing, and the track is the new
        // one when the sheet's edge goes back up over it
        v.touch(&mut app, Touch::new(0, Phase::Move, 512, 290));
        step(&mut v, &mut app, "the sheet over the bar");
        bar_at(&mut app, 0.02);
        assert!(v.bar_frame(&app).0.is_empty(), "no frame of the bar's under the sheet");
        step(&mut v, &mut app, "the bar moved under the sheet");
        v.touch(&mut app, Touch::new(0, Phase::Move, 512, 200));
        step(&mut v, &mut app, "the sheet's edge above the bar again");
        bar_at(&mut app, 0.07);
        assert!(!v.bar_frame(&app).0.is_empty(), "the bar in sight has its frames");
        step(&mut v, &mut app, "the bar moved beside the sheet");
        v.touch(&mut app, Touch::new(0, Phase::Move, 512, 590));
        // let go all the way down: open, and its tiles work
        v.touch(&mut app, Touch::new(0, Phase::Up, 512, 590));
        assert_eq!((app.curtain(), app.curtain_reveal()), (Some(None), SHEET));
        step(&mut v, &mut app, "let go, open");
        v.press(&mut app, "Beeper").unwrap();
        assert!(!app.beeper);
        // its own handle, pulled up and let go near the top: it goes up by itself, frame by frame
        v.touch(&mut app, Touch::new(0, Phase::Down, 300, 506));
        for y in [480, 300, 120] {
            v.touch(&mut app, Touch::new(0, Phase::Move, 300, y));
            assert_eq!(app.curtain_reveal(), SHEET - (506 - y));
            step(&mut v, &mut app, &format!("pulled up to {y}"));
        }
        for _ in 0..12 {
            app.measure();
        }
        v.touch(&mut app, Touch::new(0, Phase::Up, 300, 120));
        assert!(app.curtain().is_none() && app.curtain_moving());
        let mut frames = 0;
        while app.curtain_moving() {
            app.measure();
            step(&mut v, &mut app, "on its way up");
            frames += 1;
        }
        assert!((5..40).contains(&frames), "{frames} frames on its way");
        assert_eq!(app.curtain_reveal(), 0);
        step(&mut v, &mut app, "shut");
        // a tap on the rail's handle brings it down by itself; a tap on its own handle sends it up
        for (at, open) in [((512, 20), true), ((512, 506), false)] {
            v.touch(&mut app, Touch::new(0, Phase::Down, at.0, at.1));
            v.touch(&mut app, Touch::new(0, Phase::Up, at.0, at.1));
            assert_eq!(app.curtain().is_some(), open);
            while app.curtain_moving() {
                app.measure();
                step(&mut v, &mut app, "on its way after a tap");
            }
            assert_eq!(app.curtain_reveal(), if open { SHEET } else { 0 });
        }
        // the sheet's own frames: a step of the finger draws the strip its edge passes and the tiles it is crossing,
        // not the sheet nor the screen under it, and leaves nothing behind that a whole frame would not draw
        v.touch(&mut app, Touch::new(0, Phase::Down, 512, 20));
        v.touch(&mut app, Touch::new(0, Phase::Move, 512, 80));
        step(&mut v, &mut app, "pulled down to 80");
        for y in [110, 160, 230, 260, 330, 400, 470] {
            // (the drawing after a whole frame is whole too: a step with a frame of everything first)
            v.touch(&mut app, Touch::new(0, Phase::Move, 512, y - 30));
            v.canvas(&app);
            let before = app.curtain_reveal();
            v.touch(&mut app, Touch::new(0, Phase::Move, 512, y));
            let rects = v.sheet_frame(&app).0;
            let drawn: i32 = rects.iter().map(|r| r.w * r.h).sum();
            // (the step in which the edge passes the reading's foot draws the reading's place too)
            let most = if (y - 20) >= layout::CURTAIN_STAGES[1] && before < layout::CURTAIN_STAGES[1] {
                400_000
            } else {
                200_000
            };
            assert!(drawn > 0 && drawn < most, "{y}: {drawn} px drawn: {rects:?}");
            step(&mut v, &mut app, &format!("the sheet's own frame at {y}"));
        }
        v.touch(&mut app, Touch::new(0, Phase::Move, 512, 30));
        v.touch(&mut app, Touch::new(0, Phase::Up, 512, 30));
        while app.curtain_moving() {
            app.measure();
            let _ = v.sheet_frame(&app);
            step(&mut v, &mut app, "its own frames on its way up");
        }
        assert_eq!(app.curtain_reveal(), 0);
        // a touch on the handle with a list open over the screen closes the list, as anywhere else
        v.press(&mut app, "AUTO").unwrap();
        assert_eq!(app.overlay_words(), "list:range");
        v.touch(&mut app, Touch::new(0, Phase::Down, 512, 20));
        v.touch(&mut app, Touch::new(0, Phase::Up, 512, 20));
        assert_eq!((app.overlay_words().as_str(), app.curtain_reveal()), ("none", 0));
    }

    #[test]
    fn a_touch_on_a_dimmed_screen_only_wakes_it() {
        let (mut v, mut app) = (view(), scripted_app());
        app.run(Action::DimAfter(1));
        for _ in 0..610 {
            app.measure();
        }
        assert!(app.dimmed);
        // the ACV key, under a finger on the dimmed screen: awake, and DC volts still
        let key = (130, 566);
        v.touch(&mut app, Touch::new(0, Phase::Down, key.0, key.1));
        assert!(!app.dimmed);
        v.touch(&mut app, Touch::new(0, Phase::Up, key.0, key.1));
        assert_eq!(app.meter.settings().function, Function::Dcv);
        // the next touch is the screen's
        v.touch(&mut app, Touch::new(0, Phase::Down, key.0, key.1));
        v.touch(&mut app, Touch::new(0, Phase::Up, key.0, key.1));
        assert_eq!(app.meter.settings().function, Function::Acv);
        // a finger held on it meanwhile keeps it awake
        for _ in 0..300 {
            app.measure();
        }
        v.touch(&mut app, Touch::new(1, Phase::Down, 600, 150));
        for _ in 0..400 {
            app.measure();
        }
        v.touch(&mut app, Touch::new(1, Phase::Move, 602, 150));
        for _ in 0..300 {
            app.measure();
        }
        assert!(!app.dimmed, "touched 30 s ago");
        v.touch(&mut app, Touch::new(1, Phase::Up, 602, 150));
        // a finger already down when the screen dims lifts as it would: the ACV key's press ends in its click
        v.touch(&mut app, Touch::new(2, Phase::Down, key.0 + 170, key.1));
        for _ in 0..610 {
            app.measure();
        }
        assert!(app.dimmed);
        v.touch(&mut app, Touch::new(2, Phase::Up, key.0 + 170, key.1));
        assert!(!app.dimmed);
        assert_eq!(app.meter.settings().function, Function::Aci, "the DCI key's neighbour: ACI");
        // a browser's touch on a dimmed screen acts at once (the browser's picture was never dark)
        for _ in 0..610 {
            app.measure();
        }
        assert!(app.dimmed);
        v.touch(&mut app, Touch::new(REMOTE, Phase::Down, key.0 - 85, key.1));
        v.touch(&mut app, Touch::new(REMOTE, Phase::Up, key.0 - 85, key.1));
        assert!(!app.dimmed);
        assert_eq!(app.meter.settings().function, Function::Dcv);
    }

    #[test]
    fn a_locked_touch_screen_takes_a_hold_on_the_handle_alone() {
        let (mut v, mut app) = (view(), scripted_app());
        app.run(Action::TouchLock);
        app.toast.clear();
        let finger = |v: &mut SlintView, app: &mut App, id: u32, phase: Phase, (x, y): (i32, i32)| {
            v.touch(app, Touch::new(id, phase, x, y))
        };
        // a tap on a key: nothing but a word on how to unlock
        let key = (128, 564);
        finger(&mut v, &mut app, 0, Phase::Down, key);
        finger(&mut v, &mut app, 0, Phase::Up, key);
        assert_eq!(app.meter.settings().function, Function::Dcv, "the ACV key was not pressed");
        assert_eq!(app.toast, crate::app::LOCKED);
        // a short press on the handle: nothing, and the curtain stays shut
        let handle = (512, 20);
        finger(&mut v, &mut app, 0, Phase::Down, handle);
        assert!(app.lock_hold.is_some());
        for _ in 0..10 {
            app.measure();
        }
        finger(&mut v, &mut app, 0, Phase::Up, handle);
        assert!(app.touch_lock && app.lock_hold.is_none() && app.curtain().is_none());
        // held, a finger that slides off the handle lets go of it
        finger(&mut v, &mut app, 0, Phase::Down, handle);
        finger(&mut v, &mut app, 0, Phase::Move, (512, 80));
        assert!(app.lock_hold.is_none());
        finger(&mut v, &mut app, 0, Phase::Up, (512, 80));
        // held for two seconds it unlocks, whatever another finger does meanwhile; and the finger that unlocked
        // does nothing more when it lifts (the curtain does not open under it)
        finger(&mut v, &mut app, 0, Phase::Down, handle);
        finger(&mut v, &mut app, 1, Phase::Down, key);
        finger(&mut v, &mut app, 1, Phase::Up, key);
        assert!(app.lock_hold.is_some(), "the other finger did not end the hold");
        for _ in 0..21 {
            app.measure();
        }
        assert!(!app.touch_lock, "unlocked after two seconds");
        finger(&mut v, &mut app, 0, Phase::Move, (514, 22));
        finger(&mut v, &mut app, 0, Phase::Up, (514, 22));
        assert_eq!(app.curtain(), None);
        assert_eq!(app.meter.settings().function, Function::Dcv);
        // unlocked, a key works again, and the handle opens the curtain at a tap
        finger(&mut v, &mut app, 0, Phase::Down, key);
        finger(&mut v, &mut app, 0, Phase::Up, key);
        assert_eq!(app.meter.settings().function, Function::Acv);
        finger(&mut v, &mut app, 0, Phase::Down, handle);
        finger(&mut v, &mut app, 0, Phase::Up, handle);
        assert_eq!(app.curtain(), Some(None));
        // locked again: the remote page's fingers are not the panel's, and unlock at the tile
        v.press(&mut app, "Touch lock").unwrap();
        assert!(app.touch_lock);
        let remote = crate::input::touch::REMOTE;
        finger(&mut v, &mut app, remote, Phase::Down, handle);
        finger(&mut v, &mut app, remote, Phase::Up, handle);
        assert_eq!(app.curtain(), Some(None), "the remote page opens the curtain");
        v.press(&mut app, "Touch lock").unwrap();
        assert!(!app.touch_lock, "and its tile unlocks");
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
        // (the chart's top at 328 while the limit test is off)
        let ticks = (70..928).filter(|&x| (328..333).any(|y| px[(y * W + x) as usize] == danger)).count();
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
