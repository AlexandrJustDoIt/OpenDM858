// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The Slint callbacks into the App's actions: each pushes its action to a queue the view runs right after the
//! touch: a control's action, or the one its place in a list or in the settings (`layout`) has.

use std::cell::RefCell;
use std::rc::Rc;

use slint::ComponentHandle;

use super::layout;
use super::{MainWindow, Meter as UiMeter};
use crate::app::{Action, Screen};

/// The actions behind what is on screen, as last bound: a callback with an index picks one.
pub(super) struct Tables {
    /// The range button: the range list, or the sensor list in SENSOR.
    pub(super) range: Action,
    pub(super) list: Vec<Action>,
    /// The settings' rows: each one's control (none where it can do nothing now), and a choice's options.
    pub(super) settings_rows: Vec<Option<Action>>,
    pub(super) settings_options: Vec<Vec<Action>>,
    /// what a group title's command runs, by the title's place in the pane (none: a title without one)
    pub(super) settings_title_cmds: Vec<Option<Action>>,
    /// the Sensor tab's tiles: the user's sensors' ids, in their order
    pub(super) sensor_tiles: Vec<u32>,
    /// The settings' breadcrumb: what each of its words opens.
    pub(super) crumbs: Vec<Action>,
    /// The buttons of the screen in the body.
    pub(super) page: Vec<Action>,
    pub(super) confirm: Vec<Action>,
    /// The keyboard's keys.
    pub(super) keys: Vec<Action>,
    /// The curtain: its twelve tiles; its head's command; each message's pane and command; the open pane's commands.
    pub(super) tiles: Vec<Action>,
    pub(super) curtain_head: Action,
    pub(super) messages: Vec<(Option<Action>, Option<Action>)>,
    pub(super) pane_commands: Vec<Action>,
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            range: Action::RangeDropdown,
            list: Vec::new(),
            settings_rows: Vec::new(),
            settings_options: Vec::new(),
            settings_title_cmds: Vec::new(),
            sensor_tiles: Vec::new(),
            crumbs: Vec::new(),
            page: Vec::new(),
            confirm: Vec::new(),
            keys: Vec::new(),
            tiles: Vec::new(),
            curtain_head: Action::Nop,
            messages: Vec::new(),
            pane_commands: Vec::new(),
        }
    }
}

/// Connects the callbacks of `ui`: each pushes its action to `queue`.
pub(super) fn connect(ui: &MainWindow, tables: &Rc<RefCell<Tables>>, queue: &Rc<RefCell<Vec<Action>>>) {
    let g = ui.global::<UiMeter>();
    let fixed = |a: Action| {
        let q = queue.clone();
        move || q.borrow_mut().push(a)
    };
    g.on_run_hold(fixed(Action::RunHold));
    g.on_local(fixed(Action::Local));
    g.on_locked_note(fixed(Action::Locked));
    g.on_single(fixed(Action::Single));
    g.on_rate_button(fixed(Action::RateDropdown));
    g.on_rel(fixed(Action::Rel));
    g.on_db_zero(fixed(Action::ZeroDb));
    g.on_math(fixed(Action::MathDropdown));
    g.on_menu_button(fixed(Action::SettingsToggle));
    g.on_trend_clear(fixed(Action::TrendClear));
    g.on_trend_live(fixed(Action::TrendLive));
    g.on_second_pick(fixed(Action::Screen(Screen::Second)));
    let q = queue.clone();
    g.on_section_pick(move |i| {
        if let Some(&section) = usize::try_from(i).ok().and_then(|i| crate::app::Section::ALL.get(i)) {
            q.borrow_mut().push(Action::Section(section));
        }
    });
    g.on_swap(fixed(Action::Swap));
    g.on_dismiss(fixed(Action::Dismiss));
    g.on_settings_back(fixed(Action::SettingsBack));
    g.on_settings_close(fixed(Action::SettingsToggle));
    g.on_settings_apply(fixed(Action::NetApply));
    g.on_settings_discard(fixed(Action::NetDiscard));
    let q = queue.clone();
    g.on_settings_section(move |i| {
        if let Some(&s) = usize::try_from(i).ok().and_then(|i| crate::app::SettingsSection::ALL.get(i)) {
            q.borrow_mut().push(Action::SettingsOpen(crate::app::Page::section(s)));
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_settings_row(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().settings_rows.get(i).copied().flatten());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    // the Sensor tab: a category, a user's sensor, EDIT, NEW
    let q = queue.clone();
    g.on_sensor_cat_set(move |i| {
        if let Some(c) = usize::try_from(i).ok().and_then(|i| crate::app::usens::SensorCat::ALL.get(i)) {
            q.borrow_mut().push(Action::SensorCategory(*c));
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_sensor_tile(move |i| {
        if let Some(id) = usize::try_from(i).ok().and_then(|i| t.borrow().sensor_tiles.get(i).copied()) {
            q.borrow_mut().push(Action::UserSensorUse(id));
        }
    });
    g.on_sensor_edit(fixed(Action::SensorEdit));
    g.on_sensor_new(fixed(Action::UserSensorNew));
    let (q, t) = (queue.clone(), tables.clone());
    g.on_settings_title_cmd(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().settings_title_cmds.get(i).copied().flatten());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_settings_option(move |i, j| {
        let at = |n: i32| usize::try_from(n).ok();
        let a = at(i).zip(at(j)).and_then(|(i, j)| t.borrow().settings_options.get(i).and_then(|o| o.get(j)).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    g.on_nop(fixed(Action::Nop));
    let q = queue.clone();
    g.on_brightness_drag(move |pct| q.borrow_mut().push(Action::BrightnessPreview(pct.clamp(0, 100) as u8)));
    let q = queue.clone();
    g.on_brightness_set(move |pct| q.borrow_mut().push(Action::BrightnessSet(pct.clamp(0, 100) as u8)));

    let (q, t) = (queue.clone(), tables.clone());
    g.on_range_button(move || q.borrow_mut().push(t.borrow().range));
    let q = queue.clone();
    g.on_function(move |i| {
        if let Some(&f) = usize::try_from(i).ok().and_then(|i| layout::FN_ROW.get(i)) {
            q.borrow_mut().push(Action::Key(f));
        }
    });
    g.on_four_wire(fixed(Action::FourWire));
    g.on_sense(fixed(Action::Sense));
    g.on_counter_swap(fixed(Action::CounterSwap));
    g.on_energy_reset(fixed(Action::EnergyReset));
    let (q, t) = (queue.clone(), tables.clone());
    g.on_list_pick(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().list.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_page_item(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().page.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_browse_confirm_item(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().confirm.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let q = queue.clone();
    g.on_update_tab_set(move |k| {
        let tab = if k == 1 { crate::app::UpdateTab::Notes } else { crate::app::UpdateTab::Update };
        q.borrow_mut().push(Action::UpdateTab(tab));
    });
    g.on_update_later(fixed(Action::UpdateLater));
    g.on_update_download(fixed(Action::UpdateDownload));
    g.on_fuses_cancel(fixed(Action::Back));
    g.on_fuses_confirm(fixed(Action::FusesConfirm));
    g.on_power_down(fixed(Action::PowerMenuDown));
    g.on_power_restart(fixed(Action::PowerMenuRestart));
    g.on_power_cancel(fixed(Action::PowerMenuCancel));
    g.on_kb_cancel(fixed(Action::KbCancel));
    let (q, t) = (queue.clone(), tables.clone());
    g.on_settings_crumb(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().crumbs.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    // the calibration's measurement popup: its tabs, how it is made, its boxes' keypads, MEASURE, OK, CANCEL
    let q = queue.clone();
    g.on_pop_tab_set(move |k| {
        let tab =
            if k == 1 { crate::app::calibration::PopTab::Help } else { crate::app::calibration::PopTab::Measurement };
        q.borrow_mut().push(Action::PopTab(tab));
    });
    let q = queue.clone();
    g.on_pop_how(move |typed| {
        use opendm858_hal::dm858::calibration::How;
        q.borrow_mut().push(Action::PopHow(if typed { How::Typed } else { How::Measured }));
    });
    let q = queue.clone();
    g.on_pop_box(move |k| {
        use crate::keyboard::KbTarget;
        let target = [KbTarget::PopValue, KbTarget::PopRef, KbTarget::PopPct, KbTarget::PopFloor, KbTarget::PopCount];
        if let Some(t) = usize::try_from(k).ok().and_then(|k| target.get(k)) {
            q.borrow_mut().push(Action::KbOpen(*t));
        }
    });
    g.on_pop_measure(fixed(Action::PopMeasure));
    g.on_pop_ok(fixed(Action::PopOk));
    // a user's sensor's point popup: its tabs, how it is made, its boxes' keypads, MEASURE, OK, CANCEL, DELETE
    let q = queue.clone();
    g.on_pt_tab_set(move |k| q.borrow_mut().push(Action::UserPointTab(k == 1)));
    let q = queue.clone();
    g.on_pt_how(move |measured| q.borrow_mut().push(Action::UserPointMeasured(measured)));
    let q = queue.clone();
    g.on_pt_box(move |k| {
        use crate::keyboard::KbTarget;
        q.borrow_mut().push(Action::KbOpen(if k == 0 { KbTarget::UsIn } else { KbTarget::UsOut }));
    });
    g.on_pt_measure(fixed(Action::UserPointMeasure));
    g.on_pt_ok(fixed(Action::UserPointOk));
    g.on_pt_cancel(fixed(Action::UserPointCancel));
    g.on_pt_delete(fixed(Action::UserPointDelete));
    // the date's and the time's pickers (ui/pickers.slint): a code and its argument; a finger on the dial
    let q = queue.clone();
    g.on_pick(move |code, arg| {
        use crate::app::pickers::Pick;
        let p = match code {
            0 => Pick::Day(u32::try_from(arg + 1).unwrap_or(0)),
            1 => Pick::Month(u32::try_from(arg + 1).unwrap_or(0)),
            2 => Pick::Step(arg),
            3 => Pick::View,
            4 => Pick::Dial(arg == 1),
            7 => Pick::Type,
            8 => Pick::Ok,
            _ => Pick::Cancel,
        };
        q.borrow_mut().push(Action::Pick(p));
    });
    let q = queue.clone();
    g.on_dial_touch(move |x, y, phase| {
        let at = |v: f32| v.round().clamp(-400.0, 400.0) as i16;
        q.borrow_mut().push(Action::Pick(crate::app::pickers::Pick::At { x: at(x), y: at(y), lift: phase == 2 }));
    });
    g.on_pop_cancel(fixed(Action::PopCancel));
    // the curtain
    g.on_curtain_handle(fixed(Action::CurtainToggle));
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_tile(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().tiles.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_head(move || q.borrow_mut().push(t.borrow().curtain_head));
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_message(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().messages.get(i).and_then(|m| m.0));
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_command(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().messages.get(i).and_then(|m| m.1));
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_curtain_pane_command(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().pane_commands.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
    let (q, t) = (queue.clone(), tables.clone());
    g.on_kb_key(move |i| {
        let a = usize::try_from(i).ok().and_then(|i| t.borrow().keys.get(i).copied());
        if let Some(a) = a {
            q.borrow_mut().push(a);
        }
    });
}
