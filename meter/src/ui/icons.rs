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
        assert_eq!((px.width(), px.height()), (576, 64));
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
        // white ink: the colour is given where an icon is shown
        assert!(px.as_slice().iter().filter(|p| p.a == 255).all(|p| (p.r, p.g, p.b) == (255, 255, 255)));
    }

    #[test]
    fn the_screen_draws_no_path() {
        // ui/icons.slint says why: on every screen, with every page of the menu, a list, the keyboard and the limit
        // test's marks on show
        use crate::app::{Action, App, MenuPage, Screen};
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
        app.limit_on = true;
        (app.limit_lo, app.limit_hi) = (0.0, 1.0);
        look(&mut app, "a limit test that passes");
        (app.limit_lo, app.limit_hi) = (2.0, 3.0);
        look(&mut app, "a limit test that fails");
        for page in [
            MenuPage::Root,
            MenuPage::Network,
            MenuPage::Wifi,
            MenuPage::Display,
            MenuPage::System,
            MenuPage::Hardware,
            MenuPage::Clock,
            MenuPage::Ethernet,
            MenuPage::Limits,
            MenuPage::Updates,
        ] {
            app.run(Action::MenuOpen(page));
            look(&mut app, page.title());
        }
        app.run(Action::ThemeDropdown);
        look(&mut app, "a list over the menu");
        app.run(Action::Back);
        app.run(Action::MenuToggle);
        for screen in [Screen::Functions, Screen::Math, Screen::Trigger, Screen::Second, Screen::About] {
            app.run(Action::Screen(screen));
            look(&mut app, screen.name());
        }
        app.run(Action::Screen(Screen::Main));
        app.run(Action::RangeDropdown);
        look(&mut app, "the range's list");
    }
}
