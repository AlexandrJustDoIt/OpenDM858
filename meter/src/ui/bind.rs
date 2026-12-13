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
use super::plot::Plot;
use super::{ButtonData, MainWindow, Meter as UiMeter, PageLine, Reading, Theme as UiTheme};
use crate::app::{fmt_duration, full_scale_label, Action, App, ChartView, Histogram, ListKind, MenuPage, Overlay, Screen};
use crate::keyboard::KbTarget;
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
    /// what the trend's image shows now, and the preview of the other view
    plot: RefCell<Plot>,
    preview: RefCell<Plot>,
    /// the game's sprites
    game_sprites: Rc<VecModel<super::GameSprite>>,
    /// the gamma screen's nine slider values
    gamma_points: Rc<VecModel<i32>>,
    /// where they stand with the curve straight (the calibration alone): the tracks' marks
    gamma_defaults: Rc<VecModel<i32>>,
    /// FULL SCALE's cells
    blocks_cells: Rc<VecModel<super::GameSprite>>,
    /// the value's image when it is stretched: the reading and colour it shows
    value_image: RefCell<Option<(String, [u8; 3], i32, i32)>>,
}

impl Binding {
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
            plot: RefCell::new(Plot::default()),
            preview: RefCell::new(Plot::default()),
            value_image: RefCell::new(None),
            game_sprites: Rc::new(VecModel::default()),
            gamma_points: Rc::new(VecModel::default()),
            gamma_defaults: Rc::new(VecModel::default()),
            blocks_cells: Rc::new(VecModel::default()),
        };
        ui.global::<UiMeter>().set_game_sprites(ModelRc::from(b.game_sprites.clone()));
        ui.global::<UiMeter>().set_gamma_points(ModelRc::from(b.gamma_points.clone()));
        ui.global::<UiMeter>().set_gamma_defaults(ModelRc::from(b.gamma_defaults.clone()));
        ui.global::<UiMeter>().set_blocks_cells(ModelRc::from(b.blocks_cells.clone()));
        let g = ui.global::<UiMeter>();
        g.set_list_items(ModelRc::from(b.list.clone()));
        g.set_menu_rows(ModelRc::from(b.menu.clone()));
        g.set_page_items(ModelRc::from(b.page.clone()));
        g.set_page_lines(ModelRc::from(b.page_lines.clone()));
        g.set_browse_items(ModelRc::from(b.browse.clone()));
        g.set_browse_confirm_items(ModelRc::from(b.confirm.clone()));
        g.set_kb_keys(ModelRc::from(b.keys.clone()));
        b
    }

    /// Shows `app` in `ui`.
    pub(super) fn push(&self, ui: &MainWindow, app: &App) {
        set_theme(ui, &app.theme);
        let g = ui.global::<UiMeter>();
        let mut tables = self.tables.borrow_mut();
        let top = app.overlays().last();

        push_top_bar(ui, app, &mut tables);
        push_game(ui, app, &self.game_sprites, &self.blocks_cells);
        // the 2ND first: it changes the room the trend has
        g.set_second_on(app.screen == Screen::Main && app.second.is_some());
        if let Some(s) = app.second.as_ref() {
            let (value, unit) = app.second_parts();
            let color = if value == "OL" { app.theme.danger } else { app.theme.value };
            let range = app.second_range_label();
            g.set_second(reading(s.meter.settings().function.name(), &range, value, unit, color));
        }
        push_main(ui, app, &self.plot, &self.preview, &self.value_image);
        g.set_function_index(
            layout::FN_ROW.iter().position(|&f| f == app.meter.settings().function).map_or(-1, |i| i as i32),
        );

        // the list on top; the menu under it
        match top {
            Some(Overlay::List(kind)) => {
                let items = layout::list_items(app, *kind);
                let x0 = items.iter().map(|b| b.rect.x).min().unwrap_or(0);
                let y0 = items.iter().map(|b| b.rect.y).min().unwrap_or(0);
                let x1 = items.iter().map(|b| b.rect.x + b.rect.w).max().unwrap_or(0);
                let y1 = items.iter().map(|b| b.rect.y + b.rect.h).max().unwrap_or(0);
                g.set_list_x(x0 as f32);
                g.set_list_y(y0 as f32);
                g.set_list_width((x1 - x0) as f32);
                g.set_list_height((y1 - y0) as f32);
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
            }
        }
        // the page on show of the menu, under a list or the keyboard opened from it
        let menu = app.menu_page();
        g.set_menu_shown(menu.is_some());
        if let Some(page) = menu {
            g.set_menu_title(page.title().into());
            g.set_menu_back(app.menu_depth() > 1);
            let rows = layout::menu_items(app);
            let d = layout::menu_dialog_rect_for(rows.len());
            g.set_menu_width(d.w as f32);
            tables.menu = sync(&self.menu, &rows);
        } else {
            tables.menu = sync(&self.menu, &[]);
        }
        g.set_brightness(app.brightness as i32);
        g.set_zoom(match app.zoom {
            crate::app::Zoom::None => 0,
            crate::app::Zoom::Trend => 1,
            crate::app::Zoom::Value => 2,
        });
        g.set_gamma_shown(app.gamma_screen);
        if app.gamma_screen {
            g.set_gamma_enabled(app.gamma.on);
            g.set_gamma_calibrated(app.gamma.cal.is_some());
            // row by row into the same model: a new model would make the sliders anew, and the one under the
            // finger would lose it
            let m = &self.gamma_points;
            for (i, &v) in app.gamma.shown().iter().enumerate() {
                if i < m.row_count() {
                    if m.row_data(i) != Some(v as i32) {
                        m.set_row_data(i, v as i32);
                    }
                } else {
                    m.push(v as i32);
                }
            }
            let d = &self.gamma_defaults;
            for (i, &v) in app.gamma.defaults().iter().enumerate() {
                if i < d.row_count() {
                    if d.row_data(i) != Some(v as i32) {
                        d.set_row_data(i, v as i32);
                    }
                } else {
                    d.push(v as i32);
                }
            }
            if g.get_gamma_pattern().size().width == 0 {
                g.set_gamma_pattern(gamma_pattern());
            }
        }

        let shown = !matches!(app.screen, Screen::Main | Screen::Browse);
        g.set_page_shown(shown);
        let (title, lines) = if shown { page_text(app) } else { (String::new(), Vec::new()) };
        g.set_page_title(title.into());
        sync_lines(&self.page_lines, lines);
        tables.page = sync(&self.page, &if shown { layout::body(app) } else { Vec::new() });

        let browse = app.screen == Screen::Browse;
        g.set_browse_shown(browse);
        g.set_browse_path(app.browse_dir.as_str().into());
        tables.browse = sync(&self.browse, &if browse { layout::browse_items(app) } else { Vec::new() });
        // the install question draws over any screen: the browser's, or the main one after a network upload
        let confirm = app.install_confirm();
        g.set_browse_confirm(confirm.unwrap_or("").into());
        tables.confirm = sync(&self.confirm, &if confirm.is_some() { layout::browse_confirm_items() } else { Vec::new() });

        match app.keyboard() {
            Some(kb) => {
                g.set_kb_shown(true);
                g.set_kb_target(match kb.target {
                    // the trend's ends are typed in the unit it shows
                    KbTarget::TrendMin | KbTarget::TrendMax => format!("{} ({})", kb.target.name(), app.main_parts().1).into(),
                    t => t.name().into(),
                });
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
                Function::Sensor => {
                    use opendm858_hal::dm858::sensor::SensorType;
                    let s = app.meter.settings();
                    let title = match s.sensor_type {
                        SensorType::Thermistor => format!(
                            "Sensor: NTC - {} (2-wire ohms)",
                            s.ntc.preset().map_or_else(|| format!("own: R25 and B below"), |p| p.part.to_string())
                        ),
                        SensorType::Diode => "Sensor: 1N4148 - diode function; calibrate at a known temperature".into(),
                        _ => "Sensor settings".into(),
                    };
                    (title, Vec::new())
                }
                other => (other.name().into(), vec![line("", "no settings for this function".into(), 0, 58)]),
            }
        }
        Screen::Math => {
            let (_, unit) = app.main_parts();
            let disp = if unit.is_empty() { 1.0 } else { 1.0 / layout::unit_mul(&unit) };
            let u = if unit.is_empty() { String::new() } else { format!(" {unit}") };
            let lines = match layout::trend_stats(app) {
                Some((lo, hi, avg, n)) => vec![
                    line("", format!("MAX {}{u}    MIN {}{u}", layout::fmt_num(hi * disp), layout::fmt_num(lo * disp)), 1, 64),
                    line(
                        "",
                        format!("AVG {}{u}    P-P {}{u}    n {n}", layout::fmt_num(avg * disp), layout::fmt_num((hi - lo) * disp)),
                        2,
                        94,
                    ),
                ],
                None => vec![line("", "no statistics yet".into(), 0, 70)],
            };
            ("Math".into(), lines)
        }
        Screen::Trigger => ("Trigger".into(), Vec::new()),
        Screen::Second => {
            let note = if !app.front.is_sim() {
                "the HY3131 front end measures one function at a time: no 2ND function here yet".to_string()
            } else {
                format!("the functions on the input jack of {}", app.meter.settings().function.name())
            };
            ("2ND Measurement".into(), vec![line("", note, 0, 50)])
        }
        Screen::About => {
            let rows = layout::about_rows(app).into_iter().enumerate();
            ("About".into(), rows.map(|(i, (k, v))| line(&k, v, 3, 68 + 38 * i as i32)).collect())
        }
        Screen::Save => {
            let (start, end) = app.chart_window(app.chart_points.get());
            let mut lines = vec![
                line("", format!("Folder: {}", crate::app::save_dir().display()), 4, 64),
                line("", format!("History: {} samples over {}", app.trend.len(), fmt_duration(app.window_seconds((0, app.trend.len())))), 4, 96),
                line("", format!("Chart window: {} samples over {}", end - start, fmt_duration(app.window_seconds((start, end)))), 4, 124),
            ];
            if let Some(p) = &app.last_save {
                lines.push(line("", format!("Last saved: {p}"), 0, 160));
            }
            ("Save".into(), lines)
        }
        Screen::Help => {
            let text = [
                "Keys: DCV ... FREQ the functions, SHIFT for the blue ones (4WR, DIODE, SENSOR, PERIOD, PRESET)",
                "RUN/HOLD freezes the reading, SINGLE takes one; AUTO the auto range, UP/DOWN a range step",
                "MATH, TRIG, MEAS (settings of the function), UTILITY (the menu), SAVE (CSV, screenshot), BACK",
                "The chart: drag = scroll back, -/+ = zoom, LIVE = newest; double tap chart or value = full screen",
                "The small chart in the left column is the other view (trend / histogram): tap to swap",
                "Clear on the chart (twice) clears the history; the chip left of the chart: interval / bins",
                "Continuity: the THR list on the range button; Beep hold (MEAS) for quick touches",
                "Remote: a SCPI client (VXI-11, port 5025) shows REMOTE; tap it or BACK for local",
                "Web page: http://<meter address>/  -  SCPI command list there under SCPI commands",
            ];
            ("Help".into(), text.iter().enumerate().map(|(i, t)| line("", t.to_string(), 4, 60 + 34 * i as i32)).collect())
        }
        Screen::Main | Screen::Browse => (String::new(), Vec::new()),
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
    g.set_remote_mode(match app.remote {
        crate::app::RemoteMode::Local => 0,
        crate::app::RemoteMode::Remote => 1,
        crate::app::RemoteMode::Lockout => 2,
    });
    g.set_remote_text(app.remote_text.as_deref().unwrap_or("").into());
    g.set_bargraph_shown(app.bargraph);
    g.set_holding(app.meter.is_holding());
    let range_label = match s.function {
        Function::Cont => format!("THR {:.0}\u{3a9}", app.cont_threshold),
        Function::Diode => "2.1 V".to_string(),
        Function::Sensor => app.sensor_label(),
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
fn push_main(ui: &MainWindow, app: &App, last_plot: &RefCell<Plot>, last_preview: &RefCell<Plot>, last_value: &RefCell<Option<(String, [u8; 3], i32, i32)>>) {
    let g = ui.global::<UiMeter>();
    let s = app.meter.settings();
    let t = &app.theme;
    let (value, unit) = app.main_parts();
    let range = app.range_label();
    let limit_fail = app.limit_on && matches!(app.limit_pass, Some(false));
    let limit_pass = app.limit_on && matches!(app.limit_pass, Some(true));
    let color = if value == "OL" || limit_fail { t.danger } else if limit_pass { t.accent } else { t.value };
    g.set_main(reading(s.function.name(), &range, value, unit.clone(), color));
    let pct = app.value_fill.map_or(app.value_font.fill() as u16, |p| p as u16);
    g.set_value_fill(pct.min(100) as f32 / 100.0);
    g.set_value_stretch(pct.max(100) as f32 / 100.0);
    // the value as an image: stretched (the bundled face, rasterized here), or in a face of value-faces.bin (always,
    // at fixed width); made again only when the reading, its colour, the face, the size or the stretch changes
    let (v, _) = app.main_parts();
    let atlas = super::faces::get(&app.value_face).filter(|f| f.has_all(&v));
    let (px, stretch, box_w) = (ui.get_value_font_px(), ui.get_value_stretch_used(), ui.get_value_box_w());
    let image_on = atlas.is_some() || (pct > 100 && stretch > 1.0 && app.value_face == crate::app::DEFAULT_VALUE_FACE);
    g.set_value_image_on(image_on);
    if image_on {
        let rgb = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
        let key = (format!("{}|{v}", app.value_face), rgb, px.round() as i32, (stretch * 1000.0).round() as i32 + 7 * box_w.round() as i32);
        let mut cache = last_value.borrow_mut();
        if cache.as_ref() != Some(&key) {
            let made = match atlas {
                Some(f) => f.render(&v, rgb, px, stretch, box_w),
                None => super::stretch::value_image(&v, rgb, px, stretch),
            };
            if let Some((img, w, h)) = made {
                g.set_value_image(img);
                g.set_value_image_w(w);
                g.set_value_image_h(h);
            }
            *cache = Some(key);
        }
    }
    // Slint knows only the TrueType faces: one of value-faces.bin is drawn as an image, and Slint measures with the
    // bundled face meanwhile (asked for a family it does not have, it finds no fallback on the meter and panics)
    g.set_value_face(if atlas.is_some() || super::faces::get(&app.value_face).is_some() {
        crate::app::DEFAULT_VALUE_FACE
    } else {
        app.value_face.as_str()
    }
    .into());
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
    push_bar(ui, app, &range);
    push_trend(ui, app, &unit, last_plot, last_preview);
}

/// One read-out's texts: the range splits into two lines in the left column.
fn reading(function: &str, range: &str, value: String, unit: String, color: u32) -> Reading {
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
        // seven segments show the overload as 0L (the face draws a letter O as a small o)
        value: if overload { "0L".into() } else { value.into() },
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
fn push_bar(ui: &MainWindow, app: &App, range: &str) {
    const SEGS: i32 = 50;
    let g = ui.global::<UiMeter>();
    let func = app.meter.settings().function;
    let bipolar = matches!(func, Function::Dcv | Function::Dci);
    let fs_base = layout::parse_range_full_scale(range, func);
    // the bar graph follows every reading; the digits above it average
    let last = app.live.as_ref().filter(|l| Some(l.function) == app.last.as_ref().map(|r| r.function)).or(app.last.as_ref());
    let overload = last.is_some_and(|l| l.overload);
    let frac = last.and_then(|l| {
        let fs = fs_base.unwrap_or_else(|| l.value.abs().max(1.0));
        layout::bar_fraction(l.value, fs, l.overload, bipolar)
    });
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
    g.set_bar_overload(overload);
    g.set_bar_from(from);
    g.set_bar_to(to);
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

/// The trend: the samples the grid has room for, one a pixel, as a trace scaled to their range (padded 8 %); the
/// scale and statistics in the reading's display units (`unit`); the REL reference. The grid's image is drawn again
/// only when what it shows changed (`last_plot`).
/// The preview of the other view in the left column, in pixels (ui/readout.slint).
const PREVIEW_W: usize = 200;
const PREVIEW_H: u32 = 82;

fn push_trend(ui: &MainWindow, app: &App, unit: &str, last_plot: &RefCell<Plot>, last_preview: &RefCell<Plot>) {
    let g = ui.global::<UiMeter>();
    // read after the layout's inputs are set: the height follows the value size and the 2ND
    let points = ui.get_trend_points().max(2) as usize;
    let rows = ui.get_trend_rows().max(2) as u32;
    let theme = ui.global::<UiTheme>();
    let rgb = |c: Color| [c.red(), c.green(), c.blue()];
    let colors = (rgb(theme.get_grid()), rgb(theme.get_plot()));
    app.chart_points.set(points);
    let win = app.chart_window(points);
    let hist = app.chart.view == ChartView::Histogram;
    g.set_chart_histogram(hist);
    g.set_trend_live(app.chart_live());
    g.set_trend_yman(app.trend_scale_active().is_some());
    g.set_clear_armed(app.chart_clear_armed());
    g.set_bins_label(format!("{} bins", app.chart.bins).into());
    g.set_trend_interval(app.trend_interval_label().into());
    let disp = 1.0 / layout::unit_mul(unit);
    let u = if unit.is_empty() { String::new() } else { format!(" {unit}") };
    let n = win.1 - win.0;
    // what the window covers: its time, its samples, and how far back it is
    let mut caption = format!("{}  |  {} pts", fmt_duration(app.window_seconds(win)), n);
    if !app.chart_live() {
        caption.push_str(&format!("  |  {} ago", fmt_duration(app.window_age(win))));
    }

    let plot = if hist {
        g.set_stat_cap1("MEAN".into());
        g.set_stat_cap2("SDEV".into());
        g.set_stat_cap3("N".into());
        let (plot, h) = hist_plot(app, win, points, rows, app.chart.bins, colors);
        match h {
            Some(h) => {
                g.set_trend_note("".into());
                g.set_trend_max(layout::fmt_num(h.mean * disp).into());
                g.set_trend_min(layout::fmt_num(h.sdev * disp).into());
                g.set_trend_rel(h.n.to_string().into());
                g.set_trend_rel_on(true);
                let top = h.counts.iter().copied().max().unwrap_or(0);
                g.set_trend_hi(top.to_string().into());
                g.set_trend_mid("".into());
                g.set_trend_lo("0".into());
                caption = format!("{} ... {}{u}  |  {caption}", layout::fmt_num(h.lo * disp), layout::fmt_num(h.hi * disp));
            }
            None => g.set_trend_note(if n == 0 { "no data yet" } else { "OL / no data" }.into()),
        }
        plot
    } else {
        g.set_stat_cap1("MAX".into());
        g.set_stat_cap2("MIN".into());
        g.set_stat_cap3("REL".into());
        let (plot, scale) = trace_plot(app, win, points, rows, colors);
        match scale {
            Some((lo, hi, min, max, step, steps)) => {
                g.set_trend_note("".into());
                g.set_trend_max(layout::fmt_num(max * disp).into());
                g.set_trend_min(layout::fmt_num(min * disp).into());
                // the reference while REL is on: switched off, the meter keeps it (for the next REL) but it is no
                // longer what the reading is taken against
                let rel = app.meter.reference().filter(|_| app.meter.calculation() == Calculation::Rel);
                g.set_trend_rel(rel.map_or_else(|| "---".to_string(), |r| layout::fmt_num(r * disp)).into());
                g.set_trend_rel_on(rel.is_some());
                // the round scale's ends and the grid line nearest the middle, with the digits its step needs
                let step = step * disp;
                let k = steps / 2; // from the top
                g.set_trend_hi(fmt_tick(hi * disp, step).into());
                g.set_trend_mid(fmt_tick(hi * disp - k as f64 * step, step).into());
                g.set_trend_mid_at(k as f32 / steps as f32);
                let ticks: Vec<SharedString> = (0..=steps).map(|i| fmt_tick(hi * disp - i as f64 * step, step).into()).collect();
                if g.get_trend_ticks().iter().ne(ticks.iter().cloned()) {
                    g.set_trend_ticks(ModelRc::new(VecModel::from(ticks)));
                }
                g.set_trend_lo(fmt_tick(lo * disp, step).into());
            }
            None => g.set_trend_note(if n == 0 { "no trend data" } else { "OL / no data" }.into()),
        }
        plot
    };
    g.set_trend_caption(if n == 0 { SharedString::new() } else { caption.into() });
    if *last_plot.borrow() != plot {
        g.set_trend_image(plot.draw());
        *last_plot.borrow_mut() = plot;
    }

    // the other view of the same window, small, in the left column: a tap swaps the two
    g.set_preview_caption(if hist { "TREND" } else { "HISTOGRAM" }.into());
    let preview = if hist {
        trace_plot(app, win, PREVIEW_W, PREVIEW_H, colors).0
    } else {
        hist_plot(app, win, PREVIEW_W, PREVIEW_H, app.chart.bins.min(32), colors).0
    };
    if *last_preview.borrow() != preview {
        g.set_preview_image(preview.draw());
        *last_preview.borrow_mut() = preview;
    }
}

/// A scale label: as many decimals as the step needs (`step` in the same unit as `v`).
pub(super) fn fmt_tick(v: f64, step: f64) -> String {
    let dec = (-step.abs().max(1e-15).log10() - 1e-9).ceil().max(0.0) as usize;
    let s = format!("{:.*}", dec, v);
    // no "-0.00"
    if s.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { s.trim_start_matches('-').to_string() } else { s }
}

/// The trace of the window `win` in a grid `w` x `h`: one sample a column while they fit, else the span of the
/// samples each column covers (so no peak gets lost). Returns the plot and its scale (low, high) with the samples'
/// own lowest and highest, `None` without a finite sample.
fn trace_plot(app: &App, win: (usize, usize), w: usize, h: u32, (grid, trace): ([u8; 3], [u8; 3])) -> (Plot, Option<(f64, f64, f64, f64, f64, u32)>) {
    let mut plot = Plot { w: w as u32, h, grid, trace, ..Default::default() };
    let slice = &app.trend[win.0..win.1];
    let (min, max) = slice
        .iter()
        .filter(|v| v.is_finite())
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    if !min.is_finite() {
        return (plot, None);
    }
    // the user's scale for this function, or a round one around the samples
    let (lo64, hi64, step64, steps) = match app.trend_scale_active() {
        Some((lo, hi)) => crate::app::manual_scale(lo, hi),
        None => crate::app::nice_scale(min as f64, max as f64),
    };
    plot.hlines = steps;
    let (lo, hi) = (lo64 as f32, hi64 as f32);
    let rows = h as i32;
    let row = |v: f32| (((hi - v) / (hi - lo) * (rows - 1) as f32).round() as i32).clamp(0, rows - 1) as u32;
    plot.rows = trace_columns(&app.trend, app.trend_base, win, w).into_iter().map(|c| c.map(|(a, b)| (row(b), row(a)))).collect();
    // the scale as computed (not through f32: its labels would carry the float's dust)
    (plot, Some((lo64, hi64, min as f64, max as f64, step64, steps)))
}

/// The samples of the window `win` of `trend` (whose first sample is number `base`) in `w` pixel columns: the
/// lowest and highest value each column shows, `None` where it shows nothing.
///
/// The columns hang on the samples' numbers, not on the window's start. A new sample (or a scroll) then moves the
/// picture by whole columns and leaves its shape alone; counted from the window's start, every new sample shifted
/// each column's share of the samples (or, zoomed in, each sample's place between two columns) a little, and the
/// trace shimmered.
fn trace_columns(trend: &[f32], base: u64, (start, end): (usize, usize), w: usize) -> Vec<Option<(f32, f32)>> {
    let n = end.saturating_sub(start);
    if n == 0 || w == 0 {
        return vec![None; w];
    }
    let last = base as f64 + (end - 1) as f64;
    let at = |j: f64| -> Option<f32> {
        let i = j - base as f64;
        (i >= 0.0 && i < end as f64).then(|| trend[i as usize]).filter(|v| v.is_finite())
    };
    if n > w {
        // more samples than columns: column b covers the samples ceil(b k) .. ceil((b + 1) k), k samples a column
        let k = n as f64 / w as f64;
        let newest = (last / k).floor();
        (0..w)
            .map(|c| {
                let b = newest - (w - 1 - c) as f64;
                let (from, to) = ((b * k).ceil().max(base as f64), ((b + 1.0) * k).ceil().min(last + 1.0));
                let mut j = from;
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                while j < to {
                    if let Some(v) = at(j) {
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                    j += 1.0;
                }
                lo.is_finite().then_some((lo, hi))
            })
            .collect()
    } else if n == 1 {
        let v = at(last);
        (0..w).map(|_| v.map(|v| (v, v))).collect()
    } else {
        // fewer samples than columns: sample j stands at column round(j p) less the scroll, a straight line from each
        // sample to the next; the scroll is whole columns, so the lines between the samples keep their pixels
        let p = (w - 1) as f64 / (n - 1) as f64;
        let x = |j: f64| (j * p).round();
        let off = x(last) - (w - 1) as f64;
        (0..w)
            .map(|c| {
                let cx = c as f64 + off;
                // the sample at or left of this column, and the next
                let mut j = (cx / p).floor();
                while x(j) > cx {
                    j -= 1.0;
                }
                while x(j + 1.0) <= cx && j + 1.0 <= last {
                    j += 1.0;
                }
                let (a, b) = (at(j)?, at((j + 1.0).min(last)));
                let v = match b {
                    Some(b) if x(j + 1.0) > x(j) && j < last => a + (b - a) * ((cx - x(j)) / (x(j + 1.0) - x(j))) as f32,
                    _ => a,
                };
                Some((v, v))
            })
            .collect()
    }
}

/// The histogram of the window `win` in a grid `w` x `h`, `bins` bars, the mean marked.
fn hist_plot(app: &App, win: (usize, usize), w: usize, h: u32, bins: u32, (grid, trace): ([u8; 3], [u8; 3])) -> (Plot, Option<Histogram>) {
    let mut plot = Plot { w: w as u32, h, grid, trace, ..Default::default() };
    let Some(hist) = app.histogram(win, bins) else { return (plot, None) };
    let top = hist.counts.iter().copied().max().unwrap_or(1).max(1) as f64;
    // the tallest bar keeps a little room above it
    plot.bars = hist.counts.iter().map(|&c| ((c as f64 / top) * (h as f64 - 4.0)).round() as u32).collect();
    let m = (hist.mean - hist.lo) / (hist.hi - hist.lo) * w as f64;
    plot.marker = (m.is_finite() && m >= 0.0).then(|| (m as u32).min(w as u32 - 1));
    (plot, Some(hist))
}

/// Makes `model` show `buttons`, touching only the rows that changed; returns their actions.
fn sync(model: &VecModel<ButtonData>, buttons: &[Button]) -> Vec<Action> {
    for (i, b) in buttons.iter().enumerate() {
        let row = ButtonData {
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
        };
        if i < model.row_count() {
            if model.row_data(i).as_ref() != Some(&row) {
                model.set_row_data(i, row);
            }
        } else {
            model.push(row);
        }
    }
    while model.row_count() > buttons.len() {
        model.remove(model.row_count() - 1);
    }
    buttons.iter().map(|b| b.action).collect()
}

/// The gamma screen's test pattern as an image (made once, when the screen first opens).
fn gamma_pattern() -> slint::Image {
    use crate::app::gamma;
    let px = gamma::pattern();
    let mut buf = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(gamma::PATTERN_W as u32, gamma::PATTERN_H as u32);
    for (d, &s) in buf.make_mut_slice().iter_mut().zip(&px) {
        *d = slint::Rgb8Pixel::new((s >> 16) as u8, (s >> 8) as u8, s as u8);
    }
    slint::Image::from_rgb8(buf)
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

fn rgb_color(c: u32) -> Color {
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// PROBE RUSH into the Meter global: its sprites, the probe, the HUD, the message, OL.
fn push_game(ui: &MainWindow, app: &App, sprites: &VecModel<super::GameSprite>, cells: &VecModel<super::GameSprite>) {
    let g = ui.global::<UiMeter>();
    g.set_game_on(app.in_game());
    g.set_game_sound(app.game_sound);
    if sprites.row_count() > 0 && app.game.is_none() {
        sprites.set_vec(Vec::new());
    }
    if cells.row_count() > 0 && app.blocks.is_none() {
        cells.set_vec(Vec::new());
    }
    if let Some(b) = app.blocks.as_ref() {
        g.set_game_kind(2);
        push_blocks(&g, app, b, cells);
        return;
    }
    let Some(game) = app.game.as_ref() else {
        g.set_game_kind(0);
        g.set_pick_best_rush(app.game_best.to_string().into());
        g.set_pick_best_blocks(app.blocks_best.to_string().into());
        return;
    };
    g.set_game_kind(1);
    let half = crate::app::ITEM / 2.0;
    let mut v: Vec<super::GameSprite> = game
        .items
        .iter()
        .map(|it| super::GameSprite {
            x: it.x - half,
            y: it.y - half,
            w: crate::app::ITEM,
            h: crate::app::ITEM,
            text: it.sym.label().into(),
            color: rgb_color(it.sym.color()),
            kind: match it.sym {
                crate::app::Sym::Spike => 1,
                crate::app::Sym::Cal => 3,
                _ => 0,
            },
        })
        .collect();
    v.extend(game.parts.iter().map(|p| {
        let s = (3.0 + p.life * 8.0).round();
        super::GameSprite { x: p.x - s / 2.0, y: p.y - s / 2.0, w: s, h: s, text: SharedString::new(), color: rgb_color(p.color), kind: 2 }
    }));
    sprites.set_vec(v);
    g.set_game_player_x(game.player_x);
    g.set_game_score(format!("{:06}", game.score).into());
    g.set_game_best(game.best.max(app.game_best).to_string().into());
    g.set_game_target(game.target.label().into());
    g.set_game_target_color(rgb_color(game.target.color()));
    g.set_game_target_name(game.target.function_name().into());
    g.set_game_range(game.range_name().into());
    g.set_game_fuses(game.fuses as i32);
    g.set_game_mult(if game.combo > 0 { format!("COMBO x{}", game.multiplier()) } else { String::new() }.into());
    g.set_game_progress(game.range_progress());
    match &game.msg {
        Some(m) => {
            g.set_game_msg(m.text.as_str().into());
            g.set_game_msg_color(rgb_color(m.color));
        }
        None => g.set_game_msg(SharedString::new()),
    }
    g.set_game_flash(game.t < game.flash_until);
    g.set_game_over(game.over);
    g.set_game_sound(game.sound);
}

/// FULL SCALE into the Meter global: the register's cells, the falling piece and where it lands, the next one, the
/// sparks; the HUD and the message in the shared game properties.
fn push_blocks(g: &UiMeter<'_>, app: &App, b: &crate::app::Blocks, cells: &VecModel<super::GameSprite>) {
    use crate::app::blocks_geo::{cells as shape, color, CELL, WELL_X, WELL_Y};
    let sprite = |x: f32, y: f32, w: f32, kind: i32, c: u32| super::GameSprite {
        x,
        y,
        w,
        h: w,
        text: SharedString::new(),
        color: rgb_color(c),
        kind,
    };
    let at = |c: i32, r: i32| (WELL_X + c as f32 * CELL + 1.0, WELL_Y + r as f32 * CELL + 1.0);
    let mut v = Vec::with_capacity(240);
    for (r, row) in b.grid.iter().enumerate() {
        let glowing = b.clearing.contains(&r);
        for (c, &k) in row.iter().enumerate() {
            if k != 0 {
                let (x, y) = at(c as i32, r as i32);
                v.push(sprite(x, y, CELL - 2.0, if glowing { 3 } else { 0 }, color(k - 1)));
            }
        }
    }
    if !b.over && b.clearing.is_empty() {
        let ghost = b.ghost();
        if ghost.y != b.piece.y {
            for (c, r) in ghost.cells().filter(|&(_, r)| r >= 0) {
                let (x, y) = at(c, r);
                v.push(sprite(x, y, CELL - 2.0, 2, color(ghost.kind)));
            }
        }
        for (c, r) in b.piece.cells().filter(|&(_, r)| r >= 0) {
            let (x, y) = at(c, r);
            v.push(sprite(x, y, CELL - 2.0, 1, color(b.piece.kind)));
        }
    }
    // the next piece, centred in its box (672, 104, 150 x 110)
    let next = shape(b.next, 0);
    let (minx, maxx) = next.iter().fold((9, -9), |(a, z), p| (a.min(p.0), z.max(p.0)));
    let (miny, maxy) = next.iter().fold((9, -9), |(a, z), p| (a.min(p.1), z.max(p.1)));
    let s = 24.0;
    let ox = 672.0 + (150.0 - (maxx - minx + 1) as f32 * s) / 2.0;
    let oy = 104.0 + (110.0 - (maxy - miny + 1) as f32 * s) / 2.0;
    for (c, r) in next {
        v.push(sprite(ox + (c - minx) as f32 * s + 1.0, oy + (r - miny) as f32 * s + 1.0, s - 2.0, 4, color(b.next)));
    }
    for p in &b.sparks {
        let w = (3.0 + p.life * 8.0).round();
        v.push(sprite(p.x - w / 2.0, p.y - w / 2.0, w, 5, p.color));
    }
    cells.set_vec(v);
    g.set_game_score(format!("{:06}", b.score).into());
    g.set_game_best(b.best.max(app.blocks_best).to_string().into());
    g.set_blocks_rows(b.rows.to_string().into());
    g.set_game_range(b.range_name().into());
    g.set_game_progress(b.range_progress());
    match &b.msg {
        Some(m) => {
            g.set_game_msg(m.text.as_str().into());
            g.set_game_msg_color(rgb_color(m.color));
        }
        None => g.set_game_msg(SharedString::new()),
    }
    g.set_game_flash(b.t < b.flash_until);
    g.set_game_over(b.over);
}

#[cfg(test)]
mod scale_tests {
    use super::{fmt_tick, trace_columns};

    /// A new sample moves the chart by whole columns and keeps its shape, at every zoom.
    #[test]
    fn a_new_sample_shifts_the_trace_without_reshaping_it() {
        let trend: Vec<f32> = (0..3000u32).map(|i| ((i * 7919) % 1000) as f32 / 10.0).collect();
        let w = 100;
        for n in [37usize, 64, 99, 100, 101, 150, 250, 777, 2000] {
            for end in [2200usize, 2201, 2350] {
                let a = trace_columns(&trend, 5, (end - n, end), w);
                let b = trace_columns(&trend, 5, (end + 1 - n, end + 1), w);
                // the old picture is the new one, some whole columns further left (the newest column grows)
                let fits = |s: usize| (1..w - 1 - s).all(|c| a[c + s] == b[c]);
                assert!((0..=w / 2).any(fits), "n {n}, end {end}: the trace changed shape");
            }
        }
    }

    #[test]
    fn the_columns_hold_every_peak_and_the_newest_sample() {
        let mut trend = vec![1.0f32; 1000];
        trend[500] = 9.0;
        let cols = trace_columns(&trend, 0, (200, 1000), 80);
        assert_eq!(cols.iter().filter(|c| **c == Some((1.0, 9.0))).count(), 1);
        let zoomed = trace_columns(&trend, 0, (980, 1000), 80);
        assert_eq!(zoomed[79], Some((1.0, 1.0)));
        assert!(zoomed.iter().all(Option::is_some));
    }
    use crate::app::{manual_scale, nice_scale};

    #[test]
    fn the_trend_scale_is_round() {
        // a trace around 125.45 with some noise: steps of 0.01 .. 0.05, ends on multiples of it
        let (lo, hi, step, n) = nice_scale(125.431, 125.472);
        assert!([0.01, 0.02, 0.05].iter().any(|s| (step - s).abs() < 1e-12), "{step}");
        assert!(lo <= 125.431 && hi >= 125.472, "{lo} {hi}");
        assert!(((lo / step).round() * step - lo).abs() < 1e-9);
        assert!((hi - lo - n as f64 * step).abs() < 1e-9);
        assert_eq!(fmt_tick(hi, step).split('.').nth(1).map_or(0, str::len), 2);
        // a big span (with its margin it just passes 100: four steps of 50)
        let (lo, hi, step, n) = nice_scale(-3.7, 96.2);
        assert_eq!((lo, hi, step, n), (-50.0, 150.0, 50.0, 4));
        let (lo, hi, step, n) = nice_scale(2.0, 93.0);
        assert_eq!((lo, hi, step, n), (-20.0, 100.0, 20.0, 6));
        // the trace that read -200 .. 200 on four steps of 100: six of 50
        let (lo, hi, step, n) = nice_scale(-111.3, 108.2);
        assert_eq!((lo, hi, step, n), (-150.0, 150.0, 50.0, 6));
        // a flat zero and a flat value stay round too
        let (lo, hi, step, _) = nice_scale(0.0, 0.0);
        assert!(lo < 0.0 && hi > 0.0 && step > 0.0);
        let (lo, hi, _, _) = nice_scale(5.0, 5.0);
        assert!(lo < 5.0 && hi > 5.0);
    }

    #[test]
    fn a_manual_scale_keeps_its_ends_and_finds_round_steps() {
        assert_eq!(manual_scale(0.0, 100.0), (0.0, 100.0, 20.0, 5)); // 25 is no 1-2-5 step, 20 is
        assert_eq!(manual_scale(90.0, 110.0), (90.0, 110.0, 5.0, 4));
        assert_eq!(manual_scale(0.0, 1.0).3, 5); // 0.2: round on five steps
        let (lo, hi, step, n) = manual_scale(0.0, 0.7);
        assert_eq!((lo, hi, n), (0.0, 0.7, 4));
        assert!((step - 0.175).abs() < 1e-12);
    }

    #[test]
    fn scale_labels_carry_the_steps_digits() {
        assert_eq!(fmt_tick(125.45, 0.05), "125.45");
        assert_eq!(fmt_tick(125.4, 0.1), "125.4");
        assert_eq!(fmt_tick(150.0, 50.0), "150");
        assert_eq!(fmt_tick(-0.0000001, 0.002), "0.000");
        assert_eq!(fmt_tick(0.0012, 0.0002), "0.0012");
    }
}
