// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! What is open over the screen or in the reading's place: the lists, the settings, a screen in the body, the
//! measurement popup, the update, the install question, the keyboard, the toast.

use super::{sync, sync_rows, Binding, List};
use crate::app::{Action, App, ListKind, Overlay, Screen};
use crate::ui::layout;
use crate::ui::{
    CurtainFact, HelpFigure, KeyData, MainWindow, Meter as UiMeter, NoteLine, PageLine, PointPop, PtBlock, SettingsPick,
};
use opendm858_dmm::Function;
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

impl Binding {
    /// What is open over the screen or in the reading's place: the lists, the menu, a screen in the body, the update
    /// browser and popup, the keyboard, the toast.
    pub(in crate::ui) fn push_over(&self, ui: &MainWindow, app: &App) {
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
                let on = l.picks.iter().position(|p| p.on).unwrap_or(0) as i32 * (l.pick_h + layout::LIST_GAP);
                List::Drop
                    .set_scroll(ui, (l.at.h / 2 - l.pick_h / 2 - on).clamp(-(l.content - l.at.h).max(0), 0) as f32);
            }
            let rgb = |c: u32| Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8);
            sync_rows(
                &self.set_picks,
                l.picks.iter().map(|p| {
                    let [c0, c1, c2, c3] = p.swatch.unwrap_or_default().map(rgb);
                    SettingsPick {
                        name: p.name.as_str().into(),
                        note: p.note.as_str().into(),
                        face: p.face.as_str().into(),
                        on: p.on,
                        swatch: p.swatch.is_some(),
                        c0,
                        c1,
                        c2,
                        c3,
                    }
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
        self.push_sensor_rows(ui, app, &mut tables);
        g.set_brightness(app.brightness as i32);
        self.push_curtain(ui, app, &mut tables);

        let shown = app.screen != Screen::Main;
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
                g.set_pop_wiring(crate::ui::wiring::scene(&v.wiring));
            }
            None => g.set_pop_shown(false),
        }
        self.push_point(ui, app);
        self.push_update(ui, app);
        g.set_fuses_shown(app.fuses_open());
        // the install question draws over any screen: the settings' (an update file's menu on the USB stick), or the
        // main one after a network upload
        let confirm = app.install_confirm();
        g.set_browse_confirm(confirm.unwrap_or("").into());
        tables.confirm =
            sync(&self.confirm, &if confirm.is_some() { layout::browse_confirm_items() } else { Vec::new() });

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
                g.set_kb_title(kb.title.as_str().into());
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
                        let unit =
                            kb.unit_word.clone().unwrap_or_else(|| units.get(kb.unit).map_or("", |u| u.0).into());
                        (format!("{sign}{number}"), unit)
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

    /// The popup of a newer release: its tab, its words, and its notes as lines - laid out when the release changes; a
    /// new one's start at the top. (The power menu, when it is open, is the only popup on the screen.)
    pub(super) fn push_update(&self, ui: &MainWindow, app: &App) {
        let g = ui.global::<UiMeter>();
        let words = app
            .update_words()
            .filter(|_| app.overlays().iter().any(|o| matches!(o, Overlay::UpdateFound)) && !app.power_menu_open());
        g.set_update_shown(words.is_some());
        let Some(w) = words else {
            self.keep_scroll(ui, List::Notes, String::new(), 0, 0);
            return;
        };
        g.set_update_tab(i32::from(app.ota.tab == crate::app::UpdateTab::Notes));
        g.set_update_title(w.title.as_str().into());
        g.set_update_kind(w.kind.into());
        sync_rows(
            &self.update_facts,
            w.facts.iter().map(|(name, value)| CurtainFact {
                name: (*name).into(),
                value: value.as_str().into(),
                warn: false,
            }),
        );
        g.set_update_note(w.note.as_str().into());
        g.set_update_busy(w.downloading);
        if *self.notes_of.borrow() != w.tag {
            *self.notes_of.borrow_mut() = w.tag.clone();
            let notes = if w.notes.trim().is_empty() { "No notes came with this release." } else { w.notes.as_str() };
            let (lines, height) = layout::note_layout(&crate::app::note_blocks(notes), layout::UPDATE_NOTES.w);
            g.set_update_notes_height(height as f32);
            sync_rows(
                &self.notes,
                lines.into_iter().map(|l| NoteLine { text: l.text.into(), y: l.y as f32, kind: l.kind }),
            );
        }
        let content = g.get_update_notes_height() as i32;
        self.keep_scroll(ui, List::Notes, w.tag, content, layout::UPDATE_NOTES.h);
    }
}

impl Binding {
    /// A user's sensor's point popup: its fields, and its Help - the wiring, or on DC current the amps Help with the
    /// sensor in its drawings (pictures, made again only for another sensor or theme).
    fn push_point(&self, ui: &MainWindow, app: &App) {
        let g = ui.global::<UiMeter>();
        let Some(v) = app.us_pop_view().filter(|_| !app.power_menu_open()) else {
            g.set_pt_shown(false);
            return;
        };
        g.set_pt_shown(true);
        g.set_pt(PointPop {
            help: v.help,
            title: v.title.into(),
            sub: v.sub.into(),
            measured: v.measured,
            running: v.running,
            how_note: v.how_note.into(),
            in_name: v.in_name.into(),
            in_note: v.in_note.into(),
            in_warn: v.in_warn,
            in_value: v.in_value.into(),
            in_box: v.in_box,
            progress: v.progress,
            out_note: v.out_note.into(),
            out_value: v.out_value.into(),
            can_delete: v.can_delete,
            armed: v.armed,
            ok: v.ok,
        });
        if !v.help {
            return;
        }
        let strings = |l: &[String]| ModelRc::new(VecModel::from(l.iter().map(SharedString::from).collect::<Vec<_>>()));
        g.set_pt_fields(strings(&v.fields));
        g.set_pt_amps(v.amps.is_some());
        if let Some(w) = &v.wiring {
            g.set_pt_steps(strings(&w.steps));
            g.set_pt_wiring(crate::ui::wiring::scene(w));
        }
        let Some(h) = v.amps else { return };
        let key = Some((v.name.clone(), app.theme));
        if *self.pt_pics_of.borrow() != key {
            *self.pt_pics_of.borrow_mut() = key;
            let figures: Vec<HelpFigure> = crate::ui::circuit::figures(h.figures.topic, &h.figures.load)
                .into_iter()
                .filter_map(|scene| {
                    let (w, hh) = (scene.width, scene.height);
                    crate::ui::circuit::picture(&self.aside, scene, &app.theme)
                        .map_err(|e| log::warn!("{e}"))
                        .ok()
                        .map(|image| HelpFigure { x: 0.0, y: 0.0, w, h: hh, image })
                })
                .collect();
            g.set_pt_figures(ModelRc::new(VecModel::from(figures)));
        }
        let caps: Vec<String> = h.figures.caps.iter().flat_map(|(t, n)| [t.clone(), n.clone()]).collect();
        g.set_pt_caps(strings(&caps));
        g.set_pt_idea(h.figures.idea.as_str().into());
        let block = |kind: i32, text: &str, value: &str, note: &str| PtBlock {
            kind,
            text: text.into(),
            value: value.into(),
            note: note.into(),
        };
        let mut blocks = vec![block(3, &h.warn, "", ""), block(0, "Step by step", "", "")];
        blocks.extend(h.steps.iter().enumerate().map(|(i, s)| block(2, s, &(i + 1).to_string(), "")));
        if !h.sensor_loop.is_empty() {
            blocks.push(block(0, "A 4\u{2013}20 mA sensor", "", ""));
            blocks.extend(h.sensor_loop.iter().map(|t| block(1, t, "", "")));
        }
        blocks.push(block(0, "Limits and the fuse", "", ""));
        blocks.extend(h.limits.iter().map(|(n, v, note)| block(4, n, v, note)));
        blocks.push(block(0, "The meter\u{2019}s own drop", "", ""));
        blocks.push(block(1, &h.drop, "", ""));
        blocks.extend(h.drops.iter().map(|(n, v)| block(4, n, v, "")));
        if let Some(w) = &h.without {
            blocks.push(block(0, "Without opening the circuit", "", ""));
            blocks.push(block(1, w, "", ""));
        }
        blocks.push(block(0, "The fields", "", ""));
        blocks.extend(v.fields.iter().map(|t| block(1, t, "", "")));
        g.set_pt_blocks(ModelRc::new(VecModel::from(blocks)));
    }
}

/// The title and the text of a screen in the body; its buttons are `layout::body`.
pub(super) fn page_text(app: &App) -> (String, Vec<PageLine>) {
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
        Screen::Main => (String::new(), Vec::new()),
    }
}

/// Makes `model` show `lines`, touching it only if they differ.
pub(super) fn sync_lines(model: &VecModel<PageLine>, lines: Vec<PageLine>) {
    let same = model.row_count() == lines.len()
        && lines.iter().enumerate().all(|(i, l)| model.row_data(i).as_ref() == Some(l));
    if !same {
        model.set_vec(lines);
    }
}
