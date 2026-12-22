// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The settings pages: their cards and rows, the file list's heads, the Limits tab's rows.

use super::{nav_content, nav_room, sync_rows, Binding, List, NAV_H, NAV_PITCH};
use crate::app::settings::{self, Kind};
use crate::app::{Action, App, ListKind, Overlay, Section, SettingsSection, Severity};
use crate::ui::actions::Tables;
use crate::ui::layout;
use crate::ui::{CalMark, MainWindow, Meter as UiMeter, SettingsCard, SettingsNav, SettingsRow, SettingsTitle};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

impl Binding {
    /// The Limits view's rows while it is on show and the settings are shut: the test and its limits as Settings >
    /// Measurement has them, without their lines, drawn by the settings' row components (the view places them) and
    /// their taps found in the same tables - which the settings, shut, left empty.
    pub(super) fn push_limit_rows(&self, app: &App, tables: &mut Tables) {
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
    pub(super) fn push_settings(&self, ui: &MainWindow, app: &App, tables: &mut Tables) {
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
            let s = if top + s < 0.0 {
                -top
            } else if top + NAV_H as f32 + s > nav_room() as f32 {
                nav_room() as f32 - top - NAV_H as f32
            } else {
                s
            };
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
        sync_rows(
            &self.set_titles,
            view.titles.iter().map(|(y, t)| SettingsTitle { y: *y as f32, text: t.as_str().into() }),
        );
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
            g.set_wiring(crate::ui::wiring::scene(w));
        }
        // what a script presses, and where it is
        *self.set_marks.borrow_mut() = view
            .rows
            .iter()
            .flat_map(|r| {
                let labels: Vec<String> = match &r.row.kind {
                    Kind::Choice { options, .. } => {
                        options.iter().map(|(o, _)| format!("{}: {o}", r.row.label)).collect()
                    }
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
}

/// A row of the settings as the screen takes it (ui/meter.slint `SettingsRow`), its top `y` from the pane's content
/// top; `open` is the list open over the settings, whose button is outlined.
pub(super) fn settings_row(row: &settings::Row, y: i32, h: i32, open: Option<ListKind>) -> SettingsRow {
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

/// A folder's column heads, as scripts press them (`Sort: Name`).
pub(super) const FILE_HEADS: [&str; 3] = ["Name", "Size", "Changed"];
