// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

use opendm858_dmm::{Calculation, Function, Rate};

use super::*;

fn press(app: &mut App, a: Action) {
    app.run(a);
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
fn the_1000_v_range_reads_in_volts() {
    use opendm858_dmm::{Range, Reading};
    let r = Reading::new(230.0, Function::Dcv, Range::Index(4), false, 0);
    assert_eq!(text::read_parts(Some(&r), Rate::Medium), ("230.0".to_string(), "V".to_string()));
    assert_eq!(text::read_parts(Some(&r), Rate::Slow), ("230.00".to_string(), "V".to_string()));
    let r = Reading::new(0.012, Function::Dcv, Range::Index(4), false, 0);
    assert_eq!(text::read_parts(Some(&r), Rate::Slow), ("0.01".to_string(), "V".to_string()));
    // the 10 kOhm range keeps its prefix
    let r = Reading::new(4700.0, Function::Ohm2, Range::Index(2), false, 0);
    assert_eq!(text::read_parts(Some(&r), Rate::Slow).1, "kΩ");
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
fn the_value_font_size_is_a_setting() {
    let mut app = App::new();
    assert_eq!(app.value_font, ValueFont::Mega);
    press(&mut app, Action::ValueFontDropdown);
    assert!(app.list_open(ListKind::ValueSize));
    press(&mut app, Action::ValueFontSet(ValueFont::Big));
    assert_eq!(app.value_font, ValueFont::Big);
    assert!(!app.list_open(ListKind::ValueSize));
    assert_eq!(app.toast, "Value size: Big");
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
    let before = app.frames;
    press(&mut app, Action::Single);
    assert!(app.meter.is_holding());
    let held = app.frames;
    press(&mut app, Action::RunHold);
    assert!(!app.meter.is_holding());
    assert_eq!(held, before + 1);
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
    let mut app = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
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
    let again = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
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
    // on by default: the web page may use the meter until it is switched off
    let mut app = App::new();
    assert!(app.remote_on);
    press(&mut app, Action::RemoteToggle);
    assert!(!app.remote_on);
    press(&mut app, Action::RemoteToggle);
    assert!(app.remote_on);
    assert!(app.toast.contains("Remote control: on"));
    // the setting is kept through the state file
    let path = std::env::temp_dir().join(format!("opendm858-remote-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
    press(&mut app, Action::RemoteToggle);
    let again = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    assert!(!again.remote_on, "switched off, it stays off");
}

#[test]
fn the_settings_survive_a_restart_only_through_a_state_file() {
    let path = std::env::temp_dir().join(format!("opendm858-state-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
    press(&mut app, Action::Function(Function::Acv));
    press(&mut app, Action::Theme(ThemeId::Light));
    let again = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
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
    press(&mut app, Action::ValueFontDropdown);
    assert_eq!(app.overlay_words(), "menu:display list:size");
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
fn the_value_drops_its_leading_zeros() {
    use super::text::no_leading_zeros;
    assert_eq!(no_leading_zeros("002.50"), "2.50");
    assert_eq!(no_leading_zeros("-000.123"), "-0.123");
    assert_eq!(no_leading_zeros("100.00"), "100.00");
    assert_eq!(no_leading_zeros("010.000"), "10.000");
    assert_eq!(no_leading_zeros("000"), "0");
}

#[test]
fn the_thr_list_is_sorted_unique_and_takes_the_one_set_by_hand() {
    use super::{cont_threshold_list, ohm_text};
    assert_eq!(cont_threshold_list(10.0), vec![1.0, 10.0, 100.0, 1000.0]);
    assert_eq!(cont_threshold_list(25.0), vec![1.0, 10.0, 25.0, 100.0, 1000.0]);
    assert_eq!(ohm_text(1000.0), "1 k\u{3a9}");
    assert_eq!(ohm_text(2.5), "2.5 \u{3a9}");
}

#[test]
fn a_quick_touch_stops_beeping_when_its_hold_ends_without_a_new_reading() {
    use opendm858_dmm::Function;
    let mut app = App::new();
    press(&mut app, Action::Function(Function::Cont));
    // the probes apart (the simulator starts at a short)
    app.set_input(1e9);
    app.measure();
    let t = std::time::Instant::now();
    // a touch, then the probes apart: the hold of the touch runs
    app.cont_sample(0.3, false, t);
    app.cont_sample(f64::INFINITY, true, t + std::time::Duration::from_millis(10));
    app.update_continuity_beep();
    assert!(app.cont_beep_output, "the hold beeps");
    // the hold over and no new reading: a measure() without one still ends the beep
    app.cont_until = Some(std::time::Instant::now() - std::time::Duration::from_millis(1));
    app.measure();
    assert!(!app.cont_beep_output, "the beep ends with its hold");
}

#[test]
fn a_popular_ntc_from_the_list_reads_its_ohms_as_temperature() {
    use opendm858_hal::dm858::sensor::{SensorType, NTC_PRESETS};
    let mut app = App::new();
    press(&mut app, Action::Function(Function::Sensor));
    press(&mut app, Action::SensorTypeDropdown);
    press(&mut app, Action::NtcPreset(1));
    assert_eq!(app.meter.settings().sensor_type, SensorType::Thermistor);
    assert_eq!(app.meter.settings().ntc, NTC_PRESETS[1].params);
    assert_eq!(app.range_label(), "NTC 103AT-2");
    assert!(app.toast.contains("Semitec"), "{}", app.toast);
    // 10 kOhm on the input: its 25 °C
    app.set_input(10_000.0);
    for _ in 0..5 {
        app.measure();
    }
    let r = app.last.unwrap();
    assert!((r.value - 25.0).abs() < 0.05, "{}", r.value);
    assert_eq!(app.meter.sensor_input(), Some(10_000.0));
    // its own: R25 and B typed on the Sensor settings page
    press(&mut app, Action::NtcPreset(255));
    assert_eq!(app.screen, Screen::Functions);
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::NtcR25));
    press(&mut app, Action::KbClear);
    for c in "2.252k".chars() {
        press(&mut app, Action::KbInput(c));
    }
    press(&mut app, Action::KbOk);
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::NtcBeta));
    press(&mut app, Action::KbClear);
    for c in "3891".chars() {
        press(&mut app, Action::KbInput(c));
    }
    press(&mut app, Action::KbOk);
    assert_eq!(app.range_label(), "NTC 2.252k/3891");
    assert_eq!(app.overlay_words(), "none");
    // out of its band the keyboard stays and says why
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::NtcBeta));
    press(&mut app, Action::KbClear);
    press(&mut app, Action::KbInput('5'));
    press(&mut app, Action::KbOk);
    assert_eq!(app.overlay_words(), "keyboard");
    assert!(app.toast.contains("1000"));
}

#[test]
fn the_1n4148_is_calibrated_at_a_known_temperature() {
    use opendm858_hal::dm858::sensor::SensorType;
    let mut app = App::new();
    press(&mut app, Action::Function(Function::Sensor));
    press(&mut app, Action::SensorTypeSet(SensorType::Diode));
    assert_eq!(app.range_label(), "1N4148");
    assert!(app.toast.contains("calibrate"));
    app.set_input(0.6400);
    for _ in 0..5 {
        app.measure();
    }
    // the default line: 0.620 V at 25 °C, -2 mV/K - 0.640 V reads 15 °C
    assert!((app.last.unwrap().value - 15.0).abs() < 0.05);
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::DiodeCal));
    press(&mut app, Action::KbClear);
    for c in "22.5".chars() {
        press(&mut app, Action::KbInput(c));
    }
    press(&mut app, Action::KbOk);
    assert!(app.toast.starts_with("Calibrated"), "{}", app.toast);
    let d = app.meter.settings().diode;
    assert_eq!((d.vf_uv, d.tref_mc), (640_000, 22_500));
    for _ in 0..5 {
        app.measure();
    }
    assert!((app.last.unwrap().value - 22.5).abs() < 0.05);
}

#[test]
fn the_sensor_characteristics_survive_a_restart() {
    use opendm858_hal::dm858::sensor::{DiodeParams, NtcParams, SensorType};
    let path = std::env::temp_dir().join(format!("opendm858-sensor-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
    press(&mut app, Action::Function(Function::Sensor));
    press(&mut app, Action::SensorTypeSet(SensorType::Diode));
    app.set_sensor_params(
        Some(NtcParams { r25_ohm: 47_000, beta_k: 4050 }),
        Some(DiodeParams { vf_uv: 612_300, tc_uv: -2_100, tref_mc: 21_000 }),
    );
    let again = App::start(Front::sim_default(), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    let s = again.meter.settings();
    assert_eq!(s.sensor_type, SensorType::Diode);
    assert_eq!(s.ntc, NtcParams { r25_ohm: 47_000, beta_k: 4050 });
    assert_eq!(s.diode, DiodeParams { vf_uv: 612_300, tc_uv: -2_100, tref_mc: 21_000 });
}

#[test]
fn a_toast_goes_by_itself_after_three_seconds() {
    let mut app = App::new();
    app.clock = Clock::sim(std::time::Duration::from_millis(100));
    app.toast = "something to say".into();
    for _ in 0..29 {
        app.measure();
    }
    assert_eq!(app.toast, "something to say", "still up before 3 s");
    for _ in 0..3 {
        app.measure();
    }
    assert!(app.toast.is_empty(), "gone after 3 s");
    // a new text starts its own 3 s
    app.toast = "another".into();
    for _ in 0..10 {
        app.measure();
    }
    assert_eq!(app.toast, "another");
}
