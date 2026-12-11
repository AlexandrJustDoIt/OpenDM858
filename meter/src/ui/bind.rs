// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The App's state into the Slint globals, once per frame. A property set to the value it already has costs
//! nothing and redraws nothing, so everything is simply set every frame; the repeated rows change only where they
//! differ.

use std::cell::RefCell;
use std::rc::Rc;

use opendm858_dmm::{Calculation, Function, Range, Rate, WarmupState};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::actions::Tables;
use super::hist;
use super::plot::{Buffers, ColPx, HistPlot, Plot};
use super::scale::{self, AxisHold};
use super::{AxisLabel, ButtonData, MainWindow, Meter as UiMeter, PageLine, Reading, StatRow, Theme as UiTheme, TimeLabel};
use crate::app::{full_scale_label, Action, App, ListKind, MenuPage, Overlay, Screen, TrendScale, DEFAULT_VALUE_FACE};
use super::layout::{self, Button};
use crate::theme::Theme;

pub(super) struct Binding {
    pub(super) tables: Rc<RefCell<Tables>>,
    list: Rc<VecModel<ButtonData>>,
    menu: Rc<VecModel<ButtonData>>,
    page: Rc<VecModel<ButtonData>>,
    page_lines: Rc<VecModel<PageLine>>,
    browse: Rc<VecModel<ButtonData>>,
    confirm: Rc<VecModel<ButtonData>>,
    keys: Rc<VecModel<ButtonData>>,
    /// the values, a character a cell, and the bar graph's segments
    main_cells: Rc<VecModel<SharedString>>,
    second_cells: Rc<VecModel<SharedString>>,
    bar_cells: Rc<VecModel<i32>>,
    /// the trend's columns, its axis and what its image shows now
    chart: RefCell<TrendChart>,
    /// the trend's scale labels and statistics
    ylabels: Rc<VecModel<AxisLabel>>,
    tlabels: Rc<VecModel<TimeLabel>>,
    stats: Rc<VecModel<StatRow>>,
    /// what each list that scrolls shows ([`List`]), for [`Binding::keep_scroll`]
    scrolled: RefCell<[Scrolled; 4]>,
    /// the popup of a newer release: its buttons; What's new: its lines, and the release they are of
    update: Rc<VecModel<ButtonData>>,
    notes: Rc<VecModel<PageLine>>,
    notes_of: RefCell<String>,
}

/// A list that scrolls: its Flickable's content-y is a property of the meter global.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum List {
    Menu = 0,
    Drop = 1,
    Browse = 2,
    Notes = 3,
}

impl List {
    pub(super) const ALL: [List; 4] = [List::Menu, List::Drop, List::Browse, List::Notes];

    /// Its Flickable, as `ElementQuery::match_id` finds it.
    pub(super) fn element_id(self) -> &'static str {
        match self {
            List::Menu => "MenuDialog::flick",
            List::Drop => "DropList::flick",
            List::Browse => "BrowseDialog::flick",
            List::Notes => "NotesPage::flick",
        }
    }

    /// How far it is scrolled: 0 at the top, negative further down.
    pub(super) fn scroll(self, ui: &MainWindow) -> f32 {
        let g = ui.global::<UiMeter>();
        match self {
            List::Menu => g.get_menu_scroll(),
            List::Drop => g.get_list_scroll(),
            List::Browse => g.get_browse_scroll(),
            List::Notes => g.get_notes_scroll(),
        }
    }

    pub(super) fn set_scroll(self, ui: &MainWindow, y: f32) {
        let g = ui.global::<UiMeter>();
        match self {
            List::Menu => g.set_menu_scroll(y),
            List::Drop => g.set_list_scroll(y),
            List::Browse => g.set_browse_scroll(y),
            List::Notes => g.set_notes_scroll(y),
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
    plot: Plot,
    bufs: Buffers,
    /// the statistics of the window the two cursors set, and what they were taken for: the segment, the window and
    /// the first reading after it (a reading landing in the window moves it)
    window: Option<((u64, u64, u64, u64), opendm858_dmm::core::stats::Stats)>,
    /// the memory, its segment, the REL offset and the column width the axis was held for: another one (a swap, a
    /// clear, REL, another span) starts it afresh
    held_for: (u64, u64, u64, u64),
    /// the histogram's counts and what its image shows
    hist: hist::Counts,
    hist_plot: HistPlot,
    /// the value axis drawn on the last frame (low, high), in the values as shown: two fingers start from it
    shown: Option<(f64, f64)>,
}

impl Binding {
    /// Keeps `list` scrolled where it is while it shows the same `key` (its page, list or folder; "" while closed): a
    /// new one starts at the top, and items that grew or shrank keep the place within their new end.
    fn keep_scroll(&self, ui: &MainWindow, list: List, key: String, content: i32, room: i32) {
        let now = Scrolled { key, content, room };
        let mut s = self.scrolled.borrow_mut();
        let was = &mut s[list as usize];
        if *was == now {
            return;
        }
        let y = if was.key == now.key { list.scroll(ui).clamp(-((content - room).max(0) as f32), 0.0) } else { 0.0 };
        list.set_scroll(ui, y);
        *was = now;
    }

    /// Scrolls the list that holds a button labelled `label` until all of it shows (a button scrolled out of its list is
    /// no element Slint's queries find); false when no list that scrolls has one.
    pub fn reveal(&self, ui: &MainWindow, label: &str) -> bool {
        let g = ui.global::<UiMeter>();
        let (menu, browse) = (layout::menu_rows_area(), layout::browse_area());
        let menu_content = self.menu.row_count() as f32 * 44.0 - 4.0;
        let lists = [
            (List::Menu, &self.menu, menu.y as f32, menu.h as f32, menu_content),
            (List::Drop, &self.list, g.get_list_y(), g.get_list_height(), g.get_list_content_height()),
            (List::Browse, &self.browse, browse.y as f32, browse.h as f32, g.get_browse_content_height()),
        ];
        for (list, model, top, room, content) in lists {
            let Some(b) = model.iter().find(|b| b.label == label) else { continue };
            let s = list.scroll(ui);
            let s = if b.y + s < top {
                top - b.y
            } else if b.y + b.h + s > top + room {
                top + room - (b.y + b.h)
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
                    base: (18 + i as i32 * LINE) as f32,
                }),
            );
        }
        let room = 470 - 40 - 76;
        let content = g.get_notes_content_height() as i32;
        self.keep_scroll(ui, List::Notes, r.tag.clone(), content, room);
    }

    /// The trend's value axis on show (low, high), as drawn on the last frame.
    pub fn shown_axis(&self) -> Option<(f64, f64)> {
        self.chart.borrow().shown
    }

    pub(super) fn new(ui: &MainWindow) -> Self {
        let b = Self {
            tables: Rc::new(RefCell::new(Tables::default())),
            list: Rc::new(VecModel::default()),
            menu: Rc::new(VecModel::default()),
            page: Rc::new(VecModel::default()),
            page_lines: Rc::new(VecModel::default()),
            browse: Rc::new(VecModel::default()),
            confirm: Rc::new(VecModel::default()),
            keys: Rc::new(VecModel::default()),
            main_cells: Rc::new(VecModel::default()),
            second_cells: Rc::new(VecModel::default()),
            bar_cells: Rc::new(VecModel::default()),
            chart: RefCell::new(TrendChart::default()),
            ylabels: Rc::new(VecModel::default()),
            tlabels: Rc::new(VecModel::default()),
            stats: Rc::new(VecModel::default()),
            scrolled: RefCell::default(),
            update: Rc::new(VecModel::default()),
            notes: Rc::new(VecModel::default()),
            notes_of: RefCell::default(),
        };
        let g = ui.global::<UiMeter>();
        g.set_list_items(ModelRc::from(b.list.clone()));
        g.set_menu_rows(ModelRc::from(b.menu.clone()));
        g.set_page_items(ModelRc::from(b.page.clone()));
        g.set_page_lines(ModelRc::from(b.page_lines.clone()));
        g.set_browse_items(ModelRc::from(b.browse.clone()));
        g.set_browse_confirm_items(ModelRc::from(b.confirm.clone()));
        g.set_update_items(ModelRc::from(b.update.clone()));
        g.set_notes_lines(ModelRc::from(b.notes.clone()));
        g.set_kb_keys(ModelRc::from(b.keys.clone()));
        g.set_main_cells(ModelRc::from(b.main_cells.clone()));
        g.set_second_cells(ModelRc::from(b.second_cells.clone()));
        g.set_bar_cells(ModelRc::from(b.bar_cells.clone()));
        g.set_trend_ylabels(ModelRc::from(b.ylabels.clone()));
        g.set_trend_tlabels(ModelRc::from(b.tlabels.clone()));
        g.set_trend_stats(ModelRc::from(b.stats.clone()));
        b
    }

    /// Shows `app` in `ui`.
    /// The bargraph alone: what a frame between the paced ones shows (live.rs).
    pub(super) fn push_bar(&self, ui: &MainWindow, app: &App) {
        push_bar(ui, app, &app.range_label(), &self.bar_cells);
    }

    pub(super) fn push(&self, ui: &MainWindow, app: &App) {
        set_theme(ui, &app.theme);
        let g = ui.global::<UiMeter>();
        let mut tables = self.tables.borrow_mut();
        let top = app.overlays().last();

        push_top_bar(ui, app, &mut tables);
        // the 2ND first: it changes the room the trend has
        g.set_second_on(app.screen == Screen::Main && app.second.is_some());
        if let Some(s) = app.second.as_ref() {
            let (value, unit) = app.second_parts();
            let color = if value == "OL" { app.theme.danger } else { app.theme.value };
            let range = app.second_range_label();
            g.set_second(reading(s.meter.settings().function.name(), &range, &value, unit, color));
            sync_rows(&self.second_cells, cells(&shown(&value)));
        }
        push_main(ui, app, &self.main_cells, &self.bar_cells, self);
        g.set_function_index(
            layout::FN_ROW.iter().position(|&f| f == app.meter.settings().function).map_or(-1, |i| i as i32),
        );

        // the list on top; the menu under it
        match top {
            Some(Overlay::List(kind)) => {
                let mut items = layout::list_items(app, *kind);
                if *kind == ListKind::TrendSpan {
                    // the spans rise from the trend's chip, wherever the value size and the 2ND put it
                    let h = items.iter().map(|b| b.rect.y + b.rect.h).max().unwrap_or(0);
                    let (x, y) = (ui.get_trend_list_x() as i32, ui.get_trend_list_y() as i32 - h - 4);
                    for b in &mut items {
                        b.rect.x += x;
                        b.rect.y += y.max(layout::TOP.h + 2);
                    }
                }
                let x0 = items.iter().map(|b| b.rect.x).min().unwrap_or(0);
                let y0 = items.iter().map(|b| b.rect.y).min().unwrap_or(0);
                let x1 = items.iter().map(|b| b.rect.x + b.rect.w).max().unwrap_or(0);
                let y1 = items.iter().map(|b| b.rect.y + b.rect.h).max().unwrap_or(0);
                // the box ends 4 px above the screen's edge: a longer list scrolls in it
                let shown = y1.min(layout::H - 8);
                g.set_list_x(x0 as f32);
                g.set_list_y(y0 as f32);
                g.set_list_width((x1 - x0) as f32);
                g.set_list_height((shown - y0) as f32);
                g.set_list_content_height((y1 - y0) as f32);
                self.keep_scroll(ui, List::Drop, format!("{kind:?}"), y1 - y0, shown - y0);
                g.set_list_anchor(match kind {
                    ListKind::Range | ListKind::Sensor => 1,
                    ListKind::Rate => 2,
                    _ => 0,
                });
                // network names are longer than "Mega" - the WiFi list's type is smaller
                g.set_list_font(match kind {
                    ListKind::WifiSsid => 16.0,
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
        // the page on show of the menu, under a list or the keyboard opened from it
        let menu = app.menu_page();
        g.set_menu_shown(menu.is_some());
        if let Some(page) = menu {
            g.set_menu_title(page.title().into());
            g.set_menu_back(app.menu_depth() > 1);
            let rows = layout::menu_items(app);
            let content = rows.len() as i32 * 44 - 4;
            tables.menu = sync(&self.menu, &rows);
            self.keep_scroll(ui, List::Menu, format!("{page:?}"), content, layout::menu_rows_area().h);
        } else {
            tables.menu = sync(&self.menu, &[]);
            self.keep_scroll(ui, List::Menu, String::new(), 0, 0);
        }
        g.set_brightness(app.brightness as i32);

        let shown = !matches!(app.screen, Screen::Main | Screen::Browse | Screen::Notes);
        g.set_page_shown(shown);
        let (title, lines) = if shown { page_text(app) } else { (String::new(), Vec::new()) };
        g.set_page_title(title.into());
        sync_lines(&self.page_lines, lines);
        tables.page = sync(&self.page, &if shown { layout::body(app) } else { Vec::new() });

        let browse = app.screen == Screen::Browse;
        g.set_browse_shown(browse);
        g.set_browse_path(app.browse_dir.as_str().into());
        let entries = if browse { layout::browse_items(app) } else { Vec::new() };
        let area = layout::browse_area();
        let content = entries.iter().map(|b| b.rect.y + b.rect.h - area.y).max().unwrap_or(0);
        g.set_browse_content_height(content as f32);
        tables.browse = sync(&self.browse, &entries);
        let folder = if browse { format!("folder {}", app.browse_dir) } else { String::new() };
        self.keep_scroll(ui, List::Browse, folder, content, area.h);
        // the popup of a newer release, and its notes
        let popup = app.overlays().iter().any(|o| matches!(o, Overlay::UpdateFound));
        g.set_update_shown(popup);
        if popup {
            let (title, detail, progress) = app.ota.popup_text();
            g.set_update_title(title.into());
            g.set_update_detail(detail.into());
            g.set_update_progress(progress.into());
        }
        tables.update = sync(&self.update, &if popup { layout::update_popup_items(app) } else { Vec::new() });
        self.push_notes(ui, app);
        // the install question draws over any screen: the browser's, or the main one after a network upload
        let confirm = app.install_confirm();
        g.set_browse_confirm(confirm.unwrap_or("").into());
        tables.confirm = sync(&self.confirm, &if confirm.is_some() { layout::browse_confirm_items() } else { Vec::new() });

        match app.keyboard() {
            Some(kb) => {
                g.set_kb_shown(true);
                g.set_kb_target(kb.target.name().into());
                g.set_kb_text(kb.buf.as_str().into());
                g.set_kb_caret((app.frames / 15).is_multiple_of(2));
                tables.keys = sync(&self.keys, &layout::keyboard_keys(app));
            }
            None => {
                g.set_kb_shown(false);
                tables.keys = sync(&self.keys, &[]);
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
                other => (other.name().into(), vec![line("", "no settings for this function".into(), 0, 58)]),
            }
        }
        Screen::Math => {
            // the statistics as the read-out writes them: its prefix and its range's resolution
            let (_, unit) = app.main_parts();
            let places = app.places();
            let symbol = match app.meter.calculation() {
                Calculation::Db => "dB",
                Calculation::Dbm => "dBm",
                _ => app.meter.settings().function.unit().symbol(),
            };
            let unit = places.map_or(unit, |p| format!("{}{symbol}", p.prefix));
            let disp = if unit.is_empty() { 1.0 } else { 1.0 / layout::unit_mul(&unit) };
            let u = if unit.is_empty() { String::new() } else { format!(" {unit}") };
            let num = |v: f64| places.map_or_else(|| layout::fmt_num(v * disp), |p| p.text(v));
            let lines = match layout::trend_stats(app) {
                Some(s) => vec![
                    line("", format!("MAX {}{u}    MIN {}{u}", num(s.max), num(s.min)), 1, 64),
                    line(
                        "",
                        format!(
                            "AVG {}{u}    SDEV {}{u}    P-P {}{u}    n {}",
                            num(s.mean),
                            num(s.sdev()),
                            num(s.span()),
                            s.n
                        ),
                        2,
                        94,
                    ),
                ],
                None => vec![line("", "no statistics yet".into(), 0, 70)],
            };
            ("Math".into(), lines)
        }
        Screen::Trigger => ("Trigger".into(), Vec::new()),
        Screen::Second => ("2ND Measurement".into(), Vec::new()),
        Screen::About => {
            let rows = layout::about_rows(app).into_iter().enumerate();
            ("About".into(), rows.map(|(i, (k, v))| line(&k, v, 3, 68 + 38 * i as i32)).collect())
        }
        Screen::Main | Screen::Browse | Screen::Notes => (String::new(), Vec::new()),
    }
}

/// Makes `model` show `lines`, touching it only if they differ.
fn sync_lines(model: &VecModel<PageLine>, lines: Vec<PageLine>) {
    let same = model.row_count() == lines.len() && lines.iter().enumerate().all(|(i, l)| model.row_data(i).as_ref() == Some(l));
    if !same {
        model.set_vec(lines);
    }
}

fn push_top_bar(ui: &MainWindow, app: &App, tables: &mut Tables) {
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
    g.set_range_open(app.list_open(ListKind::Range) || app.list_open(ListKind::Sensor));
    tables.range = if s.function == Function::Sensor { Action::SensorTypeDropdown } else { Action::RangeDropdown };
    let fixed = Rate::fixed_for(s.function);
    g.set_rate_label(fixed.unwrap_or(s.rate).word().to_uppercase().into());
    g.set_rate_fixed(fixed.is_some());
    g.set_rate_open(app.list_open(ListKind::Rate));
    match app.warmup.temperature() {
        Some(c) => {
            g.set_warmup_shown(true);
            g.set_warmup_settled(app.warmup.state() == WarmupState::Settled);
            g.set_warmup_value(format!("{c:.1} \u{b0}C").into());
        }
        None => g.set_warmup_shown(false),
    }
    g.set_rel_on(app.meter.calculation() == Calculation::Rel);
    g.set_math_on(app.screen == Screen::Math);
    g.set_trigger_on(app.screen == Screen::Trigger);
    g.set_lan_up(app.lan_state.up);
    g.set_lan_value(app.lan_state.value().into());
    g.set_lan_active(app.menu_page() == Some(MenuPage::Network) || app.menu_page() == Some(MenuPage::Wifi));
    // the WLAN line only shows while WiFi is on and a dongle is in
    match app.wlan_state.as_ref().filter(|_| app.net.wifi_on) {
        Some(w) => {
            g.set_wlan_shown(true);
            g.set_wlan_up(w.up);
            g.set_wlan_value(w.value().into());
        }
        None => g.set_wlan_shown(false),
    }
    g.set_menu_open(app.menu_page().is_some());
}

/// The main read-out: the reading, the left column, the bar graph and the trend.
fn push_main(
    ui: &MainWindow,
    app: &App,
    value_cells: &VecModel<SharedString>,
    bar_cells: &VecModel<i32>,
    trend: &Binding,
) {
    let g = ui.global::<UiMeter>();
    let s = app.meter.settings();
    let t = &app.theme;
    let (value, unit) = app.main_parts();
    let range = app.range_label();
    let limit_fail = app.limit_on && matches!(app.limit_pass, Some(false));
    let limit_pass = app.limit_on && matches!(app.limit_pass, Some(true));
    let color = if value == "OL" || limit_fail { t.danger } else if limit_pass { t.accent } else { t.value };
    g.set_main(reading(s.function.name(), &range, &value, unit.clone(), color));
    let value = shown(&value);
    sync_rows(value_cells, cells(&value));
    // every cell an 8 (a point has no cell of its own): the size follows the range's places, not the reading
    g.set_main_shape(value.chars().map(|c| if matches!(c, '.' | ',') { c } else { '8' }).collect::<String>().into());
    g.set_value_fill(app.value_font.fill() as f32 / 100.0);
    g.set_value_face(app.value_face.as_str().into());
    g.set_value_reach(value_reach(&app.value_face));
    g.set_range_caption(if range.starts_with("AUTO") { "AUTO RANGE" } else { "MANUAL RANGE" }.into());
    g.set_resolution(format!("{:.1} digits", s.rate.resolution_halves(s.function) as f64 / 2.0).into());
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
    push_bar(ui, app, &range, bar_cells);
    push_trend(ui, app, &unit, trend);
}

/// How far a value face's ink reaches past a character's advance, as a share of its size: a cell's text is drawn
/// only inside its box, which reaches that far on both sides. DSEG7's digits stay inside their advance; its decimal
/// point, which shares its digit's cell, reaches 0.018 past it. A face a user added may be italic and reach further.
fn value_reach(face: &str) -> f32 {
    if face == DEFAULT_VALUE_FACE { 0.05 } else { 0.2 }
}

/// A value as drawn: seven segments show the overload as 0L (the face draws a letter O as a small o).
fn shown(value: &str) -> String {
    if value == "OL" { "0L".into() } else { value.into() }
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

/// One read-out's texts but the value: the range splits into two lines in the left column.
fn reading(function: &str, range: &str, value: &str, unit: String, color: u32) -> Reading {
    let (range1, range2) = match range.strip_prefix("AUTO ") {
        Some(rest) => ("AUTO", rest),
        // a label-like head goes on its own line ("THR" over "10 ohm"); a number keeps its unit
        None => match range.split_once(' ') {
            Some((head, rest)) if !head.starts_with(|c: char| c.is_ascii_digit()) => (head, rest),
            _ => (range, ""),
        },
    };
    let overload = value == "OL";
    Reading {
        function: function.into(),
        range1: range1.into(),
        range2: range2.into(),
        overload,
        unit: unit.into(),
        color: color_of(color),
    }
}

/// FREQ and PERIOD: the counter's duty cycle, the pulse width, and the reciprocal of the reading.
fn push_counter(ui: &MainWindow, app: &App) {
    let g = ui.global::<UiMeter>();
    let func = app.meter.settings().function;
    let last = app.last.as_ref().filter(|_| matches!(func, Function::Freq | Function::Period));
    let Some((last, duty)) = last.and_then(|l| l.duty_pct.map(|d| (l, d))) else {
        g.set_duty("".into());
        g.set_width("".into());
        g.set_reciprocal("".into());
        return;
    };
    let period = if last.raw > 0.0 { if func == Function::Freq { 1.0 / last.raw } else { last.raw } } else { 0.0 };
    g.set_duty(format!("Duty {duty:.1} %").into());
    g.set_width(if period > 0.0 { format!("Width {}", layout::fmt_seconds(period * duty / 100.0)) } else { "Width ---".into() }.into());
    let other = if func == Function::Freq {
        if period > 0.0 { format!("Period {}", layout::fmt_seconds(period)) } else { "Period ---".into() }
    } else if period > 0.0 {
        let hz = 1.0 / period;
        let (scaled, prefix) = if hz >= 1e6 { (hz / 1e6, "M") } else if hz >= 1e3 { (hz / 1e3, "k") } else { (hz, "") };
        let digits = if scaled >= 100.0 { 2 } else if scaled >= 10.0 { 3 } else { 4 };
        format!("Freq {scaled:.digits$} {prefix}Hz")
    } else {
        "Freq ---".into()
    };
    g.set_reciprocal(other.into());
}

/// The bar graph: the reading as a share of the range's full scale, from the centre for DC.
fn push_bar(ui: &MainWindow, app: &App, range: &str, segments: &VecModel<i32>) {
    const SEGS: i32 = 50;
    let g = ui.global::<UiMeter>();
    let func = app.meter.settings().function;
    let bipolar = matches!(func, Function::Dcv | Function::Dci);
    let fs_base = layout::parse_range_full_scale(range, func);
    // every frame the core's newest conversion (a contact between overloads kept, continuity's lowest - core/bar.rs),
    // on the range it was taken on; before one, the newest reading
    let sample = app.bar.filter(|b| b.function == func).map(|b| {
        let fs = match func {
            Function::Cont => Some(1000.0),
            Function::Diode => Some(2.0),
            f => Some(opendm858_hal::dm858::range::full_scale(f.wire(), b.range as i8)).filter(|fs| *fs > 0.0),
        };
        (b.value, b.overload, fs.or(fs_base))
    });
    let (value, overload, fs) = match sample {
        Some(s) => s,
        None => match app.newest.as_ref().or(app.last.as_ref()) {
            Some(l) => (l.value, l.overload, fs_base),
            None => (f64::NAN, false, fs_base),
        },
    };
    let frac = (value.is_finite() || overload)
        .then(|| layout::bar_fraction(value, fs.unwrap_or_else(|| value.abs().max(1.0)), overload, bipolar))
        .flatten();
    let (from, to) = match frac {
        _ if overload => (0, SEGS),
        None => (0, 0),
        Some(f) if bipolar => {
            let half = SEGS / 2;
            let k = ((f.abs() * half as f64) + 0.5) as i32;
            let k = k.clamp(0, half);
            if f >= 0.0 { (half, half + k) } else { (half - k, half) }
        }
        Some(f) => (0, (((f.abs() * SEGS as f64) + 0.5) as i32).clamp(0, SEGS)),
    };
    g.set_bar_bipolar(bipolar);
    let lit = if overload { 2 } else { 1 };
    sync_rows(segments, (0..SEGS).map(|i| if i >= from && i < to { lit } else { 0 }));
    let clean = range.strip_prefix("AUTO ").unwrap_or(range);
    let mut parts = clean.split_whitespace();
    let fs = parts.next().and_then(|n| n.replace(',', ".").parse::<f64>().ok());
    let unit = parts.next().unwrap_or("");
    let with_unit = |s: &str| if unit.is_empty() { s.to_string() } else { format!("{s} {unit}") };
    let (min, mid, max) = match fs {
        Some(fs) if bipolar => (with_unit(&layout::fmt_num(-fs)), with_unit("0"), with_unit(&layout::fmt_num(fs))),
        Some(fs) => (with_unit("0"), with_unit(&layout::fmt_num(fs / 2.0)), with_unit(&layout::fmt_num(fs))),
        None => ("-".to_string(), "-".to_string(), "-".to_string()),
    };
    g.set_bar_min(min.into());
    g.set_bar_mid(mid.into());
    g.set_bar_max(max.into());
}

/// The trend: the readings in columns of time over a grid fixed to now (the right edge), on a value axis that holds
/// still (scale.rs), REL drawn as an offset; the scale labels; the statistics since the last clear and the REL
/// reference in the axis's units (before there is one, the read-out's: `unit`). The image is drawn again only when
/// what it shows changed.
fn push_trend(ui: &MainWindow, app: &App, unit: &str, b: &Binding) {
    let g = ui.global::<UiMeter>();
    g.set_trend_span(app.trend.span.label().into());
    let n = ui.get_trend_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let mut chart = b.chart.borrow_mut();
    let mem = app.meter.memory();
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
    let held_for = (std::sync::Arc::as_ptr(&mem) as u64, span.generation, off.to_bits(), dt.to_bits());
    if chart.held_for != held_for {
        if chart.held_for.0 != held_for.0 {
            // the other read-out's memory (a swap): its columns are not these
            chart.cols.invalidate();
        }
        chart.hold.clear();
        chart.held_for = held_for;
    }
    chart.cols.update(&mem, right, dt, n);
    let shown = chart.cols.cols.iter().filter(|c| c.n > 0);
    let data = shown.fold(None, |acc: Option<(f64, f64)>, c| {
        let (lo, hi) = (c.min - off, c.max - off);
        Some(acc.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))))
    });
    g.set_trend_note(
        if span.is_empty() {
            "no trend data"
        } else if data.is_none() && chart.cols.cols.iter().any(|c| c.ol) {
            "OL / no data"
        } else {
            ""
        }
        .into(),
    );
    // the limits while they are on, and REL's zero: lines across the chart (in the values as shown)
    let mut marks: Vec<(f64, Color)> = Vec::new();
    let theme = ui.global::<UiTheme>();
    if app.limit_on {
        marks.push((app.limit_lo, theme.get_danger()));
        marks.push((app.limit_hi, theme.get_danger()));
    }
    if app.meter.calculation() == Calculation::Rel {
        marks.push((0.0, theme.get_accent()));
    }
    let min_span = trend_min_span(app);
    let axis = match app.trend.scale {
        // the readings, and the limits while they are on
        TrendScale::Auto => {
            let lim = app.limit_on.then(|| (app.limit_lo.min(app.limit_hi), app.limit_lo.max(app.limit_hi)));
            let both = match (data, lim) {
                (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                (d, None) => d,
                (None, l) => l,
            };
            chart.hold.update(both, min_span, t)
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
        // where two fingers put it: drawn exactly, below
        TrendScale::Manual => None,
    };
    let manual = (app.trend.scale == TrendScale::Manual).then_some(app.trend.manual);
    chart.shown = axis.map(|a| (a.lo, a.hi())).or(manual);

    // the chart: value to row on the axis, the time lines at fixed distances from now
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let left = right - n as i64 + 1;
    let column = |t_ns: u64| opendm858_dmm::core::columns::slot(t_ns, dt) - left;
    let mut plot = Plot {
        w: n as u32,
        h: rows,
        grid: rgb(theme.get_grid()),
        trace: rgb(theme.get_plot()),
        ol: rgb(theme.get_danger()),
        hlines: Vec::new(),
        vlines: Vec::new(),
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
        cols: vec![ColPx::default(); n],
    };
    let step = scale::time_step(dt * n as f64);
    let vlines: Vec<(u32, f64)> = (1..)
        .map(|i| (i, (n - 1) as f64 - (i as f64 * step / dt).round()))
        .take_while(|&(_, x)| x >= 0.0)
        .map(|(i, x)| (x as u32, i as f64 * step + behind))
        .collect();
    plot.vlines = vlines.iter().map(|&(x, _)| x).collect();
    if let Some(a) = axis {
        let row = |v: f64| (((a.hi() - (v - off)) / a.span() * (rows - 1) as f64).round().clamp(0.0, (rows - 1) as f64)) as u32;
        plot.hlines = (1..scale::DIVISIONS).map(|i| row(a.value(i) + off)).collect();
        // a mark on the chart, not one pinned to its edge
        plot.marks = marks
            .iter()
            .filter(|(v, _)| a.contains(*v, *v))
            .map(|&(v, c)| (row(v + off), rgb(c)))
            .collect();
        for (px, c) in plot.cols.iter_mut().zip(&chart.cols.cols) {
            *px = col_px(c, row);
        }
    } else if let Some((lo, hi)) = manual {
        // the readings mapped exactly onto lo..hi (so they stay under the fingers), lines at round values inside
        let span = (hi - lo).max(f64::MIN_POSITIVE);
        let row = |v: f64| (((hi - (v - off)) / span * (rows - 1) as f64).round().clamp(0.0, (rows - 1) as f64)) as u32;
        plot.hlines = scale::ticks(lo, hi).1.iter().map(|&v| row(v + off)).collect();
        let inside = marks.iter().filter(|(v, _)| (lo..=hi).contains(v));
        plot.marks = inside.map(|&(v, c)| (row(v + off), rgb(c))).collect();
        for (px, c) in plot.cols.iter_mut().zip(&chart.cols.cols) {
            *px = col_px(c, row);
        }
    }
    g.set_trend_hist(app.trend.hist);
    if app.trend.hist {
        push_hist(ui, app, &mut chart, &mem, off, n, rows, b);
        // the time chart draws again when it is back
        chart.plot = Plot::default();
    } else {
        chart.hist_plot = HistPlot::default();
        if chart.plot != plot {
            g.set_trend_image(plot.draw(&mut chart.bufs));
            chart.plot = plot;
        }

        // the labels: the value scale's (the unit on the top one; a short trend keeps the ends), the time scale's
        let mut ylabels = Vec::new();
        if let Some(a) = axis {
            let (factor, prefix, symbol) = label_units(app, &a);
            let texts = scale::axis_labels(&a, factor);
            let compact = ui.get_trend_compact();
            for (i, text) in texts.iter().enumerate().rev() {
                let i = i as u32;
                if compact && i != 0 && i != scale::DIVISIONS {
                    continue;
                }
                let y = (scale::DIVISIONS - i) as f32 * (rows - 1) as f32 / scale::DIVISIONS as f32;
                let (text, base) = if i == scale::DIVISIONS {
                    (format!("{text} {prefix}{symbol}"), 10.0)
                } else if i == 0 {
                    (text.clone(), rows as f32)
                } else {
                    (text.clone(), y.round() + 4.0)
                };
                ylabels.push(AxisLabel { text: text.into(), y: base });
            }
        } else if let Some((lo, hi)) = manual {
            // a label at each round value (the unit on the top one; a short trend keeps the ends)
            let whole = scale::Axis { lo, step: (hi - lo) / scale::DIVISIONS as f64 };
            let (factor, prefix, symbol) = label_units(app, &whole);
            let (step, ticks) = scale::ticks(lo, hi);
            let dec = (-((step / factor).log10() + 1e-9).floor()).clamp(0.0, 6.0) as usize;
            let span = (hi - lo).max(f64::MIN_POSITIVE);
            let compact = ui.get_trend_compact();
            let top = ticks.len().saturating_sub(1);
            for (i, &v) in ticks.iter().enumerate().rev() {
                if compact && i != 0 && i != top {
                    continue;
                }
                let x = v / factor;
                let x = if x.abs() < step / factor * 1e-6 { 0.0 } else { x };
                let text = if i == top { format!("{x:.dec$} {prefix}{symbol}") } else { format!("{x:.dec$}") };
                let y = ((hi - v) / span * (rows - 1) as f64) as f32;
                ylabels.push(AxisLabel { text: text.into(), y: (y.round() + 4.0).clamp(10.0, rows as f32) });
            }
        }
        sync_rows(&b.ylabels, ylabels);
        sync_rows(
            &b.tlabels,
            vlines.iter().map(|&(x, ago)| TimeLabel { text: scale::time_label(ago).into(), x: x as f32 }),
        );
    }

    // the statistics since the last clear and the cursor's value as the read-out writes them - its prefix (the axis
    // labels' too) and its range's resolution; before a reading, in the axis's units
    let places = app.places();
    let disp = match axis {
        Some(a) if !matches!(app.meter.calculation(), Calculation::Db | Calculation::Dbm) => 1.0 / scale::axis_prefix(&a).0,
        _ => 1.0 / layout::unit_mul(unit),
    };
    let num = |v: f64| match places {
        Some(p) => p.text(v),
        None if v.is_finite() => layout::fmt_num(v * disp),
        None => "---".to_string(),
    };
    // two cursors: the statistics of the readings between them; else those since the last clear
    let window = app.trend.window().map(|(lo, hi)| {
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
    let st = match window {
        Some((_, s)) => Some(s.shifted(off).welford()).filter(|w| w.n > 0),
        None => layout::trend_stats(app),
    };
    // what the cursors read: one, the time and the column's average there; two, how far apart they are
    let cursor = match (app.trend.cursors, window) {
        (_, Some((d, _))) => format!("\u{394} {}", scale::time_label(d as f64 * 1e-9).trim_start_matches('-')),
        ([Some(c), None], _) => {
            let x = column(c);
            let col = usize::try_from(x).ok().and_then(|x| chart.cols.cols.get(x));
            let v = col.and_then(|c| c.mean()).map_or("---".to_string(), |m| num(m - off));
            format!("{}  {v}", scale::time_label(now_ns.saturating_sub(c) as f64 * 1e-9))
        }
        _ => String::new(),
    };
    g.set_trend_paused(app.trend.is_paused());
    g.set_trend_cursor(cursor.into());
    let (max, min, avg, sdev, pp, n) = match st {
        Some(s) => (num(s.max), num(s.min), num(s.mean), num(s.sdev()), num(s.span()), s.n),
        None => (num(f64::NAN), num(f64::NAN), num(f64::NAN), num(f64::NAN), num(f64::NAN), 0),
    };
    let mut rows = vec![("MAX", max), ("MIN", min), ("AVG", avg), ("SDEV", sdev)];
    if !ui.get_trend_compact() {
        rows.push(("P-P", pp));
    }
    sync_rows(&b.stats, rows.into_iter().map(|(c, v)| StatRow { caption: c.into(), value: v.into() }));
    g.set_trend_count(format!("n {n}").into());
    let since = match window {
        Some((d, _)) => d / 1_000_000_000,
        None => app.meter.statistics().first_t_ns.map_or(0.0, |s0| (t - s0 as f64 * 1e-9).max(0.0)) as u64,
    };
    g.set_trend_since(if since >= 3600 {
        format!("{}:{:02}:{:02}", since / 3600, since / 60 % 60, since % 60)
    } else {
        format!("{}:{:02}", since / 60, since % 60)
    }
    .into());
    g.set_trend_rel(match (app.meter.calculation(), app.meter.reference()) {
        (Calculation::Rel, Some(r)) => num(r).into(),
        _ => SharedString::new(),
    });
}

/// The histogram in the chart's place (see `hist.rs`): bars of the readings since the last clear at the read-out's
/// resolution, the count scale up the side, the value scale under the bars as the read-out writes it, and the mean
/// and one standard deviation either side of it.
#[allow(clippy::too_many_arguments)]
fn push_hist(
    ui: &MainWindow,
    app: &App,
    chart: &mut TrendChart,
    mem: &std::sync::Arc<opendm858_dmm::core::memory::Memory>,
    off: f64,
    n: usize,
    rows: u32,
    b: &Binding,
) {
    let g = ui.global::<UiMeter>();
    let theme = ui.global::<UiTheme>();
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let places = app.places();
    // the read-out's step, in the function's units: one count of its last digit
    let step = places.map_or(trend_min_span(app) / 10.0, |p| 10f64.powi(-(p.dec as i32)) * p.factor);
    chart.hist.update(mem, std::sync::Arc::as_ptr(mem) as u64, off, step);
    let mut plot = HistPlot {
        w: n as u32,
        h: rows,
        grid: rgb(theme.get_grid()),
        bar: rgb(theme.get_plot()),
        mark: rgb(theme.get_accent()),
        ..Default::default()
    };
    let (mut ylabels, mut tlabels) = (Vec::new(), Vec::new());
    match chart.hist.extent() {
        None => g.set_trend_note(if chart.hist.ol > 0 { "OL / no data" } else { "no trend data" }.into()),
        Some((lo, hi)) => {
            g.set_trend_note(SharedString::new());
            // the readings' extent on a round scale, at least ten steps wide
            let a = scale::nice_axis(lo, hi, 10.0 * chart.hist.step());
            let bars = chart.hist.bars(a.lo, a.hi(), (n / 3).max(1));
            let top = count_top(bars.counts.iter().copied().max().unwrap_or(1));
            let last = (n - 1) as f64;
            let col = |v: f64| ((v - a.lo) / a.span() * last).round().clamp(0.0, last) as u32;
            let row = |c: f64| ((top - c) / top * (rows - 1) as f64).round().clamp(0.0, (rows - 1) as f64) as u32;
            plot.hlines = (1..scale::DIVISIONS).map(|i| row(top * i as f64 / scale::DIVISIONS as f64)).collect();
            plot.vlines = (1..scale::DIVISIONS).map(|i| col(a.value(i))).collect();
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
            if let Some(st) = layout::trend_stats(app) {
                if a.contains(st.mean, st.mean) {
                    plot.mean = Some(col(st.mean));
                }
                let sd = st.sdev();
                if sd.is_finite() && sd > 0.0 {
                    plot.sigma = [st.mean - sd, st.mean + sd].into_iter().filter(|&v| a.contains(v, v)).map(col).collect();
                }
            }
            // the counts up the side; a short trend keeps the ends
            let compact = ui.get_trend_compact();
            for i in (0..=scale::DIVISIONS).rev() {
                if compact && i != 0 && i != scale::DIVISIONS {
                    continue;
                }
                let c = top * i as f64 / scale::DIVISIONS as f64;
                let base = if i == scale::DIVISIONS {
                    10.0
                } else if i == 0 {
                    rows as f32
                } else {
                    row(c) as f32 + 4.0
                };
                ylabels.push(AxisLabel { text: format!("{c:.0}").into(), y: base });
            }
            // the values under the inner lines as the read-out writes them, the unit on the last
            let (factor, prefix) = match places {
                Some(p) => (p.factor, p.prefix),
                None => scale::axis_prefix(&a),
            };
            let symbol = app.meter.settings().function.unit().symbol();
            let texts = scale::axis_labels(&a, factor);
            for i in 1..scale::DIVISIONS {
                let text = &texts[i as usize];
                let text = if i == scale::DIVISIONS - 1 { format!("{text} {prefix}{symbol}") } else { text.clone() };
                tlabels.push(TimeLabel { text: text.into(), x: col(a.value(i)) as f32 });
            }
        }
    }
    if chart.hist_plot != plot {
        g.set_trend_image(plot.draw(&mut chart.bufs));
        chart.hist_plot = plot;
    }
    sync_rows(&b.ylabels, ylabels);
    sync_rows(&b.tlabels, tlabels);
}

/// The count scale's top: the smallest number of [`scale::DIVISIONS`] steps of 1-2-5 x 10^k that holds `peak`.
fn count_top(peak: u32) -> f64 {
    let divisions = f64::from(scale::DIVISIONS);
    let mut decade = 1.0;
    loop {
        for m in [1.0, 2.0, 5.0] {
            if m * decade * divisions >= f64::from(peak) {
                return m * decade * divisions;
            }
        }
        decade *= 10.0;
    }
}

/// What the range on show can read, in its function's units: its full scale, both signs for DC. `None` without a
/// reading, without a range table, or in dB.
fn range_extent(app: &App) -> Option<(f64, f64)> {
    let snap = app.meter.snapshot();
    let cfg = snap.config?;
    if !matches!(cfg.quantity, opendm858_dmm::core::math::Quantity::Measured) {
        return None;
    }
    let fs = opendm858_hal::dm858::range::full_scale(cfg.function.wire(), cfg.range as i8);
    if fs <= 0.0 {
        return None;
    }
    Some(if matches!(cfg.function, Function::Dcv | Function::Dci) { (-fs, fs) } else { (0.0, fs) })
}

/// A column's pixels: its readings at the rows `row` gives them.
fn col_px(c: &opendm858_dmm::core::columns::Column, row: impl Fn(f64) -> u32) -> ColPx {
    ColPx {
        data: c.n > 0,
        first: row(c.first),
        last: row(c.last),
        top: row(c.max),
        bottom: row(c.min),
        mean: c.mean().map_or(0, &row),
        ol: c.ol,
        gap: c.gap,
    }
}

/// The prefix factor, the prefix and the unit symbol a value axis's labels are written in: the read-out's prefix, so
/// the labels, the statistics and the digits read alike (dB and dBm as they are; the axis's own without a reading).
fn label_units(app: &App, axis: &scale::Axis) -> (f64, &'static str, &'static str) {
    let db = app.meter.calculation();
    let (factor, prefix) = match app.places() {
        _ if matches!(db, Calculation::Db | Calculation::Dbm) => (1.0, ""),
        Some(p) => (p.factor, p.prefix),
        None => scale::axis_prefix(axis),
    };
    let symbol = match db {
        Calculation::Db => "dB",
        Calculation::Dbm => "dBm",
        _ => app.meter.settings().function.unit().symbol(),
    };
    (factor, prefix, symbol)
}

/// The narrowest value axis: ten counts of the read-out, so noise below its resolution is not blown up to fill the
/// chart (a count: the range's full scale over 10 000 at Medium and Fast, 4.5 digits, over 100 000 at Slow).
pub(crate) fn trend_min_span(app: &App) -> f64 {
    if matches!(app.meter.calculation(), Calculation::Db | Calculation::Dbm) {
        return 0.01;
    }
    let s = app.meter.settings();
    let index = match app.last.as_ref().map(|r| r.range) {
        Some(Range::Index(i)) => i,
        _ => 0,
    };
    let fs = opendm858_hal::dm858::range::full_scale(s.function.wire(), index as i8);
    let counts = if s.rate == Rate::Slow { 100_000.0 } else { 10_000.0 };
    if fs > 0.0 { 10.0 * fs / counts } else { 0.0 }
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
            kind: match b.action {
                Action::MenuOpen(_) => 1,
                Action::BrightnessSlider => 2,
                _ => 0,
            },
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
    g.set_radius(t.radius as f32);
}
