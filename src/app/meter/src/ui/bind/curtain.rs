// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The curtain pulled down from the top: its tiles, facts and commands.

use super::{sync_rows, Binding};
use crate::app::{Action, App};
use crate::ui::actions::Tables;
use crate::ui::layout;
use crate::ui::{CurtainCommand, CurtainFact, CurtainMessage, CurtainTile, MainWindow, Meter as UiMeter};
use slint::ComponentHandle;

impl Binding {
    /// The curtain, while any of its sheet is in sight: how much of it, its head, its tiles, and its messages or the
    /// pane in their place (`layout::curtain_tiles`, `App::messages`, `layout::curtain_pane`).
    pub(super) fn push_curtain(&self, ui: &MainWindow, app: &App, tables: &mut Tables) {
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
        let (time, date) = if app.clock_is_set() {
            (now.hour_minute(), now.long_date())
        } else {
            ("--:--".into(), "the clock is not set".into())
        };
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
        sync_rows(
            &self.facts,
            view.facts.iter().map(|(name, value, warn)| CurtainFact {
                name: name.into(),
                value: value.into(),
                warn: *warn,
            }),
        );
        g.set_curtain_note(view.note.as_str().into());
        sync_rows(
            &self.commands,
            view.commands.iter().map(|(label, _, armed)| CurtainCommand { label: label.into(), armed: *armed }),
        );
        tables.pane_commands = view.commands.iter().map(|c| c.1).collect();
        // the code to scan: made anew only when its text is another
        let text = view.qr.unwrap_or_default();
        if *self.qr.borrow() != text {
            let picture = (!text.is_empty()).then(|| crate::ui::qr::picture(&text, 4)).flatten();
            g.set_curtain_qr_shown(picture.is_some());
            if let Some((px, side)) = picture {
                let buffer =
                    slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&px, side as u32, side as u32);
                g.set_curtain_qr(slint::Image::from_rgba8(buffer));
            }
            *self.qr.borrow_mut() = text;
        }
    }
}
