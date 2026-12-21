// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The App's state into the Slint globals, once per frame. A property set to the value it already has costs
//! nothing and redraws nothing, so everything is simply set every frame; the repeated rows change only where they
//! differ.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use opendm858_dmm::{Calculation, Function, Range, Rate};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::actions::Tables;
use super::bar::{self, Bar};
use super::hist;
use super::plot::{Arrow, ColPx, HistPlot, Label, Mark, Picture, Plot};
use super::scale::{self, AxisHold};
use super::under::{self, Under};
use opendm858_render::Rect;
use super::{AxisLabel, BarLabel, ButtonData, KeyData, LimitMark, MainWindow, Meter as UiMeter, PageLine, StatCell, Theme as UiTheme};
use super::{CalMark, LimitRuler};
use super::{CurtainCommand, CurtainFact, CurtainMessage, CurtainTile};
use super::{SettingsCard, SettingsNav, SettingsPick, SettingsRow, SettingsTitle};
use super::{DialLabel, PickCell};
use crate::app::settings::{self, Kind};
use crate::app::{full_scale_label, Action, App, ListKind, Overlay, Places, Screen, Section, SettingsSection, Severity, TrendScale, DEFAULT_VALUE_FACE};
use super::layout::{self, Button};
use crate::theme::Theme;

/// A part of the screen, shown and drawn on its own ([`Binding::push_part`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// The rail, the reading with its uncertainty and its unit, and the function keys.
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
    /// the values, a character a cell; the lines under the uncertainty; the bar graph's scale
    main_cells: Rc<VecModel<SharedString>>,
    second_cells: Rc<VecModel<SharedString>>,
    trust_lines: Rc<VecModel<SharedString>>,
    /// the power functions' reason lines, in the uncertainty's place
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
    /// the settings: the column of sections, the pane's cards, titles and rows, a list's choices over them; and where
    /// each control of the pane is, by what a script presses it by (its label, its top from the content's top and its
    /// height), for [`Binding::reveal`]
    set_nav: Rc<VecModel<SettingsNav>>,
    set_cards: Rc<VecModel<SettingsCard>>,
    set_titles: Rc<VecModel<SettingsTitle>>,
    set_rows: Rc<VecModel<SettingsRow>>,
    /// The Limits view's rows (the test and its limits), and its counts.
    limit_rows: Rc<VecModel<SettingsRow>>,
    limit_cells: Rc<VecModel<StatCell>>,
    set_picks: Rc<VecModel<SettingsPick>>,
    set_marks: RefCell<Vec<(String, i32, i32)>>,
    /// the popup of a newer release: its buttons; What's new: its lines, and the release they are of
    update: Rc<VecModel<ButtonData>>,
    notes: Rc<VecModel<PageLine>>,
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
            List::Notes => "NotesPage::flick",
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
            List::Notes => g.get_notes_scroll(),
            List::Column => g.get_settings_nav_scroll(),
        }
    }

    pub(super) fn set_scroll(self, ui: &MainWindow, y: f32) {
        let g = ui.global::<UiMeter>();
        match self {
            List::Settings => g.set_settings_scroll(y),
            List::Drop | List::Pick => g.set_list_scroll(y),
            List::Notes => g.set_notes_scroll(y),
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
    fn draw_chart<P: PartialEq>(&self, ui: &MainWindow, at: Rect, shown: &mut P, plot: P, draw: impl FnOnce(&P, &mut [u32], usize)) {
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
    /// brought to the frame by the screen's next drawing ([`SlintView::draw`]: straight where nothing lies over it).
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

    /// Scrolls the list that holds a button labelled `label` until all of it shows (a button scrolled out of its list is
    /// no element Slint's queries find); false when no list that scrolls has one.
    pub fn reveal(&self, ui: &MainWindow, label: &str) -> bool {
        let g = ui.global::<UiMeter>();
        let pane = layout::pane_room(g.get_settings_pending());
        // each list that scrolls: where a button by that label is in it (its top on the screen, not scrolled, and its
        // height), its room's top and height, and the height of all of it
        // (a list's choices: a row high, 56 px or 72, 8 px apart)
        let pick_h = g.get_settings_list_pick_h();
        let picks_at = |i: usize| g.get_list_y() + i as f32 * (pick_h + 8.0);
        let found = [
            (List::Settings, self.set_marks.borrow().iter().find(|m| m.0 == label).map(|m| ((pane.y + m.1) as f32, m.2 as f32)), pane.y as f32, pane.h as f32, g.get_settings_content_height()),
            (List::Drop, self.list.iter().find(|b| b.label == label).map(|b| (b.y, b.h)), g.get_list_y(), g.get_list_height(), g.get_list_content_height()),
            (List::Pick, self.set_picks.iter().position(|p| p.name == label).map(|i| (picks_at(i), pick_h)), g.get_list_y(), g.get_list_height(), g.get_list_content_height()),
            (List::Column, nav_index(label).map(|i| ((layout::PANE.y + i * NAV_PITCH) as f32, NAV_H as f32)), layout::PANE.y as f32, nav_room() as f32, nav_content() as f32),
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

    /// What's new: the notes of the release on offer as lines, made when the release changes; a new one starts at the
    /// top.
    fn push_notes(&self, ui: &MainWindow, app: &App) {
        let g = ui.global::<UiMeter>();
        let release = app.ota.release().filter(|_| app.screen == Screen::Notes);
        g.set_notes_shown(release.is_some());
        let Some(r) = release else {
            self.keep_scroll(ui, List::Notes, String::new(), 0, 0);
            return;
        };
        const LINE: i32 = 22;
        if *self.notes_of.borrow() != r.tag {
            *self.notes_of.borrow_mut() = r.tag.clone();
            g.set_notes_title(format!("What's new in {} ({})", r.version, r.date).into());
            let notes = if r.notes.trim().is_empty() { "No notes with this release." } else { r.notes.as_str() };
            let lines = crate::app::note_lines(notes, 118);
            g.set_notes_content_height((lines.len() as i32 * LINE + 8) as f32);
            sync_rows(
                &self.notes,
                lines.into_iter().enumerate().map(|(i, (heading, text))| PageLine {
                    key: SharedString::new(),
                    text: text.into(),
                    kind: if heading { 2 } else { 0 },
                    base: (16 + i as i32 * LINE) as f32,
                }),
            );
        }
        // the notes' room (ui/pages.slint `NotesPage`): the body less the title's and the Back button's
        let room = 478 - 44 - 44 - 2 * 16;
        let content = g.get_notes_content_height() as i32;
        self.keep_scroll(ui, List::Notes, r.tag.clone(), content, room);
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

    pub(super) fn new(ui: &MainWindow) -> Self {
        let px = |v: f32| v.round() as i32;
        let bar_band = Rect::new(px(ui.get_bar_band_x()), px(ui.get_bar_band_y()), px(ui.get_bar_band_width()), px(ui.get_bar_band_height()));
        // the track with what a limit's line reaches past it: the band's rows, from two columns before its left end
        let bar_at = Rect::new(px(ui.get_bar_x()) - bar::SIDE, bar_band.y, ui.get_bar_points() + 2 * bar::SIDE, bar_band.h);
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
            set_nav: Rc::new(VecModel::default()),
            set_cards: Rc::new(VecModel::default()),
            set_titles: Rc::new(VecModel::default()),
            set_rows: Rc::new(VecModel::default()),
            limit_rows: Rc::new(VecModel::default()),
            limit_cells: Rc::new(VecModel::default()),
            set_picks: Rc::new(VecModel::default()),
            set_marks: RefCell::default(),
            update: Rc::new(VecModel::default()),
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
        g.set_limit_cells(ModelRc::from(b.limit_cells.clone()));
        g.set_settings_list(ModelRc::from(b.set_picks.clone()));
        g.set_page_items(ModelRc::from(b.page.clone()));
        g.set_page_lines(ModelRc::from(b.page_lines.clone()));
        g.set_browse_confirm_items(ModelRc::from(b.confirm.clone()));
        g.set_update_items(ModelRc::from(b.update.clone()));
        g.set_notes_lines(ModelRc::from(b.notes.clone()));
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

    /// The Limits view's rows while it is on show and the settings are shut: the test and its limits as Settings >
    /// Measurement has them, without their lines, drawn by the settings' row components (the view places them) and
    /// their taps found in the same tables - which the settings, shut, left empty.
    fn push_limit_rows(&self, app: &App, tables: &mut Tables) {
        if app.section_shown() != Section::Limits || app.settings_page().is_some() {
            sync_rows(&self.limit_rows, []);
            return;
        }
        let (test, _) = settings::limit_rows(app, false);
        sync_rows(&self.limit_rows, test.iter().map(|r| settings_row(r, 0, layout::row_h(r), None)));
        tables.settings_rows = test.iter().map(|r| if r.off { None } else { r.kind.action() }).collect();
        tables.settings_options = test.iter().map(|_| Vec::new()).collect();
    }

    /// The settings, while they are open: the title, the column of sections with their dots, the pane's cards, titles
    /// and rows (`layout::settings_view`), and the bar of changes that wait for APPLY.
    fn push_settings(&self, ui: &MainWindow, app: &App, tables: &mut Tables) {
        let g = ui.global::<UiMeter>();
        let Some(page) = app.settings_page() else {
            self.nav_at.set(None);
            g.set_settings_shown(false);
            sync_rows(&self.set_rows, []);
            sync_rows(&self.set_cards, []);
            sync_rows(&self.set_titles, []);
            tables.settings_rows.clear();
            tables.settings_options.clear();
            self.set_marks.borrow_mut().clear();
            self.keep_scroll(ui, List::Settings, String::new(), 0, 0);
            return;
        };
        g.set_settings_shown(true);
        let dots = settings::dots(app);
        sync_rows(
            &self.set_nav,
            SettingsSection::ALL.iter().zip(dots).map(|(s, dot)| SettingsNav {
                name: s.name().into(),
                icon_col: s.icon().0,
                icon_row: s.icon().1,
                dot: match dot {
                    None => 0,
                    Some(Severity::Info) => 2,
                    Some(_) => 1,
                },
            }),
        );
        g.set_settings_at(page.section.index() as i32);
        let at = page.section.index();
        if self.nav_at.get() != Some(at) {
            self.nav_at.set(Some(at));
            let (top, s) = ((at as i32 * NAV_PITCH) as f32, List::Column.scroll(ui));
            let s = if top + s < 0.0 { -top } else if top + NAV_H as f32 + s > nav_room() as f32 { nav_room() as f32 - top - NAV_H as f32 } else { s };
            List::Column.set_scroll(ui, s.clamp(-((nav_content() - nav_room()).max(0) as f32), 0.0));
        }
        // the breadcrumb: the section and every page down to the open one - the open one by its title where that is
        // its own (a folder of the stick); nothing on a section, whose title is "Settings"
        let crumbs = if page.sub.is_some() { page.crumbs() } else { Vec::new() };
        let n = crumbs.len();
        let words: Vec<SharedString> = crumbs
            .iter()
            .enumerate()
            .map(|(i, (w, p))| match p.sub {
                Some(sub @ settings::Sub::Files) if i + 1 == n => app.page_title(sub).into(),
                _ => w.as_str().into(),
            })
            .collect();
        g.set_settings_crumbs(ModelRc::new(VecModel::from(words)));
        tables.crumbs = crumbs.iter().map(|(_, p)| Action::SettingsOpen(*p)).collect();
        let view = layout::settings_view(app, page);
        let open = match app.overlays().last() {
            Some(Overlay::List(kind)) => Some(*kind),
            _ => None,
        };
        sync_rows(
            &self.set_cards,
            view.cards.iter().map(|c| SettingsCard {
                y: c.y as f32,
                h: c.h as f32,
                report: c.report.is_some(),
                sev: c.report.as_ref().map_or(0, |(s, _)| if *s == Severity::Info { 2 } else { 1 }),
                text: c.report.as_ref().map_or("", |(_, t)| t.as_str()).into(),
            }),
        );
        sync_rows(&self.set_titles, view.titles.iter().map(|(y, t)| SettingsTitle { y: *y as f32, text: t.as_str().into() }));
        sync_rows(&self.set_rows, view.rows.iter().map(|r| settings_row(&r.row, r.y, r.h, open)));
        tables.settings_rows = view.rows.iter().map(|r| if r.row.off { None } else { r.row.kind.action() }).collect();
        tables.settings_options = view
            .rows
            .iter()
            .map(|r| match &r.row.kind {
                Kind::Choice { options, .. } if !r.row.off => options.iter().map(|o| o.1).collect(),
                // a measurement's menu, its one option
                Kind::CalItem { menu: Some(m), .. } if !r.row.off => vec![*m],
                // a folder's column heads; a line's menu
                Kind::FileHead { .. } => {
                    use crate::app::stick_files::SortBy;
                    [SortBy::Name, SortBy::Size, SortBy::Time].into_iter().map(Action::FilesSort).collect()
                }
                Kind::FileLine { menu: Some(m), .. } => vec![*m],
                _ => Vec::new(),
            })
            .collect();
        // a range's page: its points on its scale
        let marks: Vec<CalMark> = match page.sub {
            Some(settings::Sub::CalRange(at)) => {
                let fs = at.file_fs();
                let share = |v: f64| if at.two_way() { (v + 1.3 * fs) / (2.6 * fs) } else { v / (1.3 * fs) };
                use crate::app::calibration::ValueKey;
                use opendm858_hal::dm858::calibration::Choice;
                app.cal
                    .values(at)
                    .iter()
                    .map(|v| CalMark {
                        at: share(v.nominal).clamp(0.0, 1.0) as f32,
                        kind: match (v.key, v.choice) {
                            (ValueKey::Place(_), _) => 3,
                            (_, Choice::Mine(_)) => 2,
                            (_, Choice::Inactive) => 1,
                            _ => 0,
                        },
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        g.set_cal_marks(ModelRc::new(VecModel::from(marks)));
        // the page's wiring, drawn
        if let Some(w) = view.rows.iter().find_map(|r| match &r.row.kind {
            Kind::Wiring(w) => Some(w),
            _ => None,
        }) {
            g.set_wiring(super::wiring::scene(w));
        }
        // what a script presses, and where it is
        *self.set_marks.borrow_mut() = view
            .rows
            .iter()
            .flat_map(|r| {
                let labels: Vec<String> = match &r.row.kind {
                    Kind::Choice { options, .. } => options.iter().map(|(o, _)| format!("{}: {o}", r.row.label)).collect(),
                    Kind::FileHead { .. } => FILE_HEADS.iter().map(|h| format!("{}: {h}", r.row.label)).collect(),
                    Kind::FileLine { menu: Some(_), .. } => vec![r.row.label.clone(), format!("{}: menu", r.row.label)],
                    Kind::Fact { .. } | Kind::TextLine { .. } => Vec::new(),
                    _ => vec![r.row.label.clone()],
                };
                labels.into_iter().map(move |l| (l, r.y, r.h))
            })
            .collect();
        g.set_settings_content_height(view.content as f32);
        g.set_settings_pending(view.pending);
        self.keep_scroll(ui, List::Settings, page.word(), view.content, layout::pane_room(view.pending).h);
    }

    /// The curtain, while any of its sheet is in sight: how much of it, its head, its tiles, and its messages or the
    /// pane in their place (`layout::curtain_tiles`, `App::messages`, `layout::curtain_pane`).
    fn push_curtain(&self, ui: &MainWindow, app: &App, tables: &mut Tables) {
        let g = ui.global::<UiMeter>();
        let reveal = app.curtain_reveal();
        g.set_curtain_reveal(reveal as f32);
        g.set_curtain_stage(layout::CURTAIN_STAGES.iter().filter(|line| reveal >= **line).count() as i32);
        let Some(pane) = app.curtain_shown() else {
            g.set_curtain_open(false);
            return;
        };
        g.set_curtain_open(true);
        // the time and the date in the meter's own time; a clock that lost its time says so instead of 1970
        let now = app.local();
        let (time, date) = if app.clock_is_set() { (now.hour_minute(), now.long_date()) } else { ("--:--".into(), "the clock is not set".into()) };
        g.set_curtain_time(time.into());
        g.set_curtain_date(date.into());
        let tiles = layout::curtain_tiles(app);
        sync_rows(
            &self.tiles,
            tiles.iter().map(|t| {
                let (state, state2) = t.state.split_once('\n').unwrap_or((t.state.as_str(), ""));
                CurtainTile {
                    icon_col: t.icon.0,
                    icon_row: t.icon.1,
                    name: t.name.into(),
                    state: state.into(),
                    state2: state2.into(),
                    on: t.on,
                    open: t.open,
                    opens: t.opens,
                    warn: t.warn,
                    off: t.off,
                }
            }),
        );
        tables.tiles = tiles.iter().map(|t| t.action).collect();
        g.set_curtain_pane(pane.map_or(-1, |p| crate::app::Pane::ALL.iter().position(|x| *x == p).unwrap_or(0) as i32));
        g.set_curtain_title(pane.map_or("Messages", |p| p.title()).into());
        let (word, head) = match pane {
            Some(_) => ("CLOSE", Action::CurtainPaneClose),
            None if app.has_events() => ("CLEAR ALL", Action::MessagesClear),
            None => ("", Action::Nop),
        };
        g.set_curtain_head_command(word.into());
        tables.curtain_head = head;
        // the messages, or the pane in their place
        let messages = if pane.is_none() { app.messages() } else { Vec::new() };
        sync_rows(
            &self.messages,
            messages.iter().map(|m| CurtainMessage {
                severity: m.severity as i32,
                text: m.text.as_str().into(),
                detail: m.detail.as_str().into(),
                command: m.command.map_or("", |c| c.0).into(),
                opens: m.pane.is_some(),
            }),
        );
        tables.messages = messages.iter().map(|m| (m.pane.map(Action::CurtainPane), m.command.map(|c| c.1))).collect();
        let view = pane.map(|p| layout::curtain_pane(app, p)).unwrap_or_default();
        sync_rows(&self.facts, view.facts.iter().map(|(name, value, warn)| CurtainFact { name: name.into(), value: value.into(), warn: *warn }));
        g.set_curtain_note(view.note.as_str().into());
        sync_rows(&self.commands, view.commands.iter().map(|(label, _, armed)| CurtainCommand { label: label.into(), armed: *armed }));
        tables.pane_commands = view.commands.iter().map(|c| c.1).collect();
        // the code to scan: made anew only when its text is another
        let text = view.qr.unwrap_or_default();
        let picture = (!text.is_empty()).then(|| super::qr::picture(&text, 4)).flatten();
        g.set_curtain_qr_shown(picture.is_some());
        if *self.qr.borrow() != text {
            if let Some((px, side)) = picture {
                let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px, side as u32, side as u32);
                g.set_curtain_qr(slint::Image::from_rgba8(buffer));
            }
            *self.qr.borrow_mut() = text;
        }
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
        let bar = push_bar(ui, app, &self.bar_scale, at.x + bar::SIDE, at.h - 2 * bar::REACH);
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
        if g.get_bar_labels() != app.limit_on {
            g.set_bar_labels(app.limit_on);
        }
        let px = |v: f32| v.round() as i32;
        let band = Rect::new(px(ui.get_band_x()), px(ui.get_band_y()), px(ui.get_band_width()), px(ui.get_band_height()));
        if self.under.borrow().band() != band {
            *self.under.borrow_mut() = Under::watched(band);
            changed = true;
        }
        let bar_band = Rect::new(px(ui.get_bar_band_x()), px(ui.get_bar_band_y()), px(ui.get_bar_band_width()), px(ui.get_bar_band_height()));
        if self.bar_under.borrow().band() != bar_band {
            *self.bar_under.borrow_mut() = Under::watched(bar_band);
            self.bar_at.set(Rect::new(px(ui.get_bar_x()) - bar::SIDE, bar_band.y, ui.get_bar_points() + 2 * bar::SIDE, bar_band.h));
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
        matches!(app.screen, Screen::Main | Screen::Notes) && app.curtain_reveal() < crate::app::SHEET && app.settings_page().is_none()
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

    /// What is open over the screen or in the reading's place: the lists, the menu, a screen in the body, the update
    /// browser and popup, the keyboard, the toast.
    pub(super) fn push_over(&self, ui: &MainWindow, app: &App) {
        let g = ui.global::<UiMeter>();
        let mut tables = self.tables.borrow_mut();
        let top = app.overlays().last();

        // the list on top: one of the settings' over them, else one of the rail's or the curtain's
        let settings_list = match top {
            Some(Overlay::List(kind)) if app.settings_page().is_some() => {
                layout::settings_list(app, *kind, List::Settings.scroll(ui).round() as i32).map(|l| (*kind, l))
            }
            _ => None,
        };
        g.set_settings_list_open(settings_list.is_some());
        if let Some((kind, l)) = settings_list {
            g.set_list_x(l.at.x as f32);
            g.set_list_y(l.at.y as f32);
            g.set_list_width(l.at.w as f32);
            g.set_list_height(l.at.h as f32);
            g.set_list_content_height(l.content as f32);
            g.set_settings_list_pick_h(l.pick_h as f32);
            if self.keep_scroll(ui, List::Drop, format!("settings {kind:?}"), l.content, l.at.h) {
                // a list just opened shows its current choice: in the middle of its room, where it scrolls
                let on = l.picks.iter().position(|p| p.on).unwrap_or(0) as i32 * (l.pick_h + 8);
                List::Drop.set_scroll(ui, (l.at.h / 2 - l.pick_h / 2 - on).clamp(-(l.content - l.at.h).max(0), 0) as f32);
            }
            let rgb = |c: u32| Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8);
            sync_rows(
                &self.set_picks,
                l.picks.iter().map(|p| {
                    let [c0, c1, c2, c3] = p.swatch.unwrap_or_default().map(rgb);
                    SettingsPick { name: p.name.as_str().into(), note: p.note.as_str().into(), face: p.face.as_str().into(), on: p.on, swatch: p.swatch.is_some(), c0, c1, c2, c3 }
                }),
            );
            tables.list = l.picks.iter().map(|p| p.action).collect();
            sync_rows(&self.list, []);
            g.set_list_open(false);
        } else {
            sync_rows(&self.set_picks, []);
        }
        match top {
            Some(Overlay::List(_)) if g.get_settings_list_open() => {}
            Some(Overlay::List(kind)) => {
                let items = layout::list_items(app, *kind);
                let x0 = items.iter().map(|b| b.rect.x).min().unwrap_or(0);
                let y0 = items.iter().map(|b| b.rect.y).min().unwrap_or(0);
                let x1 = items.iter().map(|b| b.rect.x + b.rect.w).max().unwrap_or(0);
                let y1 = items.iter().map(|b| b.rect.y + b.rect.h).max().unwrap_or(0);
                // its rows end with the body at the latest - over the curtain with the curtain's tiles, which
                // leaves its handle free: a longer list scrolls
                let shown = y1.min(if app.curtain().is_some() { layout::CURTAIN_LIST_END } else { layout::LIST_END });
                g.set_list_x(x0 as f32);
                g.set_list_y(y0 as f32);
                g.set_list_width((x1 - x0) as f32);
                g.set_list_height((shown - y0) as f32);
                g.set_list_content_height((y1 - y0) as f32);
                if self.keep_scroll(ui, List::Drop, format!("{kind:?}"), y1 - y0, shown - y0) {
                    // a list just opened shows its current choice: scrolled no further than brings it in
                    let below = items.iter().find(|b| b.active).map_or(0, |b| b.rect.y + b.rect.h - shown);
                    List::Drop.set_scroll(ui, -(below.max(0) as f32));
                }
                g.set_list_anchor(match kind {
                    ListKind::Range | ListKind::Sensor => 1,
                    ListKind::Rate => 2,
                    ListKind::Math => 3,
                    _ => 0,
                });
                // network names are longer than "Mega" - the WiFi list's type is smaller
                g.set_list_font(match kind {
                    ListKind::Range | ListKind::Rate | ListKind::Math | ListKind::Sensor => 14.0,
                    _ => 18.0,
                });
                tables.list = sync(&self.list, &items);
                g.set_list_open(true);
            }
            _ => {
                tables.list = sync(&self.list, &[]);
                g.set_list_open(false);
                self.keep_scroll(ui, List::Drop, String::new(), 0, 0);
            }
        }
        // the settings, under a list or the keyboard opened from them; the Limits view's rows, while they are shut
        self.push_settings(ui, app, &mut tables);
        self.push_picker(&ui.global::<UiMeter>(), app);
        self.push_limit_rows(app, &mut tables);
        g.set_brightness(app.brightness as i32);
        self.push_curtain(ui, app, &mut tables);

        let shown = !matches!(app.screen, Screen::Main | Screen::Notes);
        g.set_page_shown(shown);
        let (title, lines) = if shown { page_text(app) } else { (String::new(), Vec::new()) };
        g.set_page_title(title.into());
        sync_lines(&self.page_lines, lines);
        tables.page = sync(&self.page, &if shown { layout::body(app) } else { Vec::new() });

        g.set_power_shown(app.power_menu_open());
        // the calibration's measurement popup
        // (under an open power menu the measurement's popup hides, as the update's does)
        match app.pop_view().filter(|_| !app.power_menu_open()) {
            Some(v) => {
                g.set_pop_shown(true);
                g.set_pop_tab(i32::from(v.tab == crate::app::calibration::PopTab::Help));
                g.set_pop_title(v.title.into());
                g.set_pop_sub(v.sub.into());
                g.set_pop_added(v.added);
                g.set_pop_value(v.value.into());
                g.set_pop_typed(v.typed);
                g.set_pop_how_note(v.how_note.into());
                g.set_pop_running(v.running);
                g.set_pop_ref(v.reference.into());
                g.set_pop_pct(v.pct.into());
                g.set_pop_floor(v.floor.into());
                g.set_pop_unc_note(v.unc_note.into());
                g.set_pop_last_name(v.last_name.into());
                g.set_pop_last_note(v.last_note.into());
                g.set_pop_last_value(v.last_value.into());
                g.set_pop_progress(v.progress);
                g.set_pop_count(v.count.into());
                g.set_pop_ok_on(v.ok);
                let steps: Vec<SharedString> = v.wiring.steps.iter().map(|s| s.as_str().into()).collect();
                g.set_pop_steps(ModelRc::new(VecModel::from(steps)));
                let help: Vec<SharedString> = v.help.iter().map(|s| s.as_str().into()).collect();
                g.set_pop_help(ModelRc::new(VecModel::from(help)));
                g.set_pop_wiring(super::wiring::scene(&v.wiring));
            }
            None => g.set_pop_shown(false),
        }
        // the popup of a newer release, and its notes
        // (the power menu, when it is open, is the only popup on the screen)
        let popup = app.overlays().iter().any(|o| matches!(o, Overlay::UpdateFound)) && !app.power_menu_open();
        g.set_update_shown(popup);
        if popup {
            let (title, detail, progress) = app.ota.popup_text();
            g.set_update_title(title.into());
            g.set_update_detail(detail.into());
            g.set_update_progress(progress.into());
        }
        tables.update = sync(&self.update, &if popup { layout::update_popup_items(app) } else { Vec::new() });
        self.push_notes(ui, app);
        // the install question draws over any screen: the settings' (an update file's menu on the USB stick), or the
        // main one after a network upload
        let confirm = app.install_confirm();
        g.set_browse_confirm(confirm.unwrap_or("").into());
        tables.confirm = sync(&self.confirm, &if confirm.is_some() { layout::browse_confirm_items() } else { Vec::new() });

        match (app.keyboard(), layout::keyboard(app)) {
            (Some(kb), Some(l)) => {
                use crate::keyboard::KbKind;
                g.set_kb_shown(true);
                g.set_kb_pad(!matches!(kb.kind, KbKind::Text { .. }));
                let px = |v: i32| v as f32;
                g.set_kb_x(px(l.panel.x));
                g.set_kb_y(px(l.panel.y));
                g.set_kb_w(px(l.panel.w));
                g.set_kb_h(px(l.panel.h));
                g.set_kb_dx(px(l.display.x));
                g.set_kb_dy(px(l.display.y));
                g.set_kb_dw(px(l.display.w));
                g.set_kb_dh(px(l.display.h));
                g.set_kb_title(kb.target.name().into());
                let error = !kb.error.is_empty();
                g.set_kb_error(error);
                g.set_kb_hint(if error { kb.error.clone() } else { kb.hint() }.into());
                // what is typed: a number with its sign and its unit; a pattern with the rest still to type; a password
                // as dots
                let (value, rest) = kb.filled();
                let (value, unit) = match kb.kind {
                    KbKind::Si { units, .. } => {
                        let sign = if kb.negative { "-" } else { "" };
                        let number = if value.is_empty() { "0" } else { value.as_str() };
                        (format!("{sign}{number}"), units.get(kb.unit).map_or("", |u| u.0).to_string())
                    }
                    _ => (value, String::new()),
                };
                g.set_kb_value(value.into());
                g.set_kb_rest(rest.into());
                g.set_kb_unit(unit.into());
                g.set_kb_fresh(kb.fresh);
                g.set_kb_caret(app.caret_on());
                sync_rows(
                    &self.keys,
                    l.keys.iter().map(|k| KeyData {
                        text: k.text.as_str().into(),
                        label: k.label.as_str().into(),
                        on: k.on,
                        delete: k.action == Action::KbDel,
                        size: k.size,
                        x: k.rect.x as f32,
                        y: k.rect.y as f32,
                        w: k.rect.w as f32,
                        h: k.rect.h as f32,
                    }),
                );
                tables.keys = l.keys.iter().map(|k| k.action).collect();
            }
            _ => {
                g.set_kb_shown(false);
                sync_rows(&self.keys, []);
                tables.keys.clear();
            }
        }
        g.set_toast(app.toast.as_str().into());
    }
}

/// The title and the text of a screen in the body; its buttons are `layout::body`.
fn page_text(app: &App) -> (String, Vec<PageLine>) {
    let line = |key: &str, text: String, kind: i32, base: i32| PageLine {
        key: key.into(),
        text: text.into(),
        kind,
        base: base as f32,
    };
    match app.screen {
        Screen::Functions => {
            let func = app.meter.settings().function;
            match func {
                Function::Cont => ("Continuity settings".into(), Vec::new()),
                Function::Sensor => ("Sensor settings".into(), Vec::new()),
                other => (other.name().into(), vec![line("", "No settings for this function".into(), 0, 58)]),
            }
        }
        Screen::Second => ("2ND Measurement".into(), Vec::new()),
        Screen::Main | Screen::Notes => (String::new(), Vec::new()),
    }
}

/// Makes `model` show `lines`, touching it only if they differ.
fn sync_lines(model: &VecModel<PageLine>, lines: Vec<PageLine>) {
    let same = model.row_count() == lines.len() && lines.iter().enumerate().all(|(i, l)| model.row_data(i).as_ref() == Some(l));
    if !same {
        model.set_vec(lines);
    }
}

fn push_rail(ui: &MainWindow, app: &App, tables: &mut Tables) {
    let g = ui.global::<UiMeter>();
    let s = app.meter.settings();
    g.set_holding(app.meter.is_holding());
    let range_label = match s.function {
        Function::Cont => format!("THR {:.0}\u{3a9}", app.cont_threshold),
        Function::Diode => "2.1 V".to_string(),
        Function::Sensor => s.sensor_type.name().to_string(),
        _ => match s.range {
            Range::Auto => "AUTO".to_string(),
            Range::Index(i) => full_scale_label(s.function, i),
        },
    };
    g.set_range_label(range_label.into());
    tables.range = if s.function == Function::Sensor { Action::SensorTypeDropdown } else { Action::RangeDropdown };
    let fixed = Rate::fixed_for(s.function);
    g.set_rate_label(fixed.unwrap_or(s.rate).word().to_uppercase().into());
    g.set_rate_fixed(fixed.is_some());
    g.set_rate_open(app.list_open(ListKind::Rate));
    g.set_rel_on(app.meter.rel());
    // MATH: its list open; on while the read-out shows a calculation (REL is a switch of its own, beside them)
    g.set_math_open(app.list_open(ListKind::Math));
    g.set_math_on(app.meter.calculation() != Calculation::None);
    g.set_lan_up(app.lan_state.up);
    // Wi-Fi only while it is on, a dongle is in and it has joined a network
    let wlan = app.wifi_link();
    g.set_wlan_up(wlan.is_some());
    g.set_wlan_bars(if wlan.is_some() { app.wifi_bars() } else { 0 });
    g.set_remote_on(app.remote_on);
    // a program has the meter: LOCAL, the locks, its glyph (blinking twice a second while it asks where the meter is),
    // the display it switched off
    use opendm858_dmm::scpi::RemoteMode;
    g.set_remote(app.program_has_meter());
    g.set_lockout(app.remote_mode == RemoteMode::Lockout);
    let blink = app.identify && (app.meter.now_ns() / 500_000_000) % 2 == 1;
    g.set_program_glyph((app.program_has_meter() || app.identify) && !blink);
    g.set_program_slot(app.program_has_meter() || app.identify);
    g.set_display_off(!app.display_on);
    g.set_temp_unit(match app.meter.settings().temp_unit {
        opendm858_dmm::settings::TempUnit::C => 0,
        opendm858_dmm::settings::TempUnit::F => 1,
        opendm858_dmm::settings::TempUnit::K => 2,
    });
    g.set_usb_in(app.stick().is_some());
    g.set_handle_mark(match app.handle_mark() {
        crate::app::Mark::Quiet => 0,
        crate::app::Mark::Fresh => 1,
        crate::app::Mark::Warn => 2,
        crate::app::Mark::Error => 3,
    });
    g.set_touch_locked(app.touch_lock);
    let held = app.lock_hold.map_or(0.0, |since| app.clock.now().duration_since(since).as_secs_f32() / crate::app::UNLOCK_HOLD.as_secs_f32());
    g.set_lock_hold(held.clamp(0.0, 1.0));
}

/// The reading card but its bar graph: the value in its cells with its unit, the uncertainty beside it, the limit
/// test's verdict, and what a counter or READ AD adds.
fn push_reading(ui: &MainWindow, app: &App, b: &Binding) {
    let g = ui.global::<UiMeter>();
    let t = &app.theme;
    let (value, unit) = app.main_parts();
    // the value in its cells, in the value's colour; an overload in the danger colour. While a reading of the input's
    // new path is awaited, the busy pattern in a cell of its own, in the segments face and without a unit
    g.set_main_color(color_of(if crate::app::is_overload(&value) { t.danger } else { t.value }));
    g.set_main_unit(unit.as_str().into());
    let busy = app.busy_step();
    g.set_main_busy(busy.is_some());
    match busy {
        Some(step) => sync_rows(&b.main_cells, [SharedString::from(crate::app::busy_glyph(step).to_string())]),
        None => sync_rows(&b.main_cells, cells(&shown(&value))),
    }
    g.set_value_face(app.value_face.as_str().into());
    g.set_value_reach(value_reach(&app.value_face));
    // the uncertainty: the figure in its range's places, or why there is none; then its lines
    let trust = app.uncertainty();
    let (figure, trust_unit) = trust.figure.clone().unwrap_or_default();
    g.set_trust_figure(figure.into());
    g.set_trust_unit(trust_unit.into());
    g.set_trust_shape(trust.shape.as_str().into());
    g.set_trust_why(trust.why.into());
    sync_rows(&b.trust_lines, trust.lines.iter().map(SharedString::from));
    let (input, input_warn) = app.input_line().unwrap_or_default();
    g.set_input_text(input.into());
    g.set_input_warn(input_warn.unwrap_or_default().into());
    // dB: SET 0 dB at the card's foot; resistance: 4W there
    g.set_db_zero_shown(app.meter.calculation() == Calculation::Db);
    let function = app.meter.settings().function;
    g.set_four_wire_shown(matches!(function, Function::Ohm2 | Function::Ohm4));
    g.set_four_wire_on(function == Function::Ohm4);
    // DC power: SENSE there, lit while the volts are read at the load
    g.set_sense_shown(function == Function::DcPower);
    g.set_sense_on(app.meter.settings().power_sense);
    // the power functions: the volts and the amps in the uncertainty's place
    let power = app.power_text();
    g.set_power_column(power.is_some());
    let p = power.unwrap_or_default();
    g.set_power_volts(p.volts.0.into());
    g.set_power_volts_unit(p.volts.1.into());
    g.set_power_amps(p.amps.0.into());
    g.set_power_amps_unit(p.amps.1.into());
    g.set_power_shape(p.shape.into());
    g.set_power_pf(p.pf.into());
    g.set_power_va(p.va.into());
    g.set_power_why(p.why.into());
    sync_rows(&b.power_means, p.means.iter().map(SharedString::from));
    g.set_limit_state(match (app.limit_on, app.limit_pass) {
        (false, _) => 0,
        (true, Some(true)) => 1,
        (true, Some(false)) => 2,
        (true, None) => 3,
    });
    push_counter(ui, app);
    g.set_ad_text(match app.ad.as_ref() {
        Some(ad) => format!(
            "AD1: {}\nAD2: {}\nRAW: {}",
            layout::hex_bytes(ad.ad1()),
            layout::hex_bytes(ad.ad2()),
            layout::hex_bytes(ad.as_slice())
        )
        .into(),
        None => SharedString::new(),
    });
}

/// How far a value face's ink reaches past a character's advance, as a share of its size: a cell's text is drawn
/// only inside its box, which reaches that far on both sides. DSEG7's digits stay inside their advance; its decimal
/// point, which shares its digit's cell, reaches 0.018 past it. A face a user added may be italic and reach further.
fn value_reach(face: &str) -> f32 {
    if face == DEFAULT_VALUE_FACE { 0.05 } else { 0.2 }
}

/// A value as drawn: seven segments show the overload as 0L (the face draws a letter O as a small o).
fn shown(value: &str) -> String {
    if crate::app::is_overload(value) { value.replace("OL", "0L") } else { value.into() }
}

/// A value's cells: a character each, a decimal point with the digit before it.
fn cells(value: &str) -> Vec<SharedString> {
    let mut cells: Vec<String> = Vec::new();
    for c in value.chars() {
        match cells.last_mut() {
            Some(last) if matches!(c, '.' | ',') => last.push(c),
            _ => cells.push(c.to_string()),
        }
    }
    cells.into_iter().map(SharedString::from).collect()
}

/// FREQ and PERIOD, one measurement (`App::counter_text`): in the bar's place the duty cycle and the pulse width, once
/// there are any; at the card's foot the other of the two, which a tap makes the reading.
fn push_counter(ui: &MainWindow, app: &App) {
    let g = ui.global::<UiMeter>();
    let t = app.counter_text();
    g.set_counter_other_shown(t.is_some());
    let t = t.unwrap_or_default();
    g.set_counter_other_name(t.other_name.into());
    g.set_counter_other(t.other.into());
    g.set_duty_value(t.duty.unwrap_or_default().into());
    g.set_width_value(t.width.unwrap_or_default().into());
}

/// The bar graph: continuous, from zero to the newest conversion on its range's own scale, which ends where the range
/// shows (ranges::shown_to: the DC volt 100 mV and 1 V ranges to 140 %, where their converter is measured linear; elsewhere the
/// overload point, 20 % past full scale on most, full scale on the top ranges, where the RMS converter rails on AC
/// volts); from the centre for the functions that read both ways (DC volts, current and power), from the left for the
/// rest. The power functions' scale is in watts, to where their amps overload at the volts' 40 V.
/// The limits are lines on it. A frequency, a period and a temperature have no range to fill: no bar.
///
/// The scale and the limits' values go to the screen; the track comes back as it is to be drawn (bar.rs), `rows`
/// high with its left end at the screen's column `x0`: the data sheet's part of the range (to the overload point) in
/// the track's colour, what the range shows past it in the track's darker shade; the fill - the bar colour, orange
/// (the warning colour) past the overload point, a quieter red when a limit failed, so the Limits tab's FAIL stays the
/// loud one; red, the danger colour, over the whole track on an overload only - and the limits' lines.
fn push_bar(ui: &MainWindow, app: &App, scale: &VecModel<BarLabel>, x0: i32, rows: i32) -> Option<Bar> {
    use opendm858_dmm::core::ranges;
    let g = ui.global::<UiMeter>();
    let func = app.meter.settings().function;
    // every frame the core's newest conversion (a contact between overloads kept, continuity's lowest - core/bar.rs),
    // on the range it was taken on; before one, the newest reading
    let reading = app.newest.as_ref().or(app.last.as_ref()).filter(|r| r.function == func);
    let sample = match app.bar.filter(|b| b.function == func) {
        Some(b) => Some((b.value, b.overload, b.range)),
        None => reading.map(|r| (r.raw, r.overload, if let Range::Index(i) = r.range { i } else { 0 })),
    };
    let fs = |range: u8| match func {
        Function::Cont => 1000.0,
        Function::Diode => 2.0,
        f => ranges::reading_full_scale(f, range),
    };
    // (none while Display > Bar graph is off)
    let Some((value, overload, range)) =
        sample.filter(|s| app.bar_on && !matches!(func, Function::Freq | Function::Period | Function::Sensor) && fs(s.2) > 0.0)
    else {
        g.set_bar_shown(false);
        return None;
    };
    let fs = fs(range);
    // the power functions' range is the amps': their scale, in watts, ends where the amps overload, at the volts' 40 V
    let top = ranges::reading_overload_at(func, range);
    let end = if func.is_power() { top } else { ranges::shown_to(func, range) };
    let spec = if top.is_finite() { top / fs } else { 1.2 };
    let over = if end.is_finite() { end / fs } else { spec };
    let bipolar = matches!(func, Function::Dcv | Function::Dci | Function::DcPower);
    // a value's place on the bar, as a share of its width
    let at = |v: f64| {
        let f = v / (over * fs);
        (if bipolar { (f + 1.0) / 2.0 } else { f }).clamp(0.0, 1.0) as f32
    };
    // the fill's ends on whole pixels: a conversion that moves one by less than a pixel changes nothing (the bar
    // follows every conversion, some eighty a second)
    let points = ui.get_bar_points().max(1) as f32;
    let w = points as i32;
    let px = |share: f32| (share * points).round() as i32;
    g.set_bar_shown(true);
    g.set_bar_bipolar(bipolar);
    g.set_bar_over(over as f32);
    let theme = ui.global::<UiTheme>();
    let word = |c: Color| under::word([c.red(), c.green(), c.blue()]);
    let failed = app.limit_on && app.limit_pass == Some(false);
    let (fill, ink) = match (overload, value.is_finite()) {
        (true, _) => ((0, w), theme.get_danger()),
        (false, false) => ((0, 0), theme.get_bar_fill()),
        (false, true) => {
            let fill = Bar::fill(px(at(value.min(0.0))), px(at(value.max(0.0))));
            let ink = if value.abs() > top {
                theme.get_warn()
            } else if failed {
                theme.get_fail().mix(&theme.get_unlit(), 0.72)
            } else {
                theme.get_bar_fill()
            };
            (fill, ink)
        }
    };
    // the range on the track, and the limits' lines below, where the screen's renderer puts a rectangle that starts
    // at a share of the width: each edge on the nearest pixel of the screen, a half upwards (the scale's ticks are
    // such rectangles, and the range ends on one)
    let edge = |x: f32| (x + 0.5).floor() as i32 - x0;
    let over_f = over as f32;
    let place = |f: f32| if bipolar { (f / over_f + 1.0) / 2.0 * points } else { f / over_f * points };
    let spec_f = spec as f32;
    let left = place(if bipolar { -spec_f } else { 0.0 });
    let range = (edge(x0 as f32 + left), edge(x0 as f32 + left + (place(spec_f) - left)));
    // the scale's numbers in the range's prefix: both full scales, their halves and zero; zero carries no unit
    let (factor, prefix) = if func == Function::Cont { (1.0, "") } else { crate::app::range_prefix(func, fs) };
    let unit = format!("{prefix}{}", func.unit().symbol());
    let label = |v: f64| BarLabel {
        sign: if v < 0.0 { "-" } else { "" }.into(),
        number: layout::fmt_num(v.abs() / factor).into(),
        unit: if v == 0.0 { SharedString::new() } else { unit.as_str().into() },
        at: at(v),
    };
    let marks: &[f64] = if bipolar { &[-1.0, -0.5, 0.0, 0.5, 1.0] } else { &[0.0, 0.5, 1.0] };
    sync_rows(scale, marks.iter().map(|m| label(m * fs)));
    // the limits where they fall on the scale; REL moves them with the reading they judge. One beyond the scale is
    // named at that end; both beyond one end, together
    let off = if app.meter.rel() { app.meter.reference().unwrap_or(0.0) } else { 0.0 };
    let (lo, hi) = (app.limit_lo.min(app.limit_hi), app.limit_lo.max(app.limit_hi));
    let name = |v: f64| format!("{} {unit}", layout::fmt_num(v / factor));
    let span = over * fs;
    let beyond = |v: f64| if v + off >= span { 1 } else if v + off <= if bipolar { -span } else { 0.0 } && !(v + off == 0.0 && !bipolar) { -1 } else { 0 };
    let mark = |v: f64, shown: bool| {
        let side = beyond(v);
        LimitMark {
            shown,
            at: at(v + off),
            beyond: side,
            sign: if v < 0.0 { "-" } else { "" }.into(),
            number: layout::fmt_num(v.abs() / factor).into(),
            unit: unit.as_str().into(),
            text: match side {
                1 => format!("{} \u{203a}", name(v)),
                -1 => format!("\u{2039} {}", name(v)),
                _ => name(v),
            }
            .into(),
        }
    };
    let (mut l, mut h) = (mark(lo, app.limit_on), mark(hi, app.limit_on));
    if app.limit_on && l.beyond != 0 && l.beyond == h.beyond {
        l.shown = false;
        h.text = if h.beyond > 0 { format!("{} \u{2013} {} \u{203a}", name(lo), name(hi)) } else { format!("\u{2039} {} \u{2013} {}", name(lo), name(hi)) }.into();
    }
    // a limit's line: four columns from two before its place, the line the middle two
    let line = |m: &LimitMark| (m.shown && m.beyond == 0).then(|| edge(x0 as f32 + (m.at * points - 2.0)) + 2);
    let limits = [line(&l), line(&h)];
    g.set_bar_lo(l);
    g.set_bar_hi(h);
    Some(Bar {
        w,
        h: rows,
        range,
        fill,
        ink: word(ink),
        limits,
        ground: word(theme.get_panel()),
        over: word(theme.get_unlit().mix(&theme.get_panel(), 0.45)),
        unlit: word(theme.get_unlit()),
        limit: word(theme.get_limit()),
    })
}

/// How the section writes its values: as the read-out does - its prefix, its range's places - with their unit.
struct Writer {
    places: Option<Places>,
    /// before a reading gives the places: display units a base unit
    disp: f64,
    unit: String,
}

impl Writer {
    fn of(app: &App) -> Self {
        let places = app.places();
        let symbol = match app.meter.calculation() {
            Calculation::Db => "dB",
            Calculation::Dbm => "dBm",
            _ => app.meter.settings().unit().symbol(),
        };
        let unit = places.map_or_else(|| app.main_parts().1, |p| format!("{}{symbol}", p.prefix));
        let disp = if unit.is_empty() { 1.0 } else { 1.0 / layout::unit_mul(&unit) };
        Self { places, disp, unit }
    }

    /// A value in the read-out's places: a reading, the highest, the lowest, their distance.
    fn text(&self, v: f64) -> String {
        match self.places {
            Some(p) => p.text(v),
            None if v.is_finite() => layout::fmt_num(v * self.disp),
            None => "---".into(),
        }
    }

    /// A value with one place more: the average and the standard deviation (docs/resolution.md).
    fn finer(&self, v: f64) -> String {
        match self.places {
            Some(p) => p.finer(v),
            None if v.is_finite() => layout::fmt_num(v * self.disp),
            None => "---".into(),
        }
    }
}

/// The section under the reading: its tabs, what CLEAR resets in words, the REL reference, and the view on show.
fn push_section(ui: &MainWindow, app: &App, b: &Binding) {
    let g = ui.global::<UiMeter>();
    // the 2ND's view only where there is a 2ND measurement to show, the energy's on a power function
    let has_second = app.meter.is_sim();
    let section = app.section_shown();
    g.set_section(Section::ALL.iter().position(|s| *s == section).unwrap_or(0) as i32);
    g.set_second_tab(has_second);
    g.set_energy_tab(app.meter.settings().function.is_power());
    g.set_second_on(app.second.is_some());

    let mut chart = b.chart.borrow_mut();
    let mem = app.meter.memory();
    let span = mem.span();
    let off = app.trend_offset();
    let wr = Writer::of(app);
    // two cursors on the trend: the statistics of the readings between them; else those since the last clear
    let window = app.trend.window().filter(|_| section == Section::Trend).map(|(lo, hi)| {
        let key = (span.generation, lo, hi, mem.seek(hi));
        if chart.window.as_ref().is_none_or(|(k, _)| *k != key) {
            let mut s = opendm858_dmm::core::stats::Stats::default();
            for r in mem.range(mem.seek(lo), key.3) {
                s.add(&r);
            }
            chart.window = Some((key, s));
        }
        (hi - lo, chart.window.as_ref().map(|(_, s)| *s).unwrap_or_default())
    });
    let stats = match window {
        Some((_, s)) => s.shifted(off),
        None => app.meter.statistics().shifted(off),
    };
    // what CLEAR resets: how many readings, over how long
    let now_ns = app.meter.now_ns();
    let since = match window {
        Some((d, _)) => d,
        None => app.meter.statistics().first_t_ns.map_or(0, |first| now_ns.saturating_sub(first)),
    } / 1_000_000_000;
    let time = crate::app::duration_text(since);
    // (on the Limits tab the parts it judged: what that view counts)
    let (n, one, many) = match section {
        Section::Limits => (app.parts.total(), "part", "parts"),
        _ => (stats.n(), "reading", "readings"),
    };
    g.set_section_count(
        match n {
            0 => format!("No {many}"),
            1 => format!("1 {one} in {time}"),
            n => format!("{n} {many} in {time}"),
        }
        .into(),
    );
    g.set_section_rel(match (app.meter.rel(), app.meter.reference()) {
        (true, Some(r)) => format!("REL {} {}", wr.text(r), wr.unit).into(),
        _ => SharedString::new(),
    });
    g.set_trend_paused(app.trend.is_paused());

    match section {
        Section::Trend => push_trend(ui, app, b, &mut chart, &mem, &stats, &wr),
        Section::Histogram => push_hist(ui, app, b, &mut chart, &mem, &stats),
        Section::Statistics => {
            // no chart: the band's colour where one was
            b.clear_chart(ui);
            push_stats(app, b, &stats, &wr)
        }
        Section::Second => push_second(ui, app, b),
        Section::Energy => {
            b.clear_chart(ui);
            push_energy(app, b);
        }
        Section::Limits => {
            b.clear_chart(ui);
            push_limits(ui, app, b, &wr);
        }
    }
    // the trend and the histogram share one place: each draws again when it is back
    if section != Section::Trend {
        chart.picture = Picture::default();
        chart.shown = None;
    }
    if section != Section::Histogram {
        chart.hist_plot = HistPlot::default();
    }
}

/// The time lines of a chart `n` columns wide, a column `dt` seconds, whose right edge is `behind` seconds before now:
/// at fixed distances from the right edge, so the readings scroll under them. Each with its column and how long before
/// now it is; one that falls on the left edge is kept there.
fn time_lines(n: usize, dt: f64, behind: f64) -> Vec<(u32, f64)> {
    let step = scale::time_step(dt * n as f64);
    (1..)
        .map(|i| (i, (n - 1) as f64 - (i as f64 * step / dt).round()))
        .take_while(|&(_, x)| x >= -1.0)
        .map(|(i, x)| (x.max(0.0) as u32, i as f64 * step + behind))
        .collect()
}

/// A scale's label in its parts: the sign, the number and the unit of a text like `-50 s` or `-1:30`.
fn hung(text: &str, at: f32) -> BarLabel {
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text),
    };
    let (number, unit) = rest.split_once(' ').unwrap_or((rest, ""));
    BarLabel { sign: sign.into(), number: number.into(), unit: unit.into(), at }
}

/// The labels under a time chart `n` columns of `dt` seconds wide: `t` (now) under its right edge, or how long before
/// now the edge is, and the time of each line before it.
fn time_labels(lines: &[(u32, f64)], n: usize, dt: f64, behind: f64) -> Vec<BarLabel> {
    let last = (n - 1).max(1) as f32;
    let furthest = n as f64 * dt + behind;
    let edge = if behind < 0.5 { hung("t", 1.0) } else { hung(&scale::time_label(behind, furthest), 1.0) };
    let lines = lines.iter().map(|&(x, ago)| hung(&scale::time_label(ago, furthest), x as f32 / last));
    std::iter::once(edge).chain(lines).collect()
}

/// The labels of a value axis: one on each line inside the chart (the frame's top line carries the unit).
fn value_labels(axis: &scale::Axis, factor: f64, rows: u32) -> Vec<AxisLabel> {
    let texts = scale::axis_labels(axis, factor);
    (1..axis.n)
        .rev()
        .map(|i| AxisLabel {
            text: texts[i as usize].as_str().into(),
            y: ((axis.n - i) as f32 * (rows - 1) as f32 / axis.n as f32).round(),
        })
        .collect()
}

/// The marks' labels, each about its row, pushed clear of one another in their order down the strip (15 px apart, the
/// first a line under the strip's unit, which stands on the top row), and all moved up together when the last would
/// pass the chart's end.
fn spread(rows: &[f32], height: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| rows[a].total_cmp(&rows[b]));
    let mut at = vec![0.0; rows.len()];
    let mut prev: Option<f32> = None;
    for &k in &order {
        at[k] = prev.map_or(rows[k].max(14.0), |p| rows[k].max(p + 15.0));
        prev = Some(at[k]);
    }
    let over = prev.map_or(0.0, |last| last - height - 4.0);
    if over > 0.0 {
        at.iter_mut().for_each(|y| *y -= over);
    }
    at
}

/// Adds a line of text to the trend's picture: its pen's start across and its baseline, in pixels of the picture. An
/// empty text adds nothing.
fn label(labels: &mut Vec<Label>, x: f32, base: f32, text: &str, size: u8, rgb: [u8; 3]) {
    if !text.is_empty() {
        labels.push(Label { x, base, text: text.to_string(), size, rgb });
    }
}

/// The labels of a chart of the section, where the screen's `Chart` has its own (ui/section.slint), in `rgb` at 12
/// px: from the plot's top left `(x, y)` in the picture, `n` columns by `rows`, the unit and the scale's values right
/// of the plot's left less 6 px, each value's baseline 4 px under its row; under the plot, 19 px, the times (or the
/// values), each number centred on its line with its sign before it and its unit 3 px after it.
pub(super) fn chart_labels(
    glyphs: &super::glyphs::Glyphs,
    (x, y): (f32, f32),
    (n, rows): (usize, u32),
    unit: &str,
    ylabels: &[AxisLabel],
    xlabels: &[BarLabel],
    rgb: [u8; 3],
) -> Vec<Label> {
    let mut labels = Vec::new();
    let left = |t: &str| x - 6.0 - glyphs.width(t, 12);
    label(&mut labels, left(unit), y + 4.0, unit, 12, rgb);
    for l in ylabels {
        label(&mut labels, left(&l.text), y + l.y + 4.0, &l.text, 12, rgb);
    }
    let base = y + rows as f32 + 19.0;
    for l in xlabels {
        let num = x + l.at * (n as f32 - 1.0) - glyphs.width(&l.number, 12) / 2.0;
        label(&mut labels, num - glyphs.width(&l.sign, 12), base, &l.sign, 12, rgb);
        label(&mut labels, num, base, &l.number, 12, rgb);
        label(&mut labels, num + glyphs.width(&l.number, 12) + 3.0, base, &l.unit, 12, rgb);
    }
    labels
}

/// A mark in the strip right of the trend: its value on a line about row `at`, pushed clear of its neighbours (the
/// arrow that points at its row is drawn with the plot). `kind`: 0 the highest or the lowest reading, 1 the average,
/// 2 the standard deviation (no arrow: it names the band's edge).
struct StripMark {
    kind: i32,
    at: f32,
    text: String,
}

/// The trend: the readings in columns of time over a grid fixed to now (the right edge), on a value axis that holds
/// still (scale.rs), REL drawn as an offset; behind them the average since the last clear as a line and one standard
/// deviation either side of it as a band; the scales' labels, and the marks in the strip at its right. The chart is
/// drawn again only when what it shows changed.
fn push_trend(
    ui: &MainWindow,
    app: &App,
    b: &Binding,
    chart: &mut TrendChart,
    mem: &std::sync::Arc<opendm858_dmm::core::memory::Memory>,
    stats: &opendm858_dmm::core::stats::Stats,
    wr: &Writer,
) {
    let g = ui.global::<UiMeter>();
    let theme = ui.global::<UiTheme>();
    let n = ui.get_trend_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let span = mem.span();
    let now_ns = app.meter.now_ns();
    let t = now_ns as f64 * 1e-9;
    let first = mem.get(span.first).map(|r| r.t_ns as f64 * 1e-9);
    let dt = app.trend.column_seconds(n, t, first);
    // live the right edge is now; looking back, where the finger left it
    let right_ns = app.trend.right_ns(now_ns);
    let right = opendm858_dmm::core::columns::slot(right_ns, dt);
    let behind = (now_ns - right_ns) as f64 * 1e-9;

    // the readings on show, as the read-out shows them (REL subtracted)
    let off = app.trend_offset();
    let paused = app.trend.is_paused();
    let held_for = (std::sync::Arc::as_ptr(mem) as u64, span.generation, off.to_bits(), dt.to_bits(), paused);
    if chart.held_for != held_for {
        if chart.held_for.0 != held_for.0 {
            // the other read-out's memory (a swap): its columns are not these
            chart.cols.invalidate();
        }
        chart.hold.clear();
        chart.held_for = held_for;
    }
    chart.cols.update(mem, right, dt, n);
    // the readings the scale goes by: those on show since the last range set by hand (all of them when none is on
    // show). The readings of a range picked too high scatter far wider than those of the one picked after it, and a
    // scale holding both would draw the new ones flat for as long as the old ones stay on show. They stay on the
    // chart, and run off the scale where they are beyond it. A range autorange took follows the signal: its
    // readings belong with those before
    let (since, set_at) = opendm858_dmm::core::columns::since_range_set(&chart.cols.cols);
    let data = since.map(|(lo, hi)| (lo - off, hi - off));
    let set_at = set_at.map(|i| right - n as i64 + 1 + i as i64);
    if set_at != chart.range_set && (data.is_some() || set_at.is_none()) {
        // another range by hand, and a reading on it (until one has a value - an overload has none - the scale stays
        // as it is): the scale of its readings at once, not when the one held has been too wide for a while
        if set_at.is_some() && app.trend.scale == TrendScale::Auto {
            chart.hold.clear();
        }
        chart.range_set = set_at;
    }
    g.set_trend_note(
        if span.is_empty() {
            "No readings yet"
        } else if chart.cols.cols.iter().all(|c| c.n == 0) && chart.cols.cols.iter().any(|c| c.ol) {
            "Overload"
        } else {
            ""
        }
        .into(),
    );
    // the limits while they are on, as the bar graph draws them, and REL's zero, dashed: lines across the chart (in
    // the values as shown)
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let mut marks: Vec<(f64, [u8; 3], bool)> = Vec::new();
    if app.limit_on {
        marks.push((app.limit_lo, rgb(theme.get_limit()), false));
        marks.push((app.limit_hi, rgb(theme.get_limit()), false));
    }
    if app.meter.rel() {
        marks.push((0.0, rgb(theme.get_label()), true));
    }
    let min_span = trend_min_span(app);
    // a chart looked back at, standing still since the finger left it: nothing new comes into it, so its scale fits
    // what it shows at once, not after the wait that keeps the noise of a running chart from re-labelling it
    if chart.view_at != (right, dt.to_bits()) {
        chart.view_at = (right, dt.to_bits());
        chart.moved_at = t;
    }
    let still = paused && t - chart.moved_at >= scale::SETTLE;
    let axis = match app.trend.scale {
        // the readings, and the limits while they are on
        TrendScale::Auto => {
            let lim = app.limit_on.then(|| (app.limit_lo.min(app.limit_hi), app.limit_lo.max(app.limit_hi)));
            let both = match (data, lim) {
                (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                (d, None) => d,
                (None, l) => l,
            };
            if still {
                chart.hold.settle(both, min_span, t)
            } else {
                chart.hold.update(both, min_span, t)
            }
        }
        TrendScale::Hold => chart.hold.current().or_else(|| chart.hold.update(data, min_span, t)),
        TrendScale::Range => match range_extent(app) {
            Some((lo, hi)) => {
                let a = scale::nice_axis(lo - off, hi - off, min_span);
                chart.hold.clear();
                Some(a)
            }
            None => chart.hold.update(data, min_span, t),
        },
    };
    // the scale on show, in the values as shown: low and high - the fitted one, or, magnified by two fingers, its
    // span over the magnification about the average of the readings on show, the middle of the trace (the value axis
    // is fitted to the readings always: nothing pans it)
    let zoom = app.trend.zoom_y;
    let (n_on, sum_on) = chart.cols.cols.iter().fold((0u64, 0.0), |(n, s), c| (n + u64::from(c.n), s + c.sum));
    let magnified = axis.filter(|_| zoom > 1.0).map(|a| {
        let centre = if n_on > 0 { sum_on / n_on as f64 - off } else { (a.lo + a.hi()) / 2.0 };
        scale::magnified(&a, centre, zoom, min_span)
    });
    let extent = magnified.or(axis.map(|a| (a.lo, a.hi())));
    (chart.shown, chart.fitted) = (extent, axis.map(|a| (a.lo, a.hi())));

    // the chart: value to row on the scale, the time lines at fixed distances from the right edge
    let left = right - n as i64 + 1;
    let column = |t_ns: u64| opendm858_dmm::core::columns::slot(t_ns, dt) - left;
    let lines = time_lines(n, dt, behind);
    let last_row = (rows - 1) as f64;
    // a value as shown to its row, 0 at the top; beyond the scale it is the row past the edge
    let place = |v: f64| extent.map(|(lo, hi)| (hi - v) / (hi - lo).max(f64::MIN_POSITIVE) * last_row);
    let row = |v: f64| place(v).map_or(0, |y| y.round().clamp(0.0, last_row) as u32);
    let inside = |v: f64| extent.is_some_and(|(lo, hi)| v >= lo - (hi - lo) * 1e-9 && v <= hi + (hi - lo) * 1e-9);
    let mut plot = Plot {
        w: n as u32,
        h: rows,
        ground: rgb(theme.get_panel()),
        grid: rgb(theme.get_dim()),
        trace: rgb(theme.get_plot()),
        ol: rgb(theme.get_danger()),
        hlines: Vec::new(),
        vlines: lines.iter().map(|&(x, _)| x).collect(),
        cursors: app
            .trend
            .cursors
            .iter()
            .flatten()
            .map(|&c| column(c))
            .filter(|&x| (0..n as i64).contains(&x))
            .map(|x| x as u32)
            .collect(),
        cursor: rgb(theme.get_accent()),
        marks: Vec::new(),
        shade: rgb(theme.get_text()),
        band: None,
        mean: None,
        margin: ui.get_trend_margin().max(0) as u32,
        reach: ui.get_trend_reach().max(0) as u32,
        arrows: Vec::new(),
        cols: vec![ColPx::default(); n],
        join: (TRACE_JOIN_S / dt).ceil().clamp(1.0, n as f64) as u32,
    };
    let mut ylabels = Vec::new();
    let mut unit = String::new();
    // the prefix factor and the step the labels are written by, for the marks and the cursor too
    let mut written: Option<(f64, f64)> = None;
    if extent.is_some() {
        plot.marks = marks.iter().filter(|m| inside(m.0)).map(|&(v, colour, dashed)| Mark { row: row(v), colour, dashed }).collect();
        // beyond the scale by more than half a row, as the arrows have it
        let beyond = |v: f64| place(v).map_or(0, |y| if y < -0.5 { -1 } else if y > last_row + 0.5 { 1 } else { 0 });
        for (px, c) in plot.cols.iter_mut().zip(&chart.cols.cols) {
            *px = col_px(c, |v| row(v - off), |v| beyond(v - off));
        }
        // the statistics behind the readings: one standard deviation either side of the average, and the average
        if stats.n() > 0 {
            let (mean, sd) = (stats.mean(), stats.sdev());
            if sd.is_finite() && sd > 0.0 && extent.is_some_and(|(lo, hi)| mean + sd >= lo && mean - sd <= hi) {
                plot.band = Some((row(mean + sd), row(mean - sd)));
            }
            plot.mean = inside(mean).then(|| row(mean));
        }
    }
    if let Some((lo, hi)) = magnified {
        // the part magnified: lines and labels at the round values inside it; a label too near the top line gives way
        // to the unit there
        let whole = scale::Axis { lo, step: hi - lo, n: 1 };
        let (factor, prefix, symbol) = label_units(app, &whole);
        let (step, ticks) = scale::ticks(lo, hi);
        plot.hlines = ticks.iter().map(|&v| row(v)).collect();
        let dec = (-((step / factor).log10() + 1e-9).floor()).clamp(0.0, 6.0) as usize;
        for &v in ticks.iter().rev() {
            let x = v / factor;
            let x = if x.abs() < step / factor * 1e-6 { 0.0 } else { x };
            let y = row(v) as f32;
            if y >= 14.0 {
                ylabels.push(AxisLabel { text: format!("{x:.dec$}").into(), y });
            }
        }
        unit = format!("{prefix}{symbol}");
        written = Some((factor, step));
    } else if let Some(a) = axis {
        // a line and a label on each division inside the chart
        plot.hlines = (1..a.n).map(|i| row(a.value(i))).collect();
        let (factor, prefix, symbol) = label_units(app, &a);
        ylabels = value_labels(&a, factor, rows);
        unit = format!("{prefix}{symbol}");
        written = Some((factor, a.step));
    }
    // the marks and the cursor in the labels' prefix, all with one set of decimals (scale::mark_decimals)
    let count = app.places().map(|p| 10f64.powi(-(p.dec as i32)) * p.factor);
    let mark = |v: f64| match written {
        Some((factor, step)) => scale::mark_text(v, factor, scale::mark_decimals(count, step, factor)),
        None => wr.text(v),
    };
    // the marks in the strip: the highest, the average and the lowest reading, each an arrow on the plot's own scale
    // (hollow at the edge when the value lies beyond it) with its value beside it, and the standard deviation level
    // with its band's top. The average's arrow first: where two meet, the highest's or the lowest's shows
    let mut strip: Vec<StripMark> = Vec::new();
    if stats.n() > 0 && extent.is_some() {
        let sd = stats.sdev();
        let (ink, quiet) = (rgb(theme.get_text()), rgb(theme.get_label()));
        let mut add = |kind: i32, v: f64, text: String| {
            let y = place(v).unwrap_or(0.0);
            let row = y.round().clamp(0.0, last_row);
            if kind != 2 {
                let colour = if kind == 1 { quiet } else { ink };
                plot.arrows.push(Arrow { row: row as u32, colour, hollow: !(-0.5..=last_row + 0.5).contains(&y) });
            }
            strip.push(StripMark { kind, at: row as f32, text });
        };
        add(1, stats.mean(), mark(stats.mean()));
        add(0, stats.max(), mark(stats.max()));
        add(0, stats.min(), mark(stats.min()));
        if sd.is_finite() {
            add(2, stats.mean() + sd, mark(sd));
        }
        // each value about its row; equal rows keep the order highest, average, lowest
        let rows_at: Vec<f32> = [1, 0, 2, 3].iter().filter_map(|&i| strip.get(i).map(|m: &StripMark| m.at)).collect();
        for (&i, y) in [1usize, 0, 2, 3].iter().zip(spread(&rows_at, rows as f32)) {
            strip[i].at = y.round();
        }
    }
    // the picture across the band: the plot, and its labels where the screen's items had them (ui/section.slint) -
    // the chart's, and the strip's 14 px right of the plot: the unit over its values, level with the scale's. Text
    // the screen would draw every time a gesture moves them: here a frame of a gesture is the band copied into the
    // frame
    let band = b.under.borrow().band();
    let (gx, gy) = (ui.get_trend_grid_x().round() as i32, ui.get_trend_grid_y().round() as i32);
    let (ox, oy) = ((gx - band.x) as f32, (gy - band.y) as f32);
    let (dim, quiet, ink) = (rgb(theme.get_dim()), rgb(theme.get_label()), rgb(theme.get_text()));
    let glyphs = &b.glyphs;
    let mut labels = chart_labels(glyphs, (ox, oy), (n, rows), &unit, &ylabels, &time_labels(&lines, n, dt, behind), dim);
    let sx = ox + n as f32 + 14.0;
    if !strip.is_empty() {
        label(&mut labels, sx, oy + 4.0, &unit, 12, dim);
    }
    for m in &strip {
        if m.kind == 2 {
            label(&mut labels, sx, oy + m.at + 4.0, "\u{3c3}", 12, dim);
            label(&mut labels, sx + glyphs.width("\u{3c3}", 12) + 4.0, oy + m.at + 4.0, &m.text, 12, quiet);
        } else {
            label(&mut labels, sx, oy + m.at + 5.0, &m.text, 14, if m.kind == 1 { quiet } else { ink });
        }
    }
    let plot_at = ((gx - band.x).max(0) as u32, (gy - plot.reach as i32 - band.y).max(0) as u32);
    let picture = Picture { w: band.w as u32, h: band.h as u32, ground: rgb(theme.get_panel()), plot, plot_at, labels };
    b.draw_picture(band, &mut chart.picture, picture);

    // what the cursors read: one, the time and the column's average there; two, how far apart they are
    let cursor = match app.trend.cursors {
        [Some(a), Some(c)] => {
            let apart = a.abs_diff(c) as f64 * 1e-9;
            format!("\u{394} {}", scale::time_label(apart, apart).trim_start_matches('-'))
        }
        [Some(c), None] => {
            let x = column(c);
            let col = usize::try_from(x).ok().and_then(|x| chart.cols.cols.get(x));
            let shown = if written.is_some() { &unit } else { &wr.unit };
            let v = col.and_then(|c| c.mean()).map_or("---".to_string(), |m| format!("{} {shown}", mark(m - off)));
            let ago = now_ns.saturating_sub(c) as f64 * 1e-9;
            format!("{}   {v}", scale::time_label(ago, ago))
        }
        _ => String::new(),
    };
    g.set_trend_cursor(cursor.into());
}

/// The steps of the histogram's share scale, in percent of the readings.
const SHARE_STEPS: [f64; 15] = [1.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 16.0, 20.0, 30.0, 40.0, 50.0, 60.0, 80.0, 100.0];

/// The top of the share scale for a tallest bar of `share` percent, from the top before (0: none): the first step
/// that holds the bar; up as soon as the bar passes it, down only once the bar is well under the step below, so the
/// scale never flickers between two steps.
fn share_top(before: f64, share: f64) -> f64 {
    let need = SHARE_STEPS.iter().copied().find(|t| *t >= share - 1e-9).unwrap_or(100.0);
    match SHARE_STEPS.iter().position(|t| *t == before) {
        Some(i) if need <= before && !(i > 0 && share < 0.8 * SHARE_STEPS[i - 1]) => before,
        _ => need,
    }
}

/// The most bars the histogram draws across its scale: enough to show a distribution's shape, few enough for each
/// to hold readings while they are still hundreds.
const MAX_BARS: usize = 40;

/// The histogram (see `hist.rs`): bars of the readings since the last clear, as fine as a tenth of the read-out's
/// last digit, on a scale in percent of the readings, which settles as they pile up; the value scale under the bars as
/// the read-out writes it; one standard deviation either side of the mean as a band behind the bars, the mean as a
/// line and the limits as the bar graph draws them over them.
fn push_hist(
    ui: &MainWindow,
    app: &App,
    b: &Binding,
    chart: &mut TrendChart,
    mem: &std::sync::Arc<opendm858_dmm::core::memory::Memory>,
    stats: &opendm858_dmm::core::stats::Stats,
) {
    let g = ui.global::<UiMeter>();
    let theme = ui.global::<UiTheme>();
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let n = ui.get_trend_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let off = app.trend_offset();
    let places = app.places();
    // what the readings are counted in, in the function's units: a tenth of a count of the read-out's last digit,
    // the place the average and the standard deviation are written in
    let step = places.map_or(trend_min_span(app), |p| 10f64.powi(-(p.dec as i32)) * p.factor) / 10.0;
    chart.hist.update(mem, std::sync::Arc::as_ptr(mem) as u64, off, step);
    let last = (n - 1) as f64;
    let mut plot = HistPlot {
        w: n as u32,
        h: rows,
        grid: rgb(theme.get_dim()),
        bar: rgb(theme.get_plot()),
        mark: rgb(theme.get_text()),
        // the frame's quarters and its middle, whatever the scales
        hlines: vec![(rows - 1) / 2],
        vlines: (1..4).map(|i| (last * f64::from(i) / 4.0).round() as u32).collect(),
        limit: rgb(theme.get_limit()),
        ground: rgb(theme.get_panel()),
        ..Default::default()
    };
    let (mut ylabels, mut xlabels) = (Vec::new(), Vec::new());
    match chart.hist.extent() {
        None => {
            g.set_trend_note(if chart.hist.ol > 0 { "Overload" } else { "No readings yet" }.into());
            g.set_trend_unit(SharedString::new());
            chart.hist_top = 0.0;
        }
        Some((lo, hi)) => {
            g.set_trend_note(SharedString::new());
            g.set_trend_unit("%".into());
            // the readings' extent on a round scale, at least ten steps wide: a count of the read-out
            let a = scale::nice_axis(lo, hi, 10.0 * chart.hist.step());
            let bars = chart.hist.bars(a.lo, a.hi(), MAX_BARS);
            // the tallest bar as a share of the readings sets the scale's top; the top in readings
            let total = chart.hist.n.max(1) as f64;
            let peak = f64::from(bars.counts.iter().copied().max().unwrap_or(0));
            chart.hist_top = share_top(chart.hist_top, peak / total * 100.0);
            let top = chart.hist_top / 100.0 * total;
            let col = |v: f64| ((v - a.lo) / a.span() * last).round().clamp(0.0, last) as u32;
            let row = |c: f64| ((top - c) / top * (rows - 1) as f64).round().clamp(0.0, (rows - 1) as f64) as u32;
            plot.vlines = (1..a.n).map(|i| col(a.value(i))).collect();
            plot.bars = bars
                .counts
                .iter()
                .enumerate()
                .filter(|&(_, &c)| c > 0)
                .map(|(i, &c)| {
                    let x0 = col(bars.lo + i as f64 * bars.width);
                    let x1 = col(bars.lo + (i + 1) as f64 * bars.width).saturating_sub(1).max(x0);
                    // a pixel between bars wide enough to spare one
                    (x0, if x1 > x0 + 2 { x1 - 1 } else { x1 }, row(f64::from(c)))
                })
                .collect();
            if stats.n() > 0 {
                let (mean, sd) = (stats.mean(), stats.sdev());
                plot.mean = a.contains(mean, mean).then(|| col(mean));
                if sd.is_finite() && sd > 0.0 && mean + sd >= a.lo && mean - sd <= a.hi() {
                    plot.sigma = Some((col(mean - sd), col(mean + sd)));
                }
            }
            if app.limit_on {
                plot.limits = [app.limit_lo, app.limit_hi].into_iter().filter(|&v| a.contains(v, v)).map(col).collect();
            }
            // the scale's middle: half its top (zero is the value scale's line, the top line carries the unit)
            let half = chart.hist_top / 2.0;
            let text = if half.fract() == 0.0 { format!("{half:.0}") } else { format!("{half:.1}") };
            ylabels.push(AxisLabel { text: text.into(), y: ((rows - 1) / 2) as f32 });
            // the values under the lines as the read-out writes them, each with its unit but zero
            let (factor, prefix) = match places {
                Some(p) => (p.factor, p.prefix),
                None => scale::axis_prefix(&a),
            };
            let unit = format!("{prefix}{}", match app.meter.calculation() {
                Calculation::Db => "dB",
                Calculation::Dbm => "dBm",
                _ => app.meter.settings().unit().symbol(),
            });
            for (i, text) in scale::axis_labels(&a, factor).iter().enumerate() {
                let zero = text.bytes().all(|c| matches!(c, b'0' | b'.' | b'-'));
                let mut label = hung(text, i as f32 / a.n as f32);
                label.unit = if zero { SharedString::new() } else { unit.as_str().into() };
                xlabels.push(label);
            }
        }
    }
    let at = Rect::new(ui.get_trend_grid_x().round() as i32, ui.get_trend_grid_y().round() as i32, plot.w as i32, plot.h as i32);
    b.draw_chart(ui, at, &mut chart.hist_plot, plot, |p, px, stride| p.draw(px, stride));
    sync_rows(&b.ylabels, ylabels);
    sync_rows(&b.xlabels, xlabels);
}

/// A drift a minute in the places of the range's uncertainty (their factor, prefix and decimals), with the prefix it is
/// written in. One too large for them - ten thousand or more - goes up a prefix and keeps its digits, three decimals
/// at most: `+66.066` m rather than `+66066` micro.
fn drift_text(per_min: f64, (factor, prefix, dec): (f64, &'static str, usize)) -> (String, &'static str) {
    const UP: [&str; 7] = ["p", "n", "\u{b5}", "m", "", "k", "M"];
    let mut i = UP.iter().position(|p| *p == prefix).unwrap_or(4);
    let (mut factor, mut dec) = (factor, dec);
    while (per_min / factor).abs() >= 10_000.0 && i + 1 < UP.len() {
        i += 1;
        factor *= 1000.0;
        dec = 3;
    }
    (signed(per_min / factor, dec), UP[i])
}

/// A drift or another small signed quantity: its sign, unless it rounds to zero.
fn signed(v: f64, dec: usize) -> String {
    if !v.is_finite() {
        return "---".into();
    }
    let s = format!("{:.dec$}", v.abs());
    if s.bytes().all(|c| matches!(c, b'0' | b'.')) {
        s
    } else {
        format!("{}{s}", if v < 0.0 { '-' } else { '+' })
    }
}

/// The statistics since the last clear, as a table of names, values and units (docs/resolution.md): the highest, the
/// lowest and their distance in the read-out's places, the average and the standard deviation with one place more;
/// the drift a minute in the places of the range's uncertainty; and the readings a second.
fn push_stats(app: &App, b: &Binding, stats: &opendm858_dmm::core::stats::Stats, wr: &Writer) {
    let unit = wr.unit.as_str();
    // the drift: the slope of the line through the readings, a minute
    let per_min = stats.slope() * 60.0;
    let (drift, drift_unit) = match (app.fine_places(), wr.places) {
        (Some(fine), _) => {
            let (text, prefix) = drift_text(per_min, fine);
            (text, format!("{prefix}{}/min", app.meter.settings().unit().symbol()))
        }
        // no figure to take the places from: the read-out's, one finer
        (None, Some(p)) => (signed(per_min / p.factor, p.dec + 1), format!("{unit}/min")),
        (None, None) => ("---".to_string(), String::new()),
    };
    let rate = match stats.rate() {
        r if !r.is_finite() => "---".to_string(),
        r if r >= 100.0 => format!("{r:.0}"),
        r if r >= 10.0 => format!("{r:.1}"),
        r => format!("{r:.2}"),
    };
    // the readings' own values carry a figure space for the place more the average and the deviation have (a
    // punctuation space before it where they have no point), so a column's points line up
    let pad = |t: String| match (t.contains('.'), t.chars().any(|c| c.is_ascii_digit())) {
        (true, _) => t + "\u{2007}",
        (false, true) => t + "\u{2008}\u{2007}",
        (false, false) => t,
    };
    // when the highest and the lowest came, since the first reading counted
    let first = stats.first_t_ns.unwrap_or(0);
    let at = |t: u64| match stats.n() {
        0 => String::new(),
        _ => format!("at {}", crate::app::duration_text(t.saturating_sub(first) / 1_000_000_000)),
    };
    // the readings left out of the statistics, while there are any: overloads, counters without a signal
    let (left_name, left, left_unit) = match (stats.overloads, stats.no_signal) {
        (0, 0) => ("", String::new(), ""),
        (n, 0) => ("Left out", n.to_string(), if n == 1 { "overload" } else { "overloads" }),
        (0, n) => ("Left out", n.to_string(), "without a signal"),
        (a, b) => ("Left out", (a + b).to_string(), "readings"),
    };
    let none = String::new;
    let cells = [
        ("Max", pad(wr.text(stats.max())), unit, at(stats.max_t_ns)),
        ("Average", wr.finer(stats.mean()), unit, none()),
        ("Min", pad(wr.text(stats.min())), unit, at(stats.min_t_ns)),
        ("Peak to peak", pad(wr.text(stats.span())), unit, none()),
        ("Std deviation", wr.finer(stats.sdev()), unit, none()),
        ("", none(), "", none()),
        ("Drift", drift, drift_unit.as_str(), none()),
        ("Rate", rate, "/s", none()),
        (left_name, left, left_unit, none()),
    ];
    sync_rows(
        &b.stat_cells,
        cells.into_iter().map(|(name, value, unit, note)| StatCell {
            name: name.into(),
            value: value.into(),
            unit: unit.into(),
            note: note.into(),
        }),
    );
}

/// The Limits view.
/// - The verdict in words and its lamp: PASS or FAIL, outlined while it settles and filled once it has held for the
///   steady time (a part judged); Off, or a dash while the test is on with nothing to judge.
/// - Why, in the reading's own unit and places: how far the value it judged (the reading as shown, less REL's
///   reference) is inside the nearer limit, or past the one it failed.
/// - The window ruler: the window in its middle two thirds, a quarter of its width either side (limits alike: a
///   window 2 % of their value wide); the needle on that value, or an arrow at the end it is past; the lowest and
///   the highest part judged. It reads the reading while the test is off too, against the limits it would use.
/// - The parts judged since the readings started over: passed with the passed share, failed low, failed high
///   ("---" while the test is off and has judged none).
fn push_limits(ui: &MainWindow, app: &App, b: &Binding, wr: &Writer) {
    let g = ui.global::<UiMeter>();
    let text = |d: f64| format!("{} {}", wr.text(d), wr.unit);
    let (lo, hi) = (app.limit_lo, app.limit_hi);
    let judged = app.newest.as_ref().map(|r| r.raw - r.rel.unwrap_or(0.0)).filter(|v| v.is_finite());
    let (word, why) = match (app.limit_on, app.limit_pass, judged) {
        (false, ..) => ("Off", "The readings are not judged".to_string()),
        (true, None, _) => ("\u{2014}", "No reading to judge".to_string()),
        (true, Some(true), Some(v)) if v - lo <= hi - v => ("PASS", format!("{} inside the low limit", text(v - lo))),
        (true, Some(true), Some(v)) => ("PASS", format!("{} inside the high limit", text(hi - v))),
        (true, Some(false), Some(v)) if v < lo => ("FAIL", format!("{} under the low limit", text(lo - v))),
        (true, Some(false), Some(v)) => ("FAIL", format!("{} over the high limit", text(v - hi))),
        (true, Some(pass), None) => (if pass { "PASS" } else { "FAIL" }, String::new()),
    };
    let lamp = match (app.limit_on, app.limit_pass, app.limit_held) {
        (true, Some(true), held) => if held { 3 } else { 1 },
        (true, Some(false), held) => if held { 4 } else { 2 },
        _ => 0,
    };
    g.set_limit_word(word.into());
    g.set_limit_lamp(lamp);
    g.set_limit_why(why.into());
    let ruler = limit_ruler(lo, hi, judged, app.parts.spread);
    if g.get_limit_ruler() != ruler {
        g.set_limit_ruler(ruler);
    }
    let p = &app.parts;
    let count = |n: u64| if app.limit_on || p.total() > 0 { n.to_string() } else { "---".to_string() };
    let share = p.share().map(|s| format!("{s:.1} %")).unwrap_or_default();
    let cells = [
        ("Passed", count(p.passed), share),
        ("Failed low", count(p.low), String::new()),
        ("Failed high", count(p.high), String::new()),
    ];
    sync_rows(
        &b.limit_cells,
        cells.into_iter().map(|(name, value, unit)| StatCell {
            name: name.into(),
            value: value.into(),
            unit: unit.into(),
            note: SharedString::new(),
        }),
    );
}

/// The Limits view's window ruler as shares of its width: the window `lo` to `hi` in the middle two thirds, a quarter
/// of its width either side (limits alike: a window 2 % of their value wide; at zero a nanounit); the needle on the
/// value judged, or the end it is past; the parts' spread, held to the ruler.
fn limit_ruler(lo: f64, hi: f64, judged: Option<f64>, spread: Option<(f64, f64)>) -> LimitRuler {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let c = (lo + hi) / 2.0;
    let h = if hi > lo { (hi - lo) / 2.0 } else { (c.abs() * 0.01).max(1e-9) };
    let share = |v: f64| ((v - (c - 1.5 * h)) / (3.0 * h)) as f32;
    let needle = judged.map(share);
    let (from, to) = spread.map_or((0.0, 0.0), |(a, b)| (share(a).clamp(0.0, 1.0), share(b).clamp(0.0, 1.0)));
    LimitRuler {
        lo: share(lo),
        hi: share(hi),
        needle_on: needle.is_some_and(|x| (0.0..=1.0).contains(&x)),
        needle: needle.unwrap_or(0.0).clamp(0.0, 1.0),
        pin: match needle {
            Some(x) if x < 0.0 => -1,
            Some(x) if x > 1.0 => 1,
            _ => 0,
        },
        spread_on: spread.is_some(),
        spread_from: from,
        spread_to: to,
    }
}

/// The power functions' energy since its reset (`App::energy_text`), in the statistics' grid: the energy, the charge
/// and the time measured; their means over that time and when the count began; the time without a number in the
/// third column's last place, while there was any (RESET stands in its first).
fn push_energy(app: &App, b: &Binding) {
    let t = app.energy_text();
    let without = t.without.is_some();
    let cells = [
        ("Energy", t.energy.0, t.energy.1),
        ("Charge", t.charge.0, t.charge.1),
        ("Time", t.time, String::new()),
        ("Average power", t.power.0, t.power.1),
        ("Average current", t.current.0, t.current.1),
        ("Since", t.since, String::new()),
        ("", String::new(), String::new()),
        ("", String::new(), String::new()),
        (if without { "Without a reading" } else { "" }, t.without.unwrap_or_default(), String::new()),
    ];
    sync_rows(
        &b.energy_cells,
        cells.into_iter().map(|(name, value, unit)| StatCell {
            name: name.into(),
            value: value.into(),
            unit: unit.into(),
            note: SharedString::new(),
        }),
    );
}

/// The 2ND measurement's view: its function on the button, its value in its cells, and its own trend - live, over the
/// main trend's span, on a scale that follows its readings. Off: the grid alone.
fn push_second(ui: &MainWindow, app: &App, b: &Binding) {
    let g = ui.global::<UiMeter>();
    let theme = ui.global::<UiTheme>();
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let n = ui.get_second_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let mut chart = b.chart2.borrow_mut();
    let mut plot = Plot {
        w: n as u32,
        h: rows,
        ground: rgb(theme.get_panel()),
        grid: rgb(theme.get_dim()),
        trace: rgb(theme.get_text()),
        ol: rgb(theme.get_danger()),
        cols: vec![ColPx::default(); n],
        // its readings come between the main ones': the trace held across any stretch
        join: n as u32,
        ..Default::default()
    };
    let (mut ylabels, mut xlabels) = (Vec::new(), Vec::new());
    let mut unit = String::new();
    match app.second.as_ref() {
        None => {
            g.set_second_function("Off".into());
            sync_rows(&b.second_cells, []);
            // the frame's sixths and its middle
            plot.hlines = vec![(rows - 1) / 2];
            plot.vlines = (1..6).map(|k| ((n - 1) as f64 * f64::from(k) / 6.0).round() as u32).collect();
            // its readings went with it: the next 2ND starts its scale afresh
            chart.cols.invalidate();
            chart.hold.clear();
            chart.held_for = (0, 0, 0);
        }
        Some(s) => {
            let settings = s.meter.settings();
            let (value, value_unit) = app.second_parts();
            g.set_second_function(settings.function.name().into());
            g.set_second_unit(value_unit.into());
            g.set_second_color(if crate::app::is_overload(&value) { theme.get_danger() } else { theme.get_text() });
            sync_rows(&b.second_cells, cells(&shown(&value)));

            let mem = s.meter.memory();
            let span = mem.span();
            let now_ns = s.meter.now_ns();
            let t = now_ns as f64 * 1e-9;
            let first = mem.get(span.first).map(|r| r.t_ns as f64 * 1e-9);
            let dt = app.trend.column_seconds(n, t, first);
            let right = opendm858_dmm::core::columns::slot(now_ns, dt);
            let held_for = (std::sync::Arc::as_ptr(&mem) as u64, span.generation, dt.to_bits());
            if chart.held_for != held_for {
                if chart.held_for.0 != held_for.0 {
                    chart.cols.invalidate();
                }
                chart.hold.clear();
                chart.held_for = held_for;
            }
            chart.cols.update(&mem, right, dt, n);
            // the scale as the trend's: by the readings since a range set by hand (while it was the main read-out)
            let data = opendm858_dmm::core::columns::since_range_set(&chart.cols.cols).0;
            let lines = time_lines(n, dt, 0.0);
            plot.vlines = lines.iter().map(|&(x, _)| x).collect();
            xlabels = time_labels(&lines, n, dt, 0.0);
            let min_span = min_span(Calculation::None, settings.function, settings.rate, s.last.as_ref());
            if let Some(a) = chart.hold.update(data, min_span, t) {
                let last_row = (rows - 1) as f64;
                let row = |v: f64| ((a.hi() - v) / a.span() * last_row).round().clamp(0.0, last_row) as u32;
                plot.hlines = (1..a.n).map(|i| row(a.value(i))).collect();
                for (px, c) in plot.cols.iter_mut().zip(&chart.cols.cols) {
                    // (its scale holds every reading it goes by; one from before a range set by hand may lie beyond)
                    *px = col_px(c, row, |v| if v > a.hi() { -1 } else if v < a.lo { 1 } else { 0 });
                }
                // its scale in its read-out's prefix
                let places = s.last.as_ref().and_then(|r| crate::app::places(r, settings.rate));
                let (factor, prefix) = places.map_or_else(|| scale::axis_prefix(&a), |p| (p.factor, p.prefix));
                ylabels = value_labels(&a, factor, rows);
                unit = format!("{prefix}{}", settings.unit().symbol());
            }
        }
    }
    let at = Rect::new(ui.get_second_grid_x().round() as i32, ui.get_trend_grid_y().round() as i32, plot.w as i32, plot.h as i32);
    b.draw_chart(ui, at, &mut chart.plot, plot, |p, px, stride| p.draw(px, stride));
    g.set_second_chart_unit(unit.into());
    sync_rows(&b.ylabels2, ylabels);
    sync_rows(&b.xlabels2, xlabels);
}

/// What the range on show can read, in its function's units: its full scale, both signs for DC. `None` without a
/// reading, without a range table, or in dB.
fn range_extent(app: &App) -> Option<(f64, f64)> {
    let snap = app.meter.snapshot();
    let cfg = snap.config?;
    if !matches!(cfg.quantity, opendm858_dmm::core::math::Quantity::Measured) {
        return None;
    }
    let fs = opendm858_hal::dm858::range::reading_full_scale(cfg.function.wire(), cfg.range as i8);
    if fs <= 0.0 {
        return None;
    }
    Some(if matches!(cfg.function, Function::Dcv | Function::Dci | Function::DcPower) { (-fs, fs) } else { (0.0, fs) })
}

/// The longest stretch without a reading the trend's trace is held across: autorange's steps and a die probe pause the
/// readings well under a second (a probe 0.37 s on DC volts at Medium, 0.63 s on AC volts); a hold or a trigger wait
/// is a break.
const TRACE_JOIN_S: f64 = 2.0;

/// A column's pixels: its readings at the rows `row` gives them (the edge's for one beyond the scale), and where
/// `beyond` says its average lies: -1 over the scale's top, 1 under its bottom, 0 on it.
fn col_px(c: &opendm858_dmm::core::columns::Column, row: impl Fn(f64) -> u32, beyond: impl Fn(f64) -> i8) -> ColPx {
    ColPx {
        data: c.n > 0,
        first: row(c.first),
        last: row(c.last),
        top: row(c.max),
        bottom: row(c.min),
        mean: c.mean().map_or(0, &row),
        beyond: c.mean().map_or(0, &beyond),
        ol: c.ol,
        gap: c.gap,
    }
}

/// The prefix factor, the prefix and the unit symbol a value axis's labels are written in: the read-out's prefix while
/// the axis's values fit its integer places, so the labels, the marks and the digits read alike; the axis's own once
/// they do not (readings of a larger range still on show), and without a reading (dB and dBm as they are).
fn label_units(app: &App, axis: &scale::Axis) -> (f64, &'static str, &'static str) {
    let db = app.meter.calculation();
    let (factor, prefix) = match app.places() {
        _ if matches!(db, Calculation::Db | Calculation::Dbm) => (1.0, ""),
        p => scale::trend_prefix(axis, p.map(|p| (p.factor, p.prefix, p.int))),
    };
    let symbol = match db {
        Calculation::Db => "dB",
        Calculation::Dbm => "dBm",
        _ => app.meter.settings().unit().symbol(),
    };
    (factor, prefix, symbol)
}

/// The narrowest value axis: one count of the read-out's last digit (the range's full scale over 10 000 at Medium and
/// Fast, 4.5 digits, over 100 000 at Slow). The chart then resolves a tenth of that digit, the place the average and
/// the standard deviation beside it are written in (docs/resolution.md): the noise under the last digit shows as what
/// it is, and nothing finer than those figures say is blown up to fill the chart.
pub(crate) fn trend_min_span(app: &App) -> f64 {
    let s = app.meter.settings();
    min_span(app.meter.calculation(), s.function, s.rate, app.last.as_ref())
}

/// [`trend_min_span`] for a read-out in `function` at `rate` showing `last`: a count of the places it is written in
/// (a counter, continuity and a temperature have them from the reading alone); before a reading, of its range.
fn min_span(calculation: Calculation, function: Function, rate: Rate, last: Option<&opendm858_dmm::Reading>) -> f64 {
    if let Some(p) = last.and_then(|r| crate::app::places(r, rate)) {
        return 10f64.powi(-(p.dec as i32)) * p.factor;
    }
    if matches!(calculation, Calculation::Db | Calculation::Dbm) {
        return 0.001;
    }
    let index = match last.map(|r| r.range) {
        Some(Range::Index(i)) => i,
        _ => 0,
    };
    let fs = opendm858_hal::dm858::range::reading_full_scale(function.wire(), index as i8);
    let counts = if rate == Rate::Slow { 100_000.0 } else { 10_000.0 };
    if fs > 0.0 { fs / counts } else { 0.0 }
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

/// A row of the settings as the screen takes it (ui/meter.slint `SettingsRow`), its top `y` from the pane's content
/// top; `open` is the list open over the settings, whose button is outlined.
fn settings_row(row: &settings::Row, y: i32, h: i32, open: Option<ListKind>) -> SettingsRow {
    let mut r = SettingsRow {
        y: y as f32,
        h: h as f32,
        name: row.name.as_str().into(),
        note: row.note.as_str().into(),
        label: row.label.as_str().into(),
        off: row.off,
        locked: row.locked,
        signal: -1,
        at: -1,
        ..Default::default()
    };
    match &row.kind {
        Kind::Switch { on, .. } => {
            r.kind = 0;
            r.on = *on;
        }
        Kind::Choice { options, at } => {
            r.kind = 1;
            let opt = |i: usize| options.get(i).map_or(SharedString::new(), |o| o.0.as_str().into());
            (r.opt0, r.opt1, r.opt2, r.opt3) = (opt(0), opt(1), opt(2), opt(3));
            r.n_opts = options.len().min(4) as i32;
            r.at = at.map_or(-1, |a| a as i32);
        }
        Kind::Drop { value, list, .. } => {
            r.kind = 2;
            r.value = value.as_str().into();
            r.open = open == Some(*list);
        }
        Kind::Typed { value, hint, wide, .. } => {
            r.kind = 3;
            r.value = value.as_str().into();
            r.hint = hint.as_str().into();
            r.wide = *wide;
        }
        Kind::Page { value, signal, .. } => {
            r.kind = 4;
            r.value = value.as_str().into();
            r.signal = signal.unwrap_or(-1);
        }
        Kind::Command { word, armed, .. } => {
            r.kind = 5;
            r.value = word.as_str().into();
            r.armed = *armed;
        }
        Kind::Fact { value, warn } => {
            r.kind = 6;
            r.value = value.as_str().into();
            r.warn = *warn;
        }
        Kind::Slider => r.kind = 7,
        Kind::Pick { on, lock, signal, value, glyph, leads, .. } => {
            r.kind = 8;
            r.on = *on;
            r.lock = *lock;
            r.signal = signal.unwrap_or(-1);
            r.value = value.as_str().into();
            r.glyph = match glyph {
                settings::Glyph::None => -1,
            };
            r.leads = *leads;
        }
        Kind::Link { value, .. } => {
            r.kind = 13;
            r.value = value.as_str().into();
        }
        Kind::CalHead { columns, .. } => {
            r.kind = 14;
            r.on = *columns;
        }
        Kind::FileHead { sort } => {
            use crate::app::stick_files::SortBy;
            r.kind = 16;
            r.at = match sort.by {
                SortBy::Name => 0,
                SortBy::Size => 1,
                SortBy::Time => 2,
            };
            r.on = sort.desc;
        }
        Kind::FileLine { icon, size, when, open, menu, menu_open } => {
            r.kind = 17;
            r.glyph = *icon;
            r.value = size.as_str().into();
            r.hint = when.as_str().into();
            r.leads = open.is_some();
            r.n_opts = i32::from(menu.is_some());
            r.open = *menu_open;
        }
        Kind::TextLine { dim } => {
            r.kind = 20;
            r.on = *dim;
        }
        Kind::CalItem { sel, cols, wide, menu, menu_open, .. } => {
            r.kind = 15;
            r.on = *sel;
            (r.opt0, r.opt1, r.opt2) = (cols[0].as_str().into(), cols[1].as_str().into(), cols[2].as_str().into());
            r.wide = *wide;
            r.n_opts = i32::from(menu.is_some());
            r.open = *menu_open;
        }
        Kind::Scale { low, mid, high } => {
            r.kind = 10;
            (r.opt0, r.opt1, r.opt2) = (low.as_str().into(), mid.as_str().into(), high.as_str().into());
        }
        // (the drawing is the page's, Meter.wiring)
        Kind::Wiring(w) => {
            r.kind = 11;
            let opt = |i: usize| w.steps.get(i).map_or(SharedString::new(), |o| o.as_str().into());
            (r.opt0, r.opt1, r.opt2, r.opt3) = (opt(0), opt(1), opt(2), opt(3));
            r.n_opts = w.steps.len().min(4) as i32;
        }
    }
    r
}

impl Binding {
    /// The date's or the time's picker (ui/pickers.slint), when one is open: the date's grid of the month on view (or
    /// the year's months), the time's dial - its labels, where the picked one is, the hand to it (drawn again when it
    /// moved).
    fn push_picker(&self, g: &UiMeter, app: &App) {
        use crate::app::{DAYS, MONTHS};
        use crate::app::pickers::{DIAL, INNER, OUTER};
        let today = app.clock_is_set().then(|| app.local());
        if let Some(d) = app.date_pick() {
            g.set_picker(1);
            g.set_pick_weekday(DAYS[crate::app::weekday_of(d.year, d.month, d.day) as usize].into());
            g.set_pick_day(d.day.to_string().into());
            g.set_pick_month_year(format!("{} {}", MONTHS[d.month as usize - 1], d.year).into());
            let view = if d.months { d.view_year.to_string() } else { format!("{} {}", MONTHS[d.view_month as usize - 1], d.view_year) };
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
                let this = |n: u32| today.is_some_and(|t| t.year == d.view_year && t.month == d.view_month && t.day == n);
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
                    .chain((0..12).map(|i| label(if i == 0 { 0 } else { i + 12 }, INNER, i, if i == 0 { "00".into() } else { (i + 12).to_string() })))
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
fn hand(x: f32, y: f32) -> slint::Image {
    use crate::app::pickers::DIAL;
    let n = DIAL as u32;
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(n, n);
    let (ax, ay) = (DIAL / 2.0, DIAL / 2.0);
    let (dx, dy) = (x, y);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    let span = |a: f32, b: f32| ((a.min(b) - 2.0).floor().max(0.0) as u32, (a.max(b) + 2.0).ceil().min(DIAL - 1.0) as u32);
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

/// A folder's column heads, as scripts press them (`Sort: Name`).
const FILE_HEADS: [&str; 3] = ["Name", "Size", "Changed"];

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marks_labels_keep_clear_of_one_another_and_of_the_chart() {
        // apart already: each about its row
        assert_eq!(spread(&[20.0, 60.0, 100.0], 135.0), [20.0, 60.0, 100.0]);
        // two on one row: the second a line lower; the order they came in holds for equal rows
        assert_eq!(spread(&[50.0, 50.0, 90.0], 135.0), [50.0, 65.0, 90.0]);
        // the first no higher than a line under the unit on the top row
        assert_eq!(spread(&[0.0, 3.0, 70.0], 135.0), [14.0, 29.0, 70.0]);
        // whatever order they come in, the highest row first
        assert_eq!(spread(&[100.0, 20.0, 60.0], 135.0), [100.0, 20.0, 60.0]);
        // past the chart's end: all up together, the last 4 px under the end
        assert_eq!(spread(&[134.0, 134.0, 134.0, 134.0], 135.0), [94.0, 109.0, 124.0, 139.0]);
    }

    #[test]
    fn the_share_scale_goes_up_at_once_and_down_only_well_under_the_step_below() {
        // the first step that holds the tallest bar
        assert_eq!(share_top(0.0, 7.3), 8.0);
        assert_eq!(share_top(0.0, 8.0), 8.0);
        assert_eq!(share_top(0.0, 0.2), 1.0);
        assert_eq!(share_top(0.0, 100.0), 100.0);
        // a bar past the top: up at once
        assert_eq!(share_top(8.0, 8.4), 10.0);
        // a bar back under the step below: the top stays until it is under four fifths of it
        assert_eq!(share_top(10.0, 7.9), 10.0);
        assert_eq!(share_top(10.0, 6.5), 10.0);
        assert_eq!(share_top(10.0, 6.3), 8.0);
    }

    #[test]
    fn the_time_lines_stand_at_round_times_before_the_right_edge() {
        // a minute over 858 columns: a line every 10 s, the last on the left edge
        let dt = 60.0 / 858.0;
        let lines = time_lines(858, dt, 0.0);
        assert_eq!(lines.len(), 6);
        assert_eq!((lines[0].0, lines[0].1), (714, 10.0));
        assert_eq!((lines[5].0, lines[5].1), (0, 60.0));
        let labels = time_labels(&lines, 858, dt, 0.0);
        let text = |l: &BarLabel| format!("{}{} {}", l.sign, l.number, l.unit);
        assert_eq!(text(&labels[0]).trim(), "t", "now, under the right edge");
        assert_eq!(text(&labels[1]), "-10 s");
        assert_eq!((text(&labels[6]), labels[6].at), ("-60 s".to_string(), 0.0));
        // looking back 30 s: every time that much earlier, the edge's own under it
        let labels = time_labels(&time_lines(858, dt, 30.0), 858, dt, 30.0);
        assert_eq!((text(&labels[0]), text(&labels[1])), ("-30 s".to_string(), "-40 s".to_string()));
    }

    #[test]
    fn a_scales_label_comes_apart_into_its_sign_number_and_unit() {
        let parts = |t: &str| {
            let l = hung(t, 0.5);
            (l.sign.to_string(), l.number.to_string(), l.unit.to_string())
        };
        assert_eq!(parts("-50 s"), ("-".into(), "50".into(), "s".into()));
        assert_eq!(parts("-1:30"), ("-".into(), "1:30".into(), String::new()));
        assert_eq!(parts("-1:30 h"), ("-".into(), "1:30".into(), "h".into()));
        assert_eq!(parts("t"), (String::new(), "t".into(), String::new()));
        assert_eq!(parts("0.25"), (String::new(), "0.25".into(), String::new()));
    }

    #[test]
    fn a_drift_reads_in_the_uncertaintys_places_until_it_outgrows_them() {
        let micro = (1e-6, "\u{b5}", 1);
        assert_eq!(drift_text(0.2e-6, micro), ("+0.2".to_string(), "\u{b5}"));
        assert_eq!(drift_text(-12.34e-6, micro), ("-12.3".to_string(), "\u{b5}"));
        // one that rounds to nothing has no sign
        assert_eq!(drift_text(-0.04e-6, micro), ("0.0".to_string(), "\u{b5}"));
        // ten thousand and more: the next prefix, its digits kept
        assert_eq!(drift_text(9999.9e-6, micro), ("+9999.9".to_string(), "\u{b5}"));
        assert_eq!(drift_text(66066e-6, micro), ("+66.066".to_string(), "m"));
        assert_eq!(drift_text(-2.5e4, (1e-3, "m", 0)), ("-25.000".to_string(), "k"));
        // no reading to take a slope from
        assert_eq!(drift_text(f64::NAN, micro), ("---".to_string(), "\u{b5}"));
    }
}
