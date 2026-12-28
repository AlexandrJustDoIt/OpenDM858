// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The icons' sheet: every icon of the screen, drawn once by Slint itself into one image (`ui/icons.slint` says why
//! the screen has no `Path` of its own). The sheet is a window of its own, with a window of the platform's that is
//! never shown: made, drawn into a picture with its transparency, and dropped.

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::{ComponentHandle, Image, PhysicalSize};

/// The window the platform gives the next component made, in place of the meter's own.
pub(super) type Aside = Rc<RefCell<Option<Rc<MinimalSoftwareWindow>>>>;

/// The sheet as an image: white ink, transparent where there is none. `aside` is the platform's slot for a
/// component's window: the sheet takes its own through it.
pub(super) fn sheet(aside: &Aside) -> Result<Image, String> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    *aside.borrow_mut() = Some(window.clone());
    // a component takes its window when it is first asked for it, not when it is made
    let made = super::IconSheet::new().inspect(|sheet| {
        sheet.window();
    });
    // the slot is for the sheet alone, whether it was made or not
    let left = aside.borrow_mut().take();
    let sheet = made.map_err(|e| format!("the icons' sheet: {e}"))?;
    if left.is_some() {
        return Err("the icons' sheet did not take its window".into());
    }
    window.set_size(PhysicalSize::new(sheet.get_sheet_width() as u32, sheet.get_sheet_height() as u32));
    sheet.show().map_err(|e| format!("the icons' sheet: {e}"))?;
    let picture = sheet.window().take_snapshot().map_err(|e| format!("the icons' sheet: {e}"));
    let _ = sheet.hide();
    Ok(Image::from_rgba8(picture?))
}

#[cfg(test)]
mod tests {
    use slint::ComponentHandle;

    #[test]
    fn the_sheet_has_an_icon_in_every_cell_and_the_screen_no_path() {
        let v = super::super::SlintView::new(true).expect("the Slint UI starts");
        let sheet = v.ui.global::<super::super::Meter>().get_icon_sheet();
        let px = sheet.to_rgba8().expect("the sheet is pixels");
        assert_eq!((px.width(), px.height()), (576, 208));
        // ink in each cell, none on a cell's edge: every icon is whole inside its own
        let cell = |col: u32, row: u32| {
            let at = |x: u32, y: u32| px.as_slice()[((row * 32 + y) * 576 + col * 48 + x) as usize].a;
            let inside = (0..32).flat_map(|y| (0..48).map(move |x| (x, y))).filter(|&(x, y)| at(x, y) > 0).count();
            let edge = (0..48).any(|x| at(x, 0) > 0 || at(x, 31) > 0) || (0..32).any(|y| at(0, y) > 0 || at(47, y) > 0);
            (inside, edge)
        };
        for col in 0..12 {
            let (inside, edge) = cell(col, 0);
            assert!(inside > 40 && !edge, "the symbol of key {col}: {inside} px of ink, on the edge: {edge}");
        }
        for col in 0..10 {
            let (inside, edge) = cell(col, 1);
            assert!(inside > 8 && !edge, "icon {col}: {inside} px of ink, on the edge: {edge}");
        }
        assert_eq!(cell(10, 1).0, 0, "and nothing in a cell without one");
        // the curtain's: twelve tiles' in row 2, seven more in row 3; the settings' five after them, and the lock,
        // Calibration's dial, the rail's prompt of a program, the USB stick's folder and file, and Help's in row 4
        for (col, row) in (0..12).map(|c| (c, 2)).chain((0..12).map(|c| (c, 3))).chain([
            (0, 4),
            (1, 4),
            (4, 4),
            (5, 4),
            (6, 4),
            (7, 4),
        ]) {
            let (inside, edge) = cell(col, row);
            assert!(inside > 8 && !edge, "icon {col} of row {row}: {inside} px of ink, on the edge: {edge}");
        }
        // the SENSOR key's symbol in Fahrenheit and in kelvin, in row 4 as the keys' are in row 0
        for col in [2, 3] {
            let (inside, edge) = cell(col, 4);
            assert!(inside > 40 && !edge, "the SENSOR symbol {col} of row 4: {inside} px of ink, on the edge: {edge}");
        }
        // the file list's column head arrow (up), the calendar's arrow back, the limits' ruler's two
        for col in [8, 9, 10, 11] {
            let (inside, edge) = cell(col, 4);
            assert!(inside > 8 && !edge, "icon {col} of row 4: {inside} px of ink, on the edge: {edge}");
        }
        // the power menu's two, 48 x 48 in the last row (from y 160)
        let big = |col: u32| {
            let at = |x: u32, y: u32| px.as_slice()[((160 + y) * 576 + col * 48 + x) as usize].a;
            let inside = (0..48).flat_map(|y| (0..48).map(move |x| (x, y))).filter(|&(x, y)| at(x, y) > 0).count();
            let edge = (0..48).any(|i| at(i, 0) > 0 || at(i, 47) > 0 || at(0, i) > 0 || at(47, i) > 0);
            (inside, edge)
        };
        for col in 0..2 {
            let (inside, edge) = big(col);
            assert!(inside > 100 && !edge, "the power menu's icon {col}: {inside} px of ink, on the edge: {edge}");
        }
        // the stick's files' six at 24 px
        for col in 2..8 {
            let (inside, edge) = big(col);
            assert!(inside > 60 && !edge, "the file icon {col}: {inside} px of ink, on the edge: {edge}");
        }
        assert_eq!(big(8).0, 0);
        // white ink: the colour is given where an icon is shown
        // (to the last step: where two parts of an icon lie over each other on a pixel's edge, the blend rounds)
        assert!(px.as_slice().iter().filter(|p| p.a == 255).all(|p| p.r.min(p.g).min(p.b) >= 254));
    }

    #[test]
    fn a_stroked_drawing_keeps_its_size() {
        // Slint fits a path's viewbox into its box less the stroke's width (ui/icons.slint): drawn in a box of its
        // viewbox's size, a symbol comes out smaller than it is drawn. The DC mark's bar is 16 px long, whole; the
        // curtain's padlock, 14.6 of 16 units tall with its strokes, takes 16 of its 18 px
        let v = super::super::SlintView::new(true).expect("the Slint UI starts");
        let sheet = v.ui.global::<super::super::Meter>().get_icon_sheet();
        let px = sheet.to_rgba8().expect("the sheet is pixels");
        let alpha = |x: u32, y: u32| px.as_slice()[(y * 576 + x) as usize].a;
        // the bar over the dashes: the row through its middle, in the first key's cell
        let whole: Vec<bool> = (0..48).map(|x| alpha(x, 7 + 4 + 1) == 255).collect();
        let longest = whole.split(|w| !w).map(|run| run.len()).max().unwrap_or(0);
        assert_eq!(longest, 16, "the DC mark's bar");
        // the padlock, in its 18 px box in the middle of its cell
        let (x0, y0) = (48 + 15, 64 + 7);
        let rows: Vec<u32> = (0..18).filter(|&y| (0..18).any(|x| alpha(x0 + x, y0 + y) > 32)).collect();
        assert_eq!((rows.first(), rows.last()), (Some(&1), Some(&16)), "the padlock's ink, top to bottom");
    }

    #[test]
    fn the_screen_draws_no_path() {
        // ui/icons.slint says why: on every screen, with every page of the settings, a list, the keyboard and the
        // limit test's marks on show
        use crate::app::{settings::Sub, Action, App, Page, Screen, SettingsSection};
        use crate::view::View;
        let mut v = super::super::SlintView::new(true).expect("the Slint UI starts");
        let mut app = App::new();
        let mut look = |app: &mut App, what: &str| {
            app.measure();
            v.canvas(app);
            let paths = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&v.ui, "Path").count();
            assert_eq!(paths, 0, "{what}: a Path on the screen - make it an icon of the sheet");
        };
        look(&mut app, "the main screen");
        // the limit test passing, then failing
        app.set_input(0.5);
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { on: true, ..app.meter.limits() });
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { lo: 0.0, hi: 1.0, ..app.meter.limits() });
        look(&mut app, "a limit test that passes");
        app.meter.set_limits(opendm858_dmm::core::limits::Limits { lo: 2.0, hi: 3.0, ..app.meter.limits() });
        look(&mut app, "a limit test that fails");
        // every tab under the readings; the limits' with the reading past either end of its ruler
        for section in crate::app::Section::ALL {
            app.run(Action::Section(section));
            look(&mut app, &format!("the tab {section:?}"));
        }
        app.run(Action::Section(crate::app::Section::Limits));
        for (input, end) in [(-100.0, "left"), (100.0, "right")] {
            app.set_input(input);
            look(&mut app, &format!("the limits, the reading past the {end} end"));
        }
        app.set_input(0.5);
        app.run(Action::Section(crate::app::Section::Trend));
        app.network.pin(Some("192.0.2.10"), Some(("lab-net", "192.0.2.11", Some(-62))));
        app.network.wifi_networks = crate::net::fake_networks();
        let pages = SettingsSection::ALL
            .iter()
            .map(|s| Page::section(*s))
            .chain([Sub::Wired, Sub::Wifi, Sub::Remote, Sub::Programs, Sub::Hardware].map(Page::sub));
        for page in pages {
            app.run(Action::SettingsOpen(page));
            look(&mut app, &page.word());
        }
        app.run(Action::SettingsOpen(Page::section(SettingsSection::Display)));
        app.run(Action::ThemeDropdown);
        look(&mut app, "a list over the settings");
        app.run(Action::Back);
        app.run(Action::SettingsToggle);
        for screen in [Screen::Functions, Screen::Second] {
            app.run(Action::Screen(screen));
            look(&mut app, screen.name());
        }
        app.run(Action::Screen(Screen::Main));
        app.run(Action::RangeDropdown);
        look(&mut app, "the range's list");
        app.run(Action::MathDropdown);
        look(&mut app, "the math list");
        app.run(Action::MathDropdown);
        // the curtain: its tiles, a message of each kind, every pane; and the rail's padlock
        for severity in [crate::app::Severity::Error, crate::app::Severity::Warn, crate::app::Severity::Info] {
            app.note(severity, "A message", None);
        }
        app.run(Action::CurtainToggle);
        look(&mut app, "the curtain");
        for pane in crate::app::Pane::ALL {
            app.run(Action::CurtainPane(pane));
            look(&mut app, pane.title());
        }
        app.run(Action::TouchLock);
        look(&mut app, "the rail, touch locked");
        app.run(Action::PowerKey);
        look(&mut app, "the power menu");
    }
}
