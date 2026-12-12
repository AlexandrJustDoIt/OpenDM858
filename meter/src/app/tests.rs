// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

use opendm858_dmm::{Calculation, Function, Range, Rate};
use opendm858_hal::dm858::sim::Profile;

use super::*;

/// A key, and the moment a person waits for the display after it.
fn press(app: &mut App, a: Action) {
    app.run(a);
    app.settle();
}

#[test]
fn starts_like_the_reference_picture() {
    let app = App::new();
    assert_eq!(app.main_text(), "100.00 mV");
    assert_eq!(app.range_label(), "AUTO 100 mV");
    assert_eq!(app.screen, Screen::Main);
    assert_eq!(app.second_text(), "off");
}

#[test]
fn full_scale_labels_match_the_stock_ones() {
    assert_eq!(full_scale_label(Function::Dcv, 0), "100 mV");
    assert_eq!(full_scale_label(Function::Dcv, 4), "1000 V");
    assert_eq!(full_scale_label(Function::Dci, 0), "100 µA");
    assert_eq!(full_scale_label(Function::Ohm2, 2), "10 kΩ");
    assert_eq!(full_scale_label(Function::Ohm2, 6), "50 MΩ");
    // frequency and period count on the input's amplitude ranges - the data sheet's Range column
    assert_eq!(full_scale_label(Function::Freq, 0), "100 mV");
    assert_eq!(full_scale_label(Function::Freq, 4), "750 V");
    assert_eq!(full_scale_label(Function::Period, 0), "100 mV");
}

#[test]
fn the_network_mode_toggles() {
    let mut app = App::new();
    assert_eq!(app.net.mode, crate::net::NetMode::Dhcp);
    press(&mut app, Action::NetModeToggle);
    assert_eq!(app.net.mode, crate::net::NetMode::Static);
    assert_eq!(app.toast, format!("Network mode: {}", crate::net::NetMode::Static.name()));
    press(&mut app, Action::NetModeToggle);
    assert_eq!(app.net.mode, crate::net::NetMode::Dhcp);
}

#[test]
fn the_keyboard_types_an_ip_address() {
    let mut app = App::new();
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Gw));
    assert!(app.keyboard().is_some());
    press(&mut app, Action::KbClear);
    for c in "10.0.0.1".chars() {
        press(&mut app, Action::KbInput(c));
    }
    press(&mut app, Action::KbOk);
    assert_eq!(app.net.gw, "10.0.0.1");
    assert!(app.keyboard().is_none());
    // an invalid address keeps the keyboard open
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Ip));
    press(&mut app, Action::KbClear);
    press(&mut app, Action::KbInput('9'));
    press(&mut app, Action::KbOk);
    assert!(app.keyboard().is_some());
    assert_eq!(app.toast, "Not an IPv4 address");
}

#[test]
fn the_value_font_face_is_a_setting() {
    let mut app = App::new();
    assert_eq!(app.value_face, "DSEG7 Classic");
    app.set_value_faces(vec!["DSEG7 Classic".into(), "Some Face".into()]);
    press(&mut app, Action::ValueFaceDropdown);
    assert!(app.list_open(ListKind::ValueFace));
    press(&mut app, Action::ValueFaceSet(1));
    assert_eq!(app.value_face, "Some Face");
    assert!(!app.list_open(ListKind::ValueFace));
    assert_eq!(app.toast, "Value font: Some Face");
    // a face whose file went away gives way to the bundled one
    app.set_value_faces(vec!["DSEG7 Classic".into()]);
    assert_eq!(app.value_face, "DSEG7 Classic");
}

#[test]
fn the_sensor_type_dropdown_replaces_auto_in_the_sensor_function() {
    use opendm858_hal::dm858::sensor::SensorType;
    let mut app = App::new();
    press(&mut app, Action::Function(Function::Sensor));
    press(&mut app, Action::SensorTypeDropdown);
    assert!(app.list_open(ListKind::Sensor));
    assert!(!app.list_open(ListKind::Range));
    press(&mut app, Action::SensorTypeSet(SensorType::TcT));
    assert_eq!(app.meter.settings().sensor_type, SensorType::TcT);
    assert!(!app.list_open(ListKind::Sensor));
    assert_eq!(app.toast, "Sensor: TC T");
}

#[test]
fn the_rate_dropdown_sets_the_hy3131_polling() {
    let mut app = App::new();
    assert_eq!(app.meter.settings().rate, Rate::Medium);
    press(&mut app, Action::RateDropdown);
    assert!(app.list_open(ListKind::Rate));
    press(&mut app, Action::RateSet(Rate::Fast));
    assert_eq!(app.meter.settings().rate, Rate::Fast);
    assert!(!app.list_open(ListKind::Rate));
    press(&mut app, Action::Rate);
    assert_eq!(app.meter.settings().rate, Rate::Slow);
    assert_eq!(app.toast, "Rate: Slow");
}

#[test]
fn math_is_refused_in_auto_and_for_current_db() {
    let mut app = App::new();
    press(&mut app, Action::Calc(Calculation::Rel));
    assert_eq!(app.toast, "math is off in AUTO range");
    press(&mut app, Action::Function(Function::Dci));
    press(&mut app, Action::Auto);
    press(&mut app, Action::RangeDown);
    press(&mut app, Action::Calc(Calculation::Db));
    assert_eq!(app.toast, "dB and dBm are for voltage only");
}

#[test]
fn range_keys_step_and_stop_at_the_ends() {
    let mut app = App::new();
    press(&mut app, Action::RangeDown);
    assert_eq!(app.meter.settings().range, Range::Index(0));
    press(&mut app, Action::RangeDown);
    assert_eq!(app.meter.settings().range, Range::Index(0));
    for _ in 0..10 {
        press(&mut app, Action::RangeUp);
    }
    assert_eq!(app.meter.settings().range, Range::Index(4)); // 1000 V, the top DCV range
}

#[test]
fn single_takes_one_reading_and_holds() {
    let mut app = App::new();
    press(&mut app, Action::RunHold);
    let before = app.readings;
    press(&mut app, Action::Single);
    assert!(app.meter.is_holding());
    assert_eq!(app.readings, before + 1, "one reading");
    for _ in 0..5 {
        app.measure();
    }
    assert_eq!(app.readings, before + 1, "then it holds");
    press(&mut app, Action::RunHold);
    assert!(!app.meter.is_holding());
}

#[test]
fn second_measures_the_same_input_in_its_own_function() {
    let mut app = App::new();
    app.set_input(2.5);
    press(&mut app, Action::Second(Some(Function::Acv)));
    assert_eq!(app.screen, Screen::Main);
    assert_eq!(app.second.as_ref().unwrap().meter.settings().function, Function::Acv);
    assert_eq!(app.second_text(), "2.500 V");
    press(&mut app, Action::Second(None));
    assert_eq!(app.second_text(), "off");
}

#[test]
fn swap_exchanges_the_two_measurements_and_needs_2nd() {
    let mut app = App::new();
    press(&mut app, Action::Swap);
    assert_eq!(app.toast, "2ND is off");
    press(&mut app, Action::Second(Some(Function::Ohm2)));
    let main_before = app.main_text();
    let second_before = app.second_text();
    press(&mut app, Action::Swap);
    assert_eq!(app.main_text(), second_before);
    assert_eq!(app.second_text(), main_before);
}

#[test]
fn hold_applies_to_both_meters() {
    let mut app = App::new();
    press(&mut app, Action::Second(Some(Function::Acv)));
    press(&mut app, Action::RunHold);
    assert!(app.meter.is_holding());
    assert!(app.second.as_ref().unwrap().meter.is_holding());
}

#[test]
fn unsupported_controls_say_so() {
    let mut app = App::new();
    press(&mut app, Action::Unsupported("Display"));
    assert_eq!(app.toast, "Display is not in the debug UI yet");
}

#[test]
fn beeper_toggles_its_state() {
    let mut app = App::new();
    press(&mut app, Action::Beeper);
    assert!(app.beeper);
    press(&mut app, Action::Beeper);
    assert!(!app.beeper);
}

#[test]
fn wifi_settings_type_and_survive_a_restart() {
    let path = std::env::temp_dir().join(format!("opendm858-wifi-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    press(&mut app, Action::WifiToggle);
    assert!(app.net.wifi_on);
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::WifiSsid));
    for c in "Lab-2G".chars() {
        press(&mut app, Action::KbInput(c));
    }
    press(&mut app, Action::KbOk);
    assert_eq!(app.net.wifi_ssid, "Lab-2G");
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::WifiPsk));
    for c in "secret123".chars() {
        press(&mut app, Action::KbInput(c));
    }
    press(&mut app, Action::KbOk);
    assert_eq!(app.net.wifi_psk, "secret123");
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    assert!(again.net.wifi_on);
    assert_eq!(again.net.wifi_ssid, "Lab-2G");
    assert_eq!(again.net.wifi_psk, "secret123");
}

#[test]
fn the_ssid_list_picks_a_network_and_offers_typing() {
    let mut app = App::new();
    app.wifi_networks = vec!["Lab-2G".to_string(), "Home".to_string()];
    press(&mut app, Action::WifiSsidSet(1));
    assert_eq!(app.net.wifi_ssid, "Home");
    // the list's last row types the SSID by hand
    let items = crate::ui::layout::wifi_ssid_items(&app);
    assert_eq!(items.len(), 3);
    assert!(items[2].label.starts_with("Enter manually"));
    assert_eq!(items[2].action, Action::KbOpen(crate::keyboard::KbTarget::WifiSsid));
}

#[test]
fn a_network_install_asks_the_same_question_and_cancels_cleanly() {
    let dir = std::env::temp_dir().join(format!("opendm858-install-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let gel = dir.join("OpenDM858Update.GEL");
    std::fs::write(&gel, b"not really a gel").unwrap();
    let mut app = App::new();
    assert!(app.install_from(gel.to_str().unwrap()).is_ok());
    assert_eq!(app.install_confirm(), Some("OpenDM858Update.GEL"));
    press(&mut app, Action::BrowseCancel);
    assert_eq!(app.install_confirm(), None);
    assert!(app.pending_install.is_none());
    // backups are refused, exactly like in the file browser
    let backup = dir.join("dm858-p10-stock-recovery.img");
    std::fs::write(&backup, b"x").unwrap();
    assert!(app.install_from(backup.to_str().unwrap()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_control_toggles_and_survives_a_restart() {
    let mut app = App::new();
    press(&mut app, Action::RemoteToggle);
    assert!(app.remote_on);
    assert!(app.toast.contains("Remote control: on"));
    press(&mut app, Action::RemoteToggle);
    assert!(!app.remote_on);
    // the setting is kept through the state file
    let path = std::env::temp_dir().join(format!("opendm858-remote-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    press(&mut app, Action::RemoteToggle);
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    assert!(again.remote_on);
}

#[test]
fn the_settings_survive_a_restart_only_through_a_state_file() {
    let path = std::env::temp_dir().join(format!("opendm858-state-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    press(&mut app, Action::Function(Function::Acv));
    press(&mut app, Action::Theme(ThemeId::Light));
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    assert_eq!(again.meter.settings().function, Function::Acv);
    assert_eq!(again.theme_id, ThemeId::Light);
    // without a state file nothing is read back
    let fresh = App::new();
    assert_eq!(fresh.meter.settings().function, Function::Dcv);
    assert_eq!(fresh.theme_id, ThemeId::default());
}

#[test]
fn back_closes_the_top_overlay_whatever_it_is() {
    let mut app = App::new();
    press(&mut app, Action::RateDropdown);
    press(&mut app, Action::Back);
    assert_eq!(app.overlay_words(), "none");
    press(&mut app, Action::Function(Function::Sensor));
    press(&mut app, Action::SensorTypeDropdown);
    press(&mut app, Action::Back);
    assert_eq!(app.overlay_words(), "none");
    press(&mut app, Action::MenuToggle);
    press(&mut app, Action::MenuOpen(MenuPage::Limits));
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::LimitLo));
    assert_eq!(app.overlay_words(), "menu:root menu:limits keyboard");
    press(&mut app, Action::Back);
    assert_eq!(app.overlay_words(), "menu:root menu:limits");
    press(&mut app, Action::Back);
    press(&mut app, Action::Back);
    assert_eq!(app.overlay_words(), "none");
}

#[test]
fn closing_the_menu_closes_what_was_open_over_it() {
    let mut app = App::new();
    press(&mut app, Action::MenuOpen(MenuPage::Display));
    press(&mut app, Action::ThemeDropdown);
    assert_eq!(app.overlay_words(), "menu:display list:theme");
    press(&mut app, Action::MenuToggle);
    assert_eq!(app.overlay_words(), "none");
}

#[test]
fn a_list_replaces_its_sibling_and_a_menu_page_replaces_a_top_bar_list() {
    let mut app = App::new();
    press(&mut app, Action::RangeDropdown);
    press(&mut app, Action::RateDropdown);
    assert_eq!(app.overlay_words(), "list:rate");
    // the panel's Display key opens the menu: the rate list must not stay under it and take its taps
    press(&mut app, Action::MenuOpen(MenuPage::Display));
    assert_eq!(app.overlay_words(), "menu:display");
    press(&mut app, Action::ThemeDropdown);
    press(&mut app, Action::ValueFaceDropdown);
    assert_eq!(app.overlay_words(), "menu:display list:face");
    press(&mut app, Action::Dismiss);
    assert_eq!(app.overlay_words(), "menu:display");
    // Dismiss is for lists: it leaves a menu page alone
    press(&mut app, Action::Dismiss);
    assert_eq!(app.overlay_words(), "menu:display");
}

#[test]
fn the_boot_choice_is_not_switched_from_a_pc() {
    // it writes the eMMC's loader area: on a PC /dev/mmcblk0 may be a card in a reader
    let mut app = App::new();
    let before = app.boot_default;
    press(&mut app, Action::BootDefaultToggle);
    assert_eq!(app.boot_default, before);
    assert!(app.toast.contains("only on the meter"), "{}", app.toast);
}

#[test]
fn reboot_restarts_only_a_meter() {
    // the simulated front end runs on a PC: Reboot says so and restarts nothing
    let mut app = App::new();
    press(&mut app, Action::Reboot);
    assert!(app.toast.contains("only on the meter"), "{}", app.toast);
}

#[test]
fn pressing_the_current_function_again_keeps_the_trend() {
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), None, crate::app::Clock::sim(std::time::Duration::from_millis(100)));
    app.set_input(0.05);
    for _ in 0..30 {
        app.measure();
    }
    let n = app.meter.memory().span().len();
    assert!(n > 0, "the trend filled");
    // (`run` measures once after the action: the trend grows by that reading)
    press(&mut app, Action::Function(Function::Dcv));
    assert!(app.meter.memory().span().len() >= n, "the function the meter is in, pressed again, keeps the trend");
    press(&mut app, Action::Function(Function::Acv));
    let mem = app.meter.memory();
    let span = mem.span();
    assert!(span.first >= n && span.len() <= 2, "another function starts afresh: {span:?}");
    for r in mem.range(span.first, span.total) {
        assert_eq!(mem.config(r.cfg).unwrap().function, Function::Acv);
    }
}

#[test]
fn clear_also_clears_the_engine_statistics() {
    // the Math page's Clear: the trend's numbers and MIN/MAX/AVERAGE/TOTAL are one set of statistics to the user
    let mut app = App::new();
    app.set_input(0.05);
    for _ in 0..5 {
        app.measure();
    }
    assert!(app.meter.statistics().n() > 0);
    press(&mut app, Action::TrendClear);
    // only the readings since the clear count: those the memory holds since it
    let since = app.meter.memory().span().len();
    assert!(since <= 3, "{since}");
    assert_eq!(app.meter.statistics().n(), since);
}

#[test]
fn the_chart_is_live_again_when_the_readings_start_over() {
    // a look back, its cursor, a span pinched out and an axis set by two fingers belong to the readings they were
    // made on. Another function clears those: the chart would stay on a time with nothing in it, or show the new
    // readings as a line on the edge of an hour
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), None, crate::app::Clock::sim(std::time::Duration::from_millis(100)));
    app.set_input(0.05);
    for _ in 0..30 {
        app.measure();
    }
    // an hour by a pinch (`steps` spans longer), a cursor by a tap, an axis by two fingers
    let made = |app: &mut App, steps: i32| {
        press(app, Action::TrendSpanStep { steps, x: 400, width: 858 });
        press(app, Action::TrendTap { x: 400, width: 858 });
        press(app, Action::TrendAxis { lo: 0.04, hi: 0.06 });
        assert!(app.trend.is_paused() && app.trend.cursors[0].is_some());
        assert_eq!((app.trend.span, app.trend.scale), (TrendSpan::H1, TrendScale::Manual));
    };
    made(&mut app, -4);
    // a range keeps the readings, and so the view
    press(&mut app, Action::Range(1));
    assert!(app.trend.is_paused() && app.trend.cursors[0].is_some());
    assert_eq!((app.trend.span, app.trend.scale), (TrendSpan::H1, TrendScale::Manual));
    // another function starts them over
    press(&mut app, Action::Function(Function::Acv));
    assert!(!app.trend.is_paused(), "live again");
    assert_eq!(app.trend.cursors, [None, None]);
    assert_eq!((app.trend.span, app.trend.scale), (TrendSpan::M1, TrendScale::Auto), "as before the gestures");
    // so does a clear; a span picked from the list is a setting, and stays
    press(&mut app, Action::TrendSpanSet(TrendSpan::M10));
    made(&mut app, -2);
    press(&mut app, Action::TrendClear);
    assert!(!app.trend.is_paused() && app.trend.cursors == [None, None]);
    assert_eq!((app.trend.span, app.trend.scale), (TrendSpan::M10, TrendScale::Auto));
}

/// The read-out's number and SI prefix as a value.
fn shown_value(app: &App) -> f64 {
    let (n, _) = app.main_parts();
    n.split_whitespace().collect::<String>().parse::<f64>().unwrap_or(f64::NAN) * prefix(app)
}

/// The read-out's SI prefix as a factor.
fn prefix(app: &App) -> f64 {
    let (_, unit) = app.main_parts();
    match unit.chars().next() {
        Some('m') if unit.len() > 1 => 1e-3,
        Some('u') | Some('\u{b5}') if unit.len() > 1 => 1e-6,
        Some('n') if unit.len() > 1 => 1e-9,
        Some('k') => 1e3,
        Some('M') if unit.len() > 1 => 1e6,
        _ => 1.0,
    }
}

#[test]
fn the_screen_shows_the_reading_scpi_writes() {
    // one core: the digits are the reading SCPI writes, to the read-out's resolution
    let mut app = App::new();
    for v in [0.012_345_6, 0.099_996, 0.5, 1.234_567, 12.345_6, 123.456, -0.042_345, -7.654_32, 0.999_999_6] {
        app.set_input(v);
        app.settle();
        let r = app.meter.snapshot().last.unwrap();
        let scpi: f64 = opendm858_dmm::core::format::scpi(&r, 6).parse().unwrap();
        let (n, _) = app.main_parts();
        let decimals = n.split('.').nth(1).map_or(0, str::len) as i32;
        let resolution = 10f64.powi(-decimals) * prefix(&app);
        assert!((shown_value(&app) - scpi).abs() <= resolution / 2.0 * (1.0 + 1e-9), "{v}: screen {n} vs SCPI {scpi}");
    }
}

#[test]
fn every_range_reads_to_its_resolution() {
    use opendm858_dmm::{Function as F, Rate};
    let read = |f: F, i: u8, v: f64, rate: Rate| {
        super::text::read_parts(Some(&Reading::new(v, f, Range::Index(i), false, 0)), rate)
    };
    let p = |a: &str, b: &str| (a.to_string(), b.to_string());
    // 5.5 digits (Slow): the range's decade over 10^5, the leading place the half digit
    assert_eq!(read(F::Dcv, 0, 0.059_992_7, Rate::Slow), p("  59.993", "mV"));
    assert_eq!(read(F::Dcv, 0, -0.119_999, Rate::Slow), p("-119.999", "mV"));
    assert_eq!(read(F::Dcv, 1, 1.0, Rate::Slow), p(" 1.00000", "V"));
    assert_eq!(read(F::Dcv, 2, -1.234_567, Rate::Slow), p("- 1.2346", "V"));
    assert_eq!(read(F::Dcv, 4, 1000.0, Rate::Slow), p(" 1000.00", "V"));
    assert_eq!(read(F::Acv, 4, 750.0, Rate::Slow), p(" 750.00", "V"));
    assert_eq!(read(F::Dci, 0, 50e-6, Rate::Slow), p("  50.000", "\u{b5}A"));
    assert_eq!(read(F::Dci, 5, 2.5, Rate::Slow), p(" 2.5000", "A"));
    assert_eq!(read(F::Dci, 6, 10.0, Rate::Slow), p(" 10.0000", "A"));
    assert_eq!(read(F::Ohm2, 1, 999.9, Rate::Slow), p(" 0.99990", "k\u{3a9}"));
    assert_eq!(read(F::Ohm2, 6, 4.2e7, Rate::Slow), p(" 42.000", "M\u{3a9}"));
    // 4.5 (Medium, Fast): a place less
    assert_eq!(read(F::Dcv, 0, -0.012_34, Rate::Medium), p("- 12.34", "mV"));
    assert_eq!(read(F::Acv, 4, 750.0, Rate::Fast), p(" 750.0", "V"));
    // the fixed ones: continuity and the diode 4.5, capacitance 3.5, the counters 5.5 in significant digits
    assert_eq!(read(F::Cont, 0, 1.3, Rate::Medium), p("    1.3", "\u{3a9}"));
    assert_eq!(read(F::Diode, 0, 0.6123, Rate::Slow), p(" 0.612", "V"));
    assert_eq!(read(F::Cap, 0, 4.7e-10, Rate::Medium), p(" 0.470", "nF"));
    assert_eq!(read(F::Freq, 0, 1234.56, Rate::Medium), p(" 1.23456", "kHz"));
    assert_eq!(read(F::Freq, 0, 999_999.6, Rate::Medium), p(" 1.00000", "MHz"));
    assert_eq!(read(F::Freq, 0, 99.999_996, Rate::Medium), p(" 100.000", "Hz"));
}

/// The block beside the reading: the data sheet's figure in the range's own places while the specification holds,
/// else the reason in a word (docs/accuracy.md).
#[test]
fn the_uncertainty_is_the_data_sheets_and_says_when_it_does_not_hold() {
    use super::text::trust;
    use opendm858_dmm::core::Status;
    use opendm858_dmm::{Function as F, Rate, WarmupState as W};
    use opendm858_hal::dm858::model::Model::{DM858, DM858E};
    let at = |f: F, range: u8, v: f64| Reading::new(v, f, Range::Index(range), false, 0);
    // 64.52 mV on 100 mV at Slow: 23.356 uV, rounded up to the range's tenth of a microvolt
    let t = trust(&at(F::Dcv, 0, 0.06452), Rate::Slow, DM858, W::Settled);
    assert_eq!(t.text(), "\u{b1} 23.4 \u{b5}V | 0.03 % + 0.004 % | 1 year");
    assert_eq!(t.shape, "40.0", "the widest figure of the range, at its overload point");
    assert_eq!(trust(&at(F::Dcv, 0, -0.06452), Rate::Slow, DM858, W::Settled).figure, t.figure, "the sign does not matter");
    // Medium and Fast add counts of their 4.5 digits, and say so; without a temperature sensor nothing is held back
    assert_eq!(trust(&at(F::Dcv, 0, 0.06452), Rate::Medium, DM858, W::Unknown).text(), "\u{b1} 34 \u{b5}V | 0.03 % + 0.004 % | + 1 count | 1 year");
    assert_eq!(trust(&at(F::Dcv, 0, 0.06452), Rate::Fast, DM858E, W::Settled).text(), "\u{b1} 63 \u{b5}V | 0.06 % + 0.004 % | + 2 counts | 1 year");
    // above 500 V the sheet's extra term has its own line, shared with the counts where both apply
    assert_eq!(trust(&at(F::Dcv, 4, 800.0), Rate::Slow, DM858, W::Settled).text(), "\u{b1} 276 mV | 0.03 % + 0.003 % | + 0.02 mV per V over 500 | 1 year");
    assert_eq!(trust(&at(F::Dcv, 4, 800.0), Rate::Medium, DM858, W::Settled).lines[1], "+ 1 count + 0.02 mV/V");
    // the leads on 2-wire, the band on AC, a frequency by its own size
    assert_eq!(trust(&at(F::Ohm2, 1, 470.0), Rate::Slow, DM858, W::Settled).text(), "\u{b1} 0.64 \u{3a9} | 0.05 % + 0.02 % + 0.2 \u{3a9} | 1 year");
    assert_eq!(trust(&at(F::Acv, 2, 5.0), Rate::Slow, DM858, W::Settled).text(), "\u{b1} 20 mV | 0.2 % + 0.1 % | 1 year, 45 Hz to 1 kHz");
    assert_eq!(trust(&at(F::Freq, 0, 1e3), Rate::Slow, DM858, W::Settled).text(), "\u{b1} 0.16 Hz | 0.01 % + 0.003 % | 1 year");
    assert_eq!(trust(&at(F::Period, 0, 1e-3), Rate::Slow, DM858, W::Settled).text(), "\u{b1} 0.16 \u{b5}s | 0.01 % + 0.003 % | 1 year");
    // what stops the specification from holding, as a word in the figure's place
    assert_eq!(trust(&at(F::Dcv, 0, 0.06452), Rate::Slow, DM858, W::Warming).text(), "Warming up | 0.03 % + 0.004 % | 1 year");
    let mut r = at(F::Dcv, 0, 0.06452);
    r.status = Status::UNCAL;
    assert_eq!(trust(&r, Rate::Slow, DM858, W::Settled).why, "Uncalibrated");
    r.status = Status::EXTRAPOLATED;
    assert_eq!(trust(&r, Rate::Slow, DM858, W::Settled).why, "Extrapolated");
    assert_eq!(trust(&Reading::new(1.0, F::Dcv, Range::Index(0), true, 0), Rate::Slow, DM858, W::Settled).text(), "Overload");
    // what the sheet leaves out
    assert_eq!(trust(&at(F::Sensor, 0, 23.5), Rate::Slow, DM858, W::Settled).text(), "No spec | set by the sensor");
    assert_eq!(trust(&at(F::Cap, 3, 0.47e-6), Rate::Slow, DM858, W::Settled).text(), "Needs REL | specified with REL on");
    assert_eq!(trust(&at(F::Acv, 2, 0.2), Rate::Slow, DM858, W::Settled).text(), "Low input | specified from 5 % of range");
    assert_eq!(trust(&at(F::Dci, 5, 2.0), Rate::Slow, DM858, W::Settled).text(), "No spec | not specified for this range");
    assert_eq!(trust(&at(F::Freq, 0, 5.0), Rate::Slow, DM858, W::Settled).text(), "Out of band | specified 20 Hz to 100 kHz");
    // the app's own: a figure for the reading on show (Medium, no temperature sensor on the PC), nothing before one
    let mut app = App::new();
    app.run(Action::Range(0));
    app.set_input(0.06452);
    app.settle();
    assert_eq!(app.uncertainty().text(), "\u{b1} 34 \u{b5}V | 0.03 % + 0.004 % | + 1 count | 1 year");
}

#[test]
fn the_statistics_read_as_the_read_out_does() {
    // 100 mV at Medium: the statistics in mV, to the hundredth, as the digits
    let mut app = App::new();
    app.run(Action::Range(0));
    app.set_input(0.012_34);
    app.settle();
    let p = app.places().unwrap();
    assert_eq!((p.prefix, p.int, p.dec), ("m", 3, 2));
    let v = app.meter.snapshot().last.unwrap().value;
    assert_eq!(format!("{} mV", p.text(v)), app.main_text(), "a statistic of one reading reads as the read-out");
    assert_eq!(p.text(-0.957_557), "-957.56");
    assert_eq!(p.text(0.050_460_5), "50.46");
    assert_eq!(p.text(-0.000_001), "0.00");
    // the average and the standard deviation: one place more
    assert_eq!((p.finer(0.050_460_6), p.finer(0.000_004_4), p.finer(-0.957_557_4)), ("50.461".into(), "0.004".into(), "-957.557".into()));
    assert_eq!(p.finer(f64::NAN), "---");
    assert_eq!(p.text(1.058_48), "1058.48", "past the range: the integer places it needs");
    assert_eq!(p.text(f64::NAN), "---");
    // an overload on show: still the range's places
    app.set_input(1.0);
    app.settle();
    assert_eq!(app.main_text(), "OL mV", "an overload keeps its range's unit");
    assert_eq!(app.places(), Some(p));
}

#[test]
fn the_sign_and_the_point_keep_their_places_on_a_range() {
    // 100.00 mV: a sign cell, three integer places with the leading zeros blank, two decimals
    let mut app = App::new();
    app.run(Action::Range(0));
    for (v, shown) in [(-0.012_34, "- 12.34"), (0.012_34, "  12.34"), (-0.001_23, "-  1.23"), (0.000_12, "   0.12"),
        (-0.000_001, "   0.00"), (0.1, " 100.00"), (-0.119_99, "-119.99")] {
        app.set_input(v);
        app.settle();
        assert_eq!(app.main_parts(), (shown.to_string(), "mV".to_string()), "{v}");
    }
    assert_eq!(app.main_text(), "-119.99 mV", "the scripts' form has no blank places");
}

#[test]
fn the_range_sets_the_places() {
    let mut app = App::new();
    // 1 V: one integer place, four decimals; the value as measured, not 1000.0 mV
    app.set_input(0.999_999_6);
    app.settle();
    assert_eq!(app.main_parts(), (" 1.0000".to_string(), "V".to_string()));
    app.set_input(-0.999_999_6);
    app.settle();
    assert_eq!(app.main_parts(), ("-1.0000".to_string(), "V".to_string()));
    // 1000 V: four integer places, one decimal
    app.run(Action::Range(4));
    app.set_input(12.345);
    app.settle();
    assert_eq!(app.main_parts(), ("   12.3".to_string(), "V".to_string()));
}

#[test]
fn hold_freezes_the_reading_as_measured() {
    let mut app = App::new();
    app.set_input(1.234_567);
    app.settle();
    press(&mut app, Action::RunHold);
    let held = app.main_text();
    let reading = app.meter.snapshot().last.unwrap().value;
    app.set_input(2.0);
    for _ in 0..20 {
        app.measure();
    }
    assert_eq!(app.main_text(), held);
    assert_eq!(app.meter.snapshot().last.unwrap().value, reading, "the core took no reading while holding");
    assert_eq!(reading, 1.234_567, "the reading as measured, nothing smoothed into it");
}

#[test]
fn min_max_and_average_are_the_core_statistics() {
    let mut app = App::new();
    press(&mut app, Action::Range(2));
    for v in [1.0, 3.0, 2.0] {
        app.set_input(v);
        for _ in 0..5 {
            app.measure();
        }
    }
    for c in [Calculation::Min, Calculation::Max, Calculation::Average] {
        press(&mut app, Action::Calc(c));
        let s = app.meter.statistics();
        let want = match c {
            Calculation::Min => s.min(),
            Calculation::Max => s.max(),
            _ => s.mean(),
        };
        assert_eq!(app.last.as_ref().unwrap().value, want, "{c:?}: the read-out is the core's statistic");
    }
}

#[test]
fn the_range_label_belongs_to_the_reading_on_show() {
    let mut app = App::new();
    app.set_input(0.05);
    app.settle();
    assert_eq!(app.range_label(), "AUTO 100 mV");
    // 5 V: the search runs over the next frames; whatever is on show carries the range it was taken in
    app.set_input(5.0);
    for _ in 0..4 {
        app.measure();
        let r = app.meter.snapshot().last.unwrap();
        let cfg = app.meter.memory().config(r.cfg).unwrap();
        assert_eq!(app.last.as_ref().unwrap().range, Range::Index(cfg.range));
    }
    app.settle();
    assert_eq!(app.range_label(), "AUTO 10 V");
    assert_eq!(app.main_text(), "5.000 V");
}

/// The range table of docs/resolution.md is what the read-out shows: every range of every ranged function, at each
/// rating, so the guide and the code cannot drift apart.
#[test]
fn the_resolution_guide_matches_the_read_out() {
    use opendm858_dmm::{Function as F, Rate};
    use opendm858_hal::dm858::range;
    let guide = include_str!("../../../docs/resolution.md");
    let table = guide.split("<!-- resolution table:").nth(1).expect("the guide's range table");
    let ascii = |s: String| s.replace('\u{3a9}', "Ohm").replace('\u{b5}', "u");
    let functions = [F::Dcv, F::Acv, F::Dci, F::Aci, F::Ohm2, F::Ohm4, F::Cap, F::Cont, F::Diode];
    let mut seen = std::collections::BTreeSet::new();
    for line in table.lines().skip(3).take_while(|l| l.starts_with('|')) {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let f = *functions.iter().find(|f| f.name() == cells[1]).unwrap_or_else(|| panic!("no function: {line}"));
        let (index, fs) = match f {
            F::Cont => (0, 1000.0),
            F::Diode => (0, 2.0),
            _ => (0..range::range_count(f.wire()) as u8)
                .find(|&i| ascii(super::text::full_scale_label(f, i)) == cells[2])
                .map(|i| (i, range::full_scale(f.wire(), i as i8)))
                .unwrap_or_else(|| panic!("no such range: {line}")),
        };
        assert_eq!(cells[2], match f { F::Cont => "1 kOhm", F::Diode => "2 V", _ => cells[2] }, "{line}");
        let show = |rate| {
            let (v, u) = super::text::read_parts(Some(&Reading::new(fs, f, Range::Index(index), false, 0)), rate);
            format!("`{}`", ascii(format!("{} {u}", v.split_whitespace().collect::<String>())))
        };
        assert_eq!((show(Rate::Slow), show(Rate::Medium), show(Rate::Fast)), (cells[3].into(), cells[4].into(), cells[4].into()), "{line}");
        assert!(seen.insert((f.name(), index)), "listed twice: {line}");
    }
    for f in functions {
        for i in 0..range::range_count(f.wire()).max(1) as u8 {
            assert!(seen.contains(&(f.name(), i)), "{} range {i} is not in the guide", f.name());
        }
    }
}
