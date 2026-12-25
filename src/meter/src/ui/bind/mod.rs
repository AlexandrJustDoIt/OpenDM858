// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The App's state into the Slint globals, once per frame. A property set to the value it already has costs
//! nothing and redraws nothing, so everything is simply set every frame; the repeated rows change only where they
//! differ.
//!
//! By the screen's areas: the rail and the reading ([`reading`]), the section's numbers ([`section`]) and charts
//! ([`charts`]), the settings ([`settings`]), the curtain ([`curtain`]), what is open over the screen
//! ([`overlays`]) and the pickers ([`pickers`]). Here: the binding itself, the frame's parts, the bands the charts
//! and the bar graph's track are painted into, the lists' scrolling, the rows' sync.

use super::actions::Tables;
use super::bar::{self, Bar};
use super::layout::{self, Button};
use super::plot::{HistPlot, Picture, Plot};
use super::scale::AxisHold;
use super::under::Under;
use super::{
    hist, AxisLabel, BarLabel, ButtonData, CurtainCommand, CurtainFact, CurtainMessage, CurtainTile, DialLabel,
    KeyData, MainWindow, Meter as UiMeter, NoteLine, PageLine, PickCell, SettingsCard, SettingsNav, SettingsPick,
    SettingsRow, SettingsTitle, StatCell, Theme as UiTheme,
};
use crate::app::{Action, App, Screen, SettingsSection};
use crate::theme::Theme;
use opendm858_dmm::Function;
use opendm858_render::Rect;
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

mod charts;
mod curtain;
mod overlays;
mod pickers;
mod reading;
mod section;
mod settings;

use reading::{push_rail, push_reading};
use section::push_section;

#[cfg(test)]
pub(super) use charts::chart_labels;
pub(super) use charts::trend_min_span;

/// A part of the screen, shown and drawn on its own ([`Binding::push_part`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// The rail, the reading with its spec and its unit, and the function keys.
    Reading,
    /// The bar graph.
    Bar,
    /// The section under the reading, and whatever is open over the screen or stands in the reading's place.
    Rest,
}

impl Part {
    pub(super) const ALL: [Part; 3] = [Part::Reading, Part::Bar, Part::Rest];
}

pub(super) struct Binding {
    pub(super) tables: Rc<RefCell<Tables>>,
    list: Rc<VecModel<ButtonData>>,
    page: Rc<VecModel<ButtonData>>,
    page_lines: Rc<VecModel<PageLine>>,
    confirm: Rc<VecModel<ButtonData>>,
    keys: Rc<VecModel<KeyData>>,
    /// the values, a character a cell; the lines under the spec figure; the bar graph's scale
    main_cells: Rc<VecModel<SharedString>>,
    second_cells: Rc<VecModel<SharedString>>,
    trust_lines: Rc<VecModel<SharedString>>,
    /// the power functions' reason lines, in the spec's place
    power_means: Rc<VecModel<SharedString>>,
    bar_scale: Rc<VecModel<BarLabel>>,
    /// the trend's columns, its axis and what its chart shows now; the 2ND's own
    chart: RefCell<TrendChart>,
    chart2: RefCell<SecondChart>,
    /// what the screen has under Slint's items: the charts are drawn into it (under.rs); watched, as the bar's: the
    /// trend's picture goes straight into the frame where nothing lies over it ([`Binding::take_chart`])
    pub(super) under: RefCell<Under>,
    chart_changed: Cell<Option<Rect>>,
    /// the face the trend's labels are drawn in, with its glyphs as drawn
    pub(super) glyphs: super::glyphs::Glyphs,
    /// the like across the reading card, for the bar graph's track (bar.rs): the band, where the track's drawing is
    /// in it, the track there, and what of it was painted anew and is not in the frame yet ([`Binding::take_bar`])
    pub(super) bar_under: RefCell<Under>,
    bar_at: Cell<Rect>,
    bar: Cell<Option<Bar>>,
    bar_changed: Cell<Option<Rect>>,
    /// counts the drawings into them: each tells the screen that the place is to be drawn again ([`Binding::drawn`])
    drawings: Cell<u8>,
    /// the labels of the histogram's scales (the trend draws its own with its chart), the statistics' table, and the
    /// labels of the 2ND's chart
    ylabels: Rc<VecModel<AxisLabel>>,
    xlabels: Rc<VecModel<BarLabel>>,
    stat_cells: Rc<VecModel<StatCell>>,
    /// the energy's, in the statistics' grid
    energy_cells: Rc<VecModel<StatCell>>,
    ylabels2: Rc<VecModel<AxisLabel>>,
    xlabels2: Rc<VecModel<BarLabel>>,
    /// the curtain: its tiles, its messages, the open pane's facts and commands, and the text its code to scan holds
    tiles: Rc<VecModel<CurtainTile>>,
    messages: Rc<VecModel<CurtainMessage>>,
    facts: Rc<VecModel<CurtainFact>>,
    commands: Rc<VecModel<CurtainCommand>>,
    qr: RefCell<String>,
    /// what each list that scrolls shows ([`List`]), for [`Binding::keep_scroll`]
    scrolled: RefCell<[Scrolled; 5]>,
    /// the section the column of the settings was last brought to: a new one is scrolled into sight
    nav_at: Cell<Option<usize>>,
    /// the Help page whose words and drawings are on show, in the theme they were drawn in; and the platform's slot
    /// for a window, which a drawing takes to be drawn in (`circuit::picture`)
    pictures_of: RefCell<Option<(String, Theme)>>,
    /// the point popup's drawings: the sensor they name, in the theme they were drawn in
    pt_pics_of: RefCell<Option<(String, Theme)>>,
    /// a user's sensor's curve on show: its chart's mapping and its top in the pane
    us_chart: Cell<Option<(super::uscurve::Chart, f32)>>,
    aside: super::icons::Aside,
    /// the settings: the column of sections, the pane's cards, titles and rows, a list's choices over them; and where
    /// each control of the pane is, by what a script presses it by (its label, its top from the content's top and its
    /// height), for [`Binding::reveal`]
    set_nav: Rc<VecModel<SettingsNav>>,
    set_cards: Rc<VecModel<SettingsCard>>,
    set_titles: Rc<VecModel<SettingsTitle>>,
    set_rows: Rc<VecModel<SettingsRow>>,
    /// The Limits view's rows (the test and its limits), and its counts.
    limit_rows: Rc<VecModel<SettingsRow>>,
    /// the Sensor tab: its rows and the user's sensors' tiles
    sensor_rows: Rc<VecModel<SettingsRow>>,
    sensor_tiles: Rc<VecModel<super::SensorTile>>,
    limit_cells: Rc<VecModel<StatCell>>,
    set_picks: Rc<VecModel<SettingsPick>>,
    set_marks: RefCell<Vec<(String, i32, i32)>>,
    /// the popup of a newer release: its facts; its notes as lines, and the release they are of
    update_facts: Rc<VecModel<CurtainFact>>,
    notes: Rc<VecModel<NoteLine>>,
    notes_of: RefCell<String>,
    /// the date picker's grid, the time picker's dial labels, and the hand drawn last (its place; NaN: none)
    pick_cells: Rc<VecModel<PickCell>>,
    pick_labels: Rc<VecModel<DialLabel>>,
    pick_hand_at: Cell<(f32, f32)>,
}

/// The settings' column of sections (ui/settings.slint): a section 56 px high, 60 apart, from the pane's top to 4 px
/// over the screen's foot.
const NAV_H: i32 = 56;
const NAV_PITCH: i32 = 60;

fn nav_room() -> i32 {
    layout::H - 4 - layout::PANE.y
}

fn nav_content() -> i32 {
    SettingsSection::ALL.len() as i32 * NAV_PITCH - (NAV_PITCH - NAV_H)
}

/// The section a script names by its label.
fn nav_index(label: &str) -> Option<i32> {
    SettingsSection::ALL.iter().position(|s| s.name() == label).map(|i| i as i32)
}

/// A list that scrolls: its Flickable's content-y is a property of the meter global. A list of the rail's and one of
/// the settings' are never open together, and share theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum List {
    Settings = 0,
    Drop = 1,
    Notes = 2,
    Pick = 3,
    /// The settings' column of sections.
    Column = 4,
}

impl List {
    pub(super) const ALL: [List; 5] = [List::Settings, List::Drop, List::Notes, List::Pick, List::Column];

    /// Its Flickable, as `ElementQuery::match_id` finds it.
    pub(super) fn element_id(self) -> &'static str {
        match self {
            List::Settings => "Settings::pane",
            List::Drop => "DropList::flick",
            List::Notes => "UpdatePopup::notes",
            List::Pick => "SettingsList::flick",
            List::Column => "Settings::column",
        }
    }

    /// How far it is scrolled: 0 at the top, negative further down.
    pub(super) fn scroll(self, ui: &MainWindow) -> f32 {
        let g = ui.global::<UiMeter>();
        match self {
            List::Settings => g.get_settings_scroll(),
            List::Drop | List::Pick => g.get_list_scroll(),
            List::Notes => g.get_update_notes_scroll(),
            List::Column => g.get_settings_nav_scroll(),
        }
    }

    pub(super) fn set_scroll(self, ui: &MainWindow, y: f32) {
        let g = ui.global::<UiMeter>();
        match self {
            List::Settings => g.set_settings_scroll(y),
            List::Drop | List::Pick => g.set_list_scroll(y),
            List::Notes => g.set_update_notes_scroll(y),
            List::Column => g.set_settings_nav_scroll(y),
        }
    }
}

/// What a list that scrolls showed: its page, list or folder ("" while closed), how high its items are and how much
/// room they have.
#[derive(Clone, Debug, Default, PartialEq)]
struct Scrolled {
    key: String,
    content: i32,
    room: i32,
}

/// What the trend chart keeps from one frame to the next.
#[derive(Default)]
struct TrendChart {
    cols: opendm858_dmm::core::columns::Columns,
    hold: AxisHold,
    /// what the trend drew across the band: its plot and labels
    picture: Picture,
    /// the statistics of the window the two cursors set, and what they were taken for: the segment, the window and
    /// the first reading after it (a reading landing in the window moves it)
    window: Option<((u64, u64, u64, u64), opendm858_dmm::core::stats::Stats)>,
    /// the memory, its segment, the REL offset, the column width and whether the chart looked back the axis was held
    /// for: another one (a swap, a clear, REL, another span, a look back or the way back to now) starts it afresh
    held_for: (u64, u64, u64, u64, bool),
    /// the chart's right edge and column width on the last frame, and when they last changed: a chart looked back at
    /// stands still once the finger has left it
    view_at: (i64, u64),
    moved_at: f64,
    /// the slot of the last range set by hand on show: at another one the axis starts afresh
    range_set: Option<i64>,
    /// the histogram's counts, what its chart shows, and the top of its share scale in percent (0: none yet)
    hist: hist::Counts,
    hist_plot: HistPlot,
    hist_top: f64,
    /// the value axis drawn on the last frame (low, high), in the values as shown, and the fitted one it is (all of
    /// it, or a part about its middle that two fingers magnified)
    shown: Option<(f64, f64)>,
    fitted: Option<(f64, f64)>,
}

/// What the 2ND measurement's chart keeps from one frame to the next: its columns, its axis, what it shows, and the
/// memory, its segment and the column width they were made for.
#[derive(Default)]
struct SecondChart {
    cols: opendm858_dmm::core::columns::Columns,
    hold: AxisHold,
    plot: Plot,
    held_for: (u64, u64, u64),
}

impl Binding {
    /// Shows `plot` as the chart at `at` on the screen: drawn into the band under Slint's items when it is not what
    /// is there (`shown`: the last one drawn), and the screen told to draw that place again.
    fn draw_chart<P: PartialEq>(
        &self,
        ui: &MainWindow,
        at: Rect,
        shown: &mut P,
        plot: P,
        draw: impl FnOnce(&P, &mut [u32], usize),
    ) {
        let mut under = self.under.borrow_mut();
        if *shown == plot && under.chart().is_some_and(|c| c == at) {
            return;
        }
        // (where another drawing was across the band - the trend's, labels and all - the whole band is drawn again)
        let elsewhere = under.chart().is_some_and(|c| c != under.clip(at));
        under.draw(at, |px, stride| draw(&plot, px, stride));
        *shown = plot;
        let g = ui.global::<UiMeter>();
        g.set_chart_drawn(self.drawn());
        if elsewhere {
            g.set_band_drawn(self.drawn());
        }
    }

    /// Shows the trend's picture across the band at `at`: drawn into the band when it is not what is there, then
    /// brought to the frame by the screen's next drawing (`SlintView::draw`: straight where nothing lies over it).
    fn draw_picture(&self, at: Rect, shown: &mut Picture, picture: Picture) {
        let mut under = self.under.borrow_mut();
        if *shown == picture && under.chart().is_some_and(|c| c == under.clip(at)) {
            return;
        }
        under.draw(at, |px, stride| picture.draw(px, stride, &self.glyphs));
        *shown = picture;
        self.chart_changed.set(Some(under.clip(at)));
    }

    /// What of the section's band the trend's picture painted anew since the last take, on the screen.
    pub(super) fn take_chart(&self) -> Option<Rect> {
        self.chart_changed.take()
    }

    /// Has the screen draw the section's band again: the picture changed under something that lies over it.
    pub(super) fn redraw_chart(&self, ui: &MainWindow) {
        ui.global::<UiMeter>().set_band_drawn(self.drawn());
    }

    /// No chart in the section's band: its colour where one was, and the screen draws the band again (a trend's
    /// labels were no items of it).
    fn clear_chart(&self, ui: &MainWindow) {
        let mut under = self.under.borrow_mut();
        if under.chart().is_some() {
            under.clear();
            ui.global::<UiMeter>().set_band_drawn(self.drawn());
        }
    }

    /// Keeps `list` scrolled where it is while it shows the same `key` (its page, list or folder; "" while closed): a
    /// new one starts at the top, and items that grew or shrank keep the place within their new end. True for a new
    /// one.
    fn keep_scroll(&self, ui: &MainWindow, list: List, key: String, content: i32, room: i32) -> bool {
        let now = Scrolled { key, content, room };
        let mut s = self.scrolled.borrow_mut();
        let was = &mut s[list as usize];
        if *was == now {
            return false;
        }
        let new = was.key != now.key;
        let y = if new { 0.0 } else { list.scroll(ui).clamp(-((content - room).max(0) as f32), 0.0) };
        list.set_scroll(ui, y);
        *was = now;
        new
    }

    /// Scrolls the list that holds a button labelled `label` until all of it shows (a button scrolled out of its list
    /// is no element Slint's queries find); false when no list that scrolls has one.
    pub fn reveal(&self, ui: &MainWindow, label: &str) -> bool {
        let g = ui.global::<UiMeter>();
        let pane = layout::pane_room(g.get_settings_pending());
        // each list that scrolls: where a button by that label is in it (its top on the screen, not scrolled, and its
        // height), its room's top and height, and the height of all of it
        // (a list's choices: tiles, 48 px or 64, `LIST_GAP` apart)
        let pick_h = g.get_settings_list_pick_h();
        let picks_at = |i: usize| g.get_list_y() + i as f32 * (pick_h + layout::LIST_GAP as f32);
        let found = [
            (
                List::Settings,
                self.set_marks.borrow().iter().find(|m| m.0 == label).map(|m| ((pane.y + m.1) as f32, m.2 as f32)),
                pane.y as f32,
                pane.h as f32,
                g.get_settings_content_height(),
            ),
            (
                List::Drop,
                self.list.iter().find(|b| b.label == label).map(|b| (b.y, b.h)),
                g.get_list_y(),
                g.get_list_height(),
                g.get_list_content_height(),
            ),
            (
                List::Pick,
                self.set_picks.iter().position(|p| p.name == label).map(|i| (picks_at(i), pick_h)),
                g.get_list_y(),
                g.get_list_height(),
                g.get_list_content_height(),
            ),
            (
                List::Column,
                nav_index(label).map(|i| ((layout::PANE.y + i * NAV_PITCH) as f32, NAV_H as f32)),
                layout::PANE.y as f32,
                nav_room() as f32,
                nav_content() as f32,
            ),
        ];
        for (list, at, top, room, content) in found {
            let Some((y, h)) = at else { continue };
            let s = list.scroll(ui);
            let s = if y + s < top {
                top - y
            } else if y + h + s > top + room {
                top + room - (y + h)
            } else {
                s
            };
            list.set_scroll(ui, s.clamp(-(content - room).max(0.0), 0.0));
            return true;
        }
        false
    }

    /// The trend's value axis on show (low, high), as drawn on the last frame.
    #[cfg(test)]
    pub fn shown_axis(&self) -> Option<(f64, f64)> {
        self.chart.borrow().shown
    }

    /// The fitted value axis the one on show is magnified from (low, high), as on the last frame.
    pub fn fitted_axis(&self) -> Option<(f64, f64)> {
        self.chart.borrow().fitted
    }

    /// The texts of the trend's labels as drawn with its chart.
    #[cfg(test)]
    pub(super) fn trend_labels(&self) -> Vec<String> {
        self.chart.borrow().picture.labels.iter().map(|l| l.text.clone()).collect()
    }

    /// The trend's columns as kept from frame to frame: they and the slot of the rightmost, and their width.
    #[cfg(test)]
    pub(super) fn trend_columns(&self) -> (Vec<opendm858_dmm::core::columns::Column>, i64, f64) {
        let c = self.chart.borrow();
        (c.cols.cols.clone(), c.cols.right(), c.cols.dt())
    }

    pub(super) fn new(ui: &MainWindow, aside: super::icons::Aside) -> Self {
        let px = |v: f32| v.round() as i32;
        let bar_band = Rect::new(
            px(ui.get_bar_band_x()),
            px(ui.get_bar_band_y()),
            px(ui.get_bar_band_width()),
            px(ui.get_bar_band_height()),
        );
        // the track with what a limit's line reaches past it: the band's rows, from two columns before its left end
        let bar_at =
            Rect::new(px(ui.get_bar_x()) - bar::SIDE, bar_band.y, ui.get_bar_points() + 2 * bar::SIDE, bar_band.h);
        let b = Self {
            tables: Rc::new(RefCell::new(Tables::default())),
            list: Rc::new(VecModel::default()),
            page: Rc::new(VecModel::default()),
            page_lines: Rc::new(VecModel::default()),
            confirm: Rc::new(VecModel::default()),
            keys: Rc::new(VecModel::default()),
            main_cells: Rc::new(VecModel::default()),
            second_cells: Rc::new(VecModel::default()),
            trust_lines: Rc::new(VecModel::default()),
            power_means: Rc::new(VecModel::default()),
            bar_scale: Rc::new(VecModel::default()),
            chart: RefCell::new(TrendChart::default()),
            chart2: RefCell::new(SecondChart::default()),
            under: RefCell::new(Under::watched(Rect::new(
                ui.get_band_x().round() as i32,
                ui.get_band_y().round() as i32,
                ui.get_band_width().round() as i32,
                ui.get_band_height().round() as i32,
            ))),
            chart_changed: Cell::new(None),
            glyphs: super::glyphs::Glyphs::new(),
            bar_under: RefCell::new(Under::watched(bar_band)),
            bar_at: Cell::new(bar_at),
            bar: Cell::new(None),
            bar_changed: Cell::new(None),
            drawings: Cell::new(0),
            ylabels: Rc::new(VecModel::default()),
            xlabels: Rc::new(VecModel::default()),
            stat_cells: Rc::new(VecModel::default()),
            energy_cells: Rc::new(VecModel::default()),
            ylabels2: Rc::new(VecModel::default()),
            xlabels2: Rc::new(VecModel::default()),
            tiles: Rc::new(VecModel::default()),
            messages: Rc::new(VecModel::default()),
            facts: Rc::new(VecModel::default()),
            commands: Rc::new(VecModel::default()),
            qr: RefCell::default(),
            scrolled: RefCell::default(),
            nav_at: Cell::new(None),
            pictures_of: RefCell::new(None),
            pt_pics_of: RefCell::new(None),
            us_chart: Cell::new(None),
            aside,
            set_nav: Rc::new(VecModel::default()),
            set_cards: Rc::new(VecModel::default()),
            set_titles: Rc::new(VecModel::default()),
            set_rows: Rc::new(VecModel::default()),
            limit_rows: Rc::new(VecModel::default()),
            sensor_rows: Rc::new(VecModel::default()),
            sensor_tiles: Rc::new(VecModel::default()),
            limit_cells: Rc::new(VecModel::default()),
            set_picks: Rc::new(VecModel::default()),
            set_marks: RefCell::default(),
            update_facts: Rc::new(VecModel::default()),
            notes: Rc::new(VecModel::default()),
            notes_of: RefCell::default(),
            pick_cells: Rc::new(VecModel::default()),
            pick_labels: Rc::new(VecModel::default()),
            pick_hand_at: Cell::new((f32::NAN, f32::NAN)),
        };
        let g = ui.global::<UiMeter>();
        g.set_list_items(ModelRc::from(b.list.clone()));
        g.set_settings_nav(ModelRc::from(b.set_nav.clone()));
        g.set_settings_cards(ModelRc::from(b.set_cards.clone()));
        g.set_settings_titles(ModelRc::from(b.set_titles.clone()));
        g.set_settings_rows(ModelRc::from(b.set_rows.clone()));
        g.set_pick_cells(ModelRc::from(b.pick_cells.clone()));
        g.set_pick_labels(ModelRc::from(b.pick_labels.clone()));
        g.set_limit_rows(ModelRc::from(b.limit_rows.clone()));
        g.set_sensor_rows(ModelRc::from(b.sensor_rows.clone()));
        g.set_sensor_tiles(ModelRc::from(b.sensor_tiles.clone()));
        g.set_limit_cells(ModelRc::from(b.limit_cells.clone()));
        g.set_settings_list(ModelRc::from(b.set_picks.clone()));
        g.set_page_items(ModelRc::from(b.page.clone()));
        g.set_page_lines(ModelRc::from(b.page_lines.clone()));
        g.set_browse_confirm_items(ModelRc::from(b.confirm.clone()));
        g.set_update_facts(ModelRc::from(b.update_facts.clone()));
        g.set_update_lines(ModelRc::from(b.notes.clone()));
        g.set_kb_keys(ModelRc::from(b.keys.clone()));
        g.set_main_cells(ModelRc::from(b.main_cells.clone()));
        g.set_second_cells(ModelRc::from(b.second_cells.clone()));
        g.set_trust_lines(ModelRc::from(b.trust_lines.clone()));
        g.set_power_means(ModelRc::from(b.power_means.clone()));
        g.set_bar_scale(ModelRc::from(b.bar_scale.clone()));
        g.set_trend_ylabels(ModelRc::from(b.ylabels.clone()));
        g.set_trend_xlabels(ModelRc::from(b.xlabels.clone()));
        g.set_stat_cells(ModelRc::from(b.stat_cells.clone()));
        g.set_energy_cells(ModelRc::from(b.energy_cells.clone()));
        g.set_second_ylabels(ModelRc::from(b.ylabels2.clone()));
        g.set_second_xlabels(ModelRc::from(b.xlabels2.clone()));
        g.set_curtain_tiles(ModelRc::from(b.tiles.clone()));
        g.set_curtain_messages(ModelRc::from(b.messages.clone()));
        g.set_curtain_facts(ModelRc::from(b.facts.clone()));
        g.set_curtain_commands(ModelRc::from(b.commands.clone()));
        b
    }

    /// The curtain's sheet, `reveal` lines of it down, lies over the whole of the bar graph's track.
    pub(super) fn bar_covered(&self, reveal: i32) -> bool {
        let at = self.bar_at.get();
        reveal >= at.y + at.h
    }

    /// The bargraph alone: what a frame between the paced ones shows (live.rs). Its scale and the limits' values
    /// are the screen's; its track is painted into the band under the screen's items, where it is another than the
    /// one there, and what that changed is kept for the frame ([`Binding::take_bar`]).
    pub(super) fn push_bar(&self, ui: &MainWindow, app: &App) {
        let at = self.bar_at.get();
        let bar = reading::push_bar(ui, app, &self.bar_scale, at.x + bar::SIDE, at.h - 2 * bar::REACH);
        let mut under = self.bar_under.borrow_mut();
        // the track that is there: none once the band was another colour
        let was = self.bar.get().filter(|_| under.chart() == Some(at));
        let changed = match (bar, was) {
            (None, _) if under.chart().is_none() => None,
            (None, _) => {
                // a function without a bar: the card's colour
                under.clear();
                Some(at)
            }
            (Some(b), Some(was)) => b.differs(&was).map(|r| {
                under.draw(at, |px, stride| b.paint(px, stride, r.x..r.x + r.w));
                Rect::new(at.x + r.x, at.y + r.y, r.w, r.h)
            }),
            (Some(b), None) => {
                under.draw(at, |px, stride| b.paint(px, stride, 0..b.size().0));
                Some(at)
            }
        };
        self.bar.set(bar);
        if let Some(r) = changed {
            self.bar_changed.set(Some(self.bar_changed.get().map_or(r, |c| {
                let (x, y) = (c.x.min(r.x), c.y.min(r.y));
                Rect::new(x, y, (c.x + c.w).max(r.x + r.w) - x, (c.y + c.h).max(r.y + r.h) - y)
            })));
        }
    }

    /// What of the bar graph's band was painted anew since the last take, on the screen: to be brought to the frame.
    pub(super) fn take_bar(&self) -> Option<Rect> {
        self.bar_changed.take()
    }

    /// Has the screen draw `r` of the bar graph's band again: its track changed there under something that lies over
    /// it, which the screen draws over the band's pixels as over any background.
    pub(super) fn redraw_bar(&self, ui: &MainWindow, r: Rect) {
        let band = self.bar_under.borrow().band();
        let g = ui.global::<UiMeter>();
        g.set_bar_drawn_x((r.x - band.x) as f32);
        g.set_bar_drawn_y((r.y - band.y) as f32);
        g.set_bar_drawn_width(r.w as f32);
        g.set_bar_drawn_height(r.h as f32);
        g.set_bar_drawn(self.drawn());
    }

    /// Shows `app` in `ui`.
    pub(super) fn push(&self, ui: &MainWindow, app: &App) {
        self.push_under(ui, app);
        for part in Part::ALL {
            self.push_part(ui, app, part);
        }
    }

    /// What the screen has under its items, as `app` has it: the bands the charts and the bar graph's track are drawn
    /// into in the panel's colour, and there only while the section and the reading card are (a page takes their
    /// place otherwise). Before any part of a frame is drawn: whichever part's drawing reaches a band first must
    /// find it so. A band that is another one - on, off, or another colour - is no change of any item, so the screen
    /// is told to draw its place again (as a chart's: `draw_chart`). A chart or a track on another colour is drawn
    /// again with its part: it names the colour it is on.
    pub(super) fn push_under(&self, ui: &MainWindow, app: &App) {
        let on = Self::body_in_sight(app);
        let panel = app.theme.panel;
        let mut changed = false;
        // the reading card's band (the bar graph off: none, and the section takes the room): the section's band is
        // then elsewhere, and is the band there - its chart drawn into it whole by the part that draws it
        let card_band = app.card_band();
        let g = ui.global::<UiMeter>();
        if g.get_card_band() != card_band {
            g.set_card_band(card_band);
        }
        // the limits' row over the bar while the limit test is on: without it the bar (and its band) moves up
        if g.get_bar_labels() != app.meter.limits().on {
            g.set_bar_labels(app.meter.limits().on);
        }
        let px = |v: f32| v.round() as i32;
        let band =
            Rect::new(px(ui.get_band_x()), px(ui.get_band_y()), px(ui.get_band_width()), px(ui.get_band_height()));
        if self.under.borrow().band() != band {
            *self.under.borrow_mut() = Under::watched(band);
            changed = true;
        }
        let bar_band = Rect::new(
            px(ui.get_bar_band_x()),
            px(ui.get_bar_band_y()),
            px(ui.get_bar_band_width()),
            px(ui.get_bar_band_height()),
        );
        if self.bar_under.borrow().band() != bar_band {
            *self.bar_under.borrow_mut() = Under::watched(bar_band);
            self.bar_at.set(Rect::new(
                px(ui.get_bar_x()) - bar::SIDE,
                bar_band.y,
                ui.get_bar_points() + 2 * bar::SIDE,
                bar_band.h,
            ));
            // (the track is painted whole into the new band)
            self.bar.set(None);
            changed = true;
        }
        for (under, shown) in [(&self.under, on), (&self.bar_under, on && card_band)] {
            let mut under = under.borrow_mut();
            changed |= under.show(shown);
            changed |= under.ground([(panel >> 16) as u8, (panel >> 8) as u8, panel as u8]);
        }
        if changed {
            ui.global::<UiMeter>().set_band_drawn(self.drawn());
        }
    }

    /// The reading card and the section are in sight: not under a page, nor under the curtain's sheet all the way
    /// down, nor under the settings. Else their bands are off, the section is not worked out at all (its chart is the
    /// most there is to set, a frame's worth of work for nothing), and the bar graph has no frames of its own.
    pub(super) fn body_in_sight(app: &App) -> bool {
        app.screen == Screen::Main && app.curtain_reveal() < crate::app::SHEET && app.settings_page().is_none()
    }

    /// A colour that draws nothing, and another one each time: set on a rectangle of the screen, it has that place
    /// drawn again - what is under the screen's items first.
    fn drawn(&self) -> Color {
        let n = self.drawings.get().wrapping_add(1);
        self.drawings.set(n);
        Color::from_argb_u8(0, 0, 0, n)
    }

    /// Shows one part of `app` in `ui`. A frame is drawn a part at a time (`SlintView::render`): the renderer keeps
    /// what one drawing changes in three rectangles at most and merges the rest into them, so the digits, the bar and
    /// the trend changing in one drawing take the screen between them along. Drawn apart, each takes its own.
    pub(super) fn push_part(&self, ui: &MainWindow, app: &App, part: Part) {
        match part {
            Part::Reading => {
                set_theme(ui, &app.theme);
                push_rail(ui, app, &mut self.tables.borrow_mut());
                push_reading(ui, app, self);
                // the key of the function measured; the counter key's name, the variant it stands for now (the
                // resistance key reads RES whichever it measures: the card's 4W says which)
                let function = app.meter.settings().function;
                let index = layout::FN_ROW.iter().position(|&f| f == App::key_of(function)).map_or(-1, |i| i as i32);
                let g = ui.global::<UiMeter>();
                g.set_function_index(index);
                g.set_counter_key(app.key_function(Function::Freq).name().into());
            }
            Part::Bar => self.push_bar(ui, app),
            Part::Rest => {
                if Self::body_in_sight(app) {
                    push_section(ui, app, self);
                }
                self.push_over(ui, app);
            }
        }
    }
}

/// Makes `model` show `rows`, touching only the rows that changed: only their items are drawn again.
fn sync_rows<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: impl IntoIterator<Item = T>) {
    let mut n = 0;
    for (i, row) in rows.into_iter().enumerate() {
        if i < model.row_count() {
            if model.row_data(i).as_ref() != Some(&row) {
                model.set_row_data(i, row);
            }
        } else {
            model.push(row);
        }
        n = i + 1;
    }
    while model.row_count() > n {
        model.remove(model.row_count() - 1);
    }
}

/// Makes `model` show `buttons`, touching only the rows that changed; returns their actions.
fn sync(model: &VecModel<ButtonData>, buttons: &[Button]) -> Vec<Action> {
    sync_rows(
        model,
        buttons.iter().map(|b| ButtonData {
            label: b.label.replace('\n', " ").into(),
            text: b.label.as_str().into(),
            value: b.value.as_str().into(),
            active: b.active,
            x: b.rect.x as f32,
            y: b.rect.y as f32,
            w: b.rect.w as f32,
            h: b.rect.h as f32,
        }),
    );
    buttons.iter().map(|b| b.action).collect()
}

fn color_of(v: u32) -> Color {
    Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn set_theme(ui: &MainWindow, t: &Theme) {
    let g = ui.global::<UiTheme>();
    g.set_bg(color_of(t.bg));
    g.set_bar(color_of(t.bar));
    g.set_panel(color_of(t.panel));
    g.set_panel_border(color_of(t.panel_border));
    g.set_btn(color_of(t.btn));
    g.set_btn_border(color_of(t.btn_border));
    g.set_btn_active(color_of(t.btn_active));
    g.set_btn_active_border(color_of(t.btn_active_border));
    g.set_btn_on(color_of(t.btn_on));
    g.set_btn_on_fg(color_of(t.btn_on_fg));
    g.set_btn_on_border(color_of(t.btn_on_border));
    g.set_text(color_of(t.text));
    g.set_label(color_of(t.label));
    g.set_dim(color_of(t.dim));
    g.set_accent(color_of(t.accent));
    g.set_reading(color_of(t.reading));
    g.set_value(color_of(t.value));
    g.set_value_fg(color_of(t.value_fg));
    g.set_plot(color_of(t.plot));
    g.set_bar_fill(color_of(t.bar_fill));
    g.set_ok(color_of(t.ok));
    g.set_warn(color_of(t.warn));
    g.set_danger(color_of(t.danger));
    g.set_unlit(color_of(t.unlit));
    g.set_hold(color_of(t.hold()));
    g.set_pass(color_of(t.pass));
    g.set_pass_fg(color_of(Theme::on_fill(t.pass)));
    g.set_fail(color_of(t.fail));
    g.set_fail_fg(color_of(Theme::on_fill(t.fail)));
    g.set_limit(color_of(t.limit));
    g.set_radius(t.radius as f32);
}
