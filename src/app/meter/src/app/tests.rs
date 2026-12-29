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
fn a_change_to_the_network_waits_for_apply() {
    use crate::net::NetMode;
    let mut app = App::new();
    assert_eq!(app.network.config.mode, NetMode::Dhcp);
    assert!(!app.settings_pending());
    press(&mut app, Action::NetModeSet(NetMode::Static));
    assert_eq!(app.network.config.mode, NetMode::Static);
    assert!(app.settings_pending(), "set, not applied");
    // DISCARD: as it was last applied
    press(&mut app, Action::NetDiscard);
    assert_eq!((app.network.config.mode, app.settings_pending()), (NetMode::Dhcp, false));
    // APPLY: kept (the simulated front end touches nothing of the machine it runs on)
    press(&mut app, Action::NetModeSet(NetMode::Static));
    press(&mut app, Action::NetSshToggle);
    press(&mut app, Action::NetApply);
    assert_eq!(
        (app.network.applied.mode, app.network.applied.ssh_enabled, app.settings_pending()),
        (NetMode::Static, false, false)
    );
    assert!(app.toast.contains("applies nothing"), "{}", app.toast);
}

#[test]
fn the_caret_blinks_in_time_and_stands_still_after_a_key() {
    // a measurement every 100 ms on the simulated clock
    let mut app = App::start(
        CoreMeter::stepped(Profile::Ideal, SIM_INPUT),
        None,
        crate::app::Clock::sim(std::time::Duration::from_millis(100)),
    );
    app.run(Action::KbOpen(crate::keyboard::KbTarget::Gw));
    let on_after = |app: &mut App, n: usize| {
        for _ in 0..n {
            app.measure();
        }
        app.caret_on()
    };
    // (`run` takes a measurement of its own: 100 ms after the keyboard opened)
    assert!(app.caret_on());
    assert!(on_after(&mut app, 4), "500 ms: still on");
    assert!(!on_after(&mut app, 1), "600 ms: off");
    assert!(!on_after(&mut app, 4), "1000 ms: off");
    assert!(on_after(&mut app, 1), "1100 ms: on again");
    assert!(!on_after(&mut app, 5), "1600 ms: off");
    app.run(Action::KbInput('1'));
    assert!(app.caret_on(), "a key: shown at once");
    assert!(on_after(&mut app, 4), "500 ms after the key: still on");
}

#[test]
fn the_keyboard_types_an_ip_address() {
    let mut app = App::new();
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Gw));
    assert!(app.keyboard().is_some());
    // the first key replaces what stood there
    for c in "10.0.0.1".chars() {
        press(&mut app, Action::KbInput(c));
    }
    press(&mut app, Action::KbOk);
    assert_eq!(app.network.config.gw, "10.0.0.1");
    assert!(app.keyboard().is_none());
    // what is no address keeps the keyboard open, and it says what one is
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Ip));
    press(&mut app, Action::KbInput('9'));
    press(&mut app, Action::KbOk);
    assert_eq!(app.keyboard().map(|k| k.error.as_str()), Some("four numbers from 0 to 255"));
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

/// Frequency and period count for 400 ms whatever the rate, as the rate button says; a program's aperture shows there
/// too. The rate is back with the next function.
#[test]
fn the_counters_say_their_own_gate() {
    let mut app = App::new();
    press(&mut app, Action::RateSet(Rate::Fast));
    press(&mut app, Action::Key(Function::Freq));
    assert_eq!(app.meter.rate_in_force(), Rate::Slow);
    assert_eq!(app.meter.snapshot().setup.rate_in_force(), Rate::Slow);
    {
        use opendm858_dmm::scpi::{Change, Instrument};
        super::Remote { app: &mut app, frame: None }.apply(Change::Gate(Rate::Medium)).unwrap();
    }
    assert_eq!((app.meter.rate_in_force(), app.meter.settings().rate), (Rate::Medium, Rate::Fast));
    press(&mut app, Action::CounterSwap);
    assert_eq!(app.meter.rate_in_force(), Rate::Slow);
    press(&mut app, Action::Key(Function::Dcv));
    assert_eq!(app.meter.rate_in_force(), Rate::Fast);
    press(&mut app, Action::Key(Function::Cont));
    assert_eq!(app.meter.rate_in_force(), Rate::Fast, "fixed by the manual");
}

#[test]
fn math_is_refused_in_auto_and_for_current_db() {
    let mut app = App::new();
    press(&mut app, Action::Calc(Calculation::Max));
    assert_eq!(app.toast, "math is off in AUTO range");
    // (but REL, a lens on the readings whatever their range)
    press(&mut app, Action::Rel);
    assert!(app.meter.rel());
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

/// In Hold no other reading comes: a setting of another function leaves the one on show, one of its own takes it away.
#[test]
fn a_held_reading_goes_with_a_setting_of_its_own_alone() {
    use opendm858_dmm::{core::sensor::SensorParams, settings::TempUnit};
    use opendm858_hal::dm858::sensor::SensorType;
    let mut app = App::new();
    press(&mut app, Action::RunHold);
    let held = app.main_text();
    let r0 = |r| SensorParams { rtd_r0: r, ..SensorParams::default() };
    press(&mut app, Action::SensorTypeSet(SensorType::Rtd));
    press(&mut app, Action::TempUnitSet(TempUnit::F));
    app.meter.set_sensor_params(r0(500.0));
    app.meter.set_user_curve(None);
    app.measure();
    assert_eq!((app.main_text(), app.last.is_some()), (held, true), "DC volts have no part in them");
    type Change = (&'static str, fn(&mut App));
    let changes: [Change; 3] = [
        ("its unit", |a| a.run(Action::TempUnitSet(TempUnit::K))),
        ("its type", |a| a.run(Action::SensorTypeSet(SensorType::Thermistor))),
        ("its R0", |a| a.meter.set_sensor_params(SensorParams { rtd_r0: 1000.0, ..a.meter.sensor_params() })),
    ];
    for (what, change) in changes {
        let mut app = App::new();
        app.meter.set_sensor_params(r0(100.0));
        press(&mut app, Action::SensorTypeSet(SensorType::Rtd));
        press(&mut app, Action::Function(Function::Sensor));
        press(&mut app, Action::RunHold);
        assert!(app.last.is_some(), "{what}");
        change(&mut app);
        app.measure();
        assert!(app.last.is_none(), "{what}: {}", app.main_text());
        press(&mut app, Action::RunHold);
        assert!(app.last.is_some(), "{what}: running again");
    }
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
fn the_users_setup_stays_with_the_main_read_out_across_a_swap_and_a_simulator() {
    use opendm858_dmm::core::limits::Limits;
    let mut app = App::new();
    app.meter.set_limits(Limits { on: true, lo: -1.0, hi: 2.0 });
    app.meter.set_continuity(50.0);
    app.meter.set_db_ref(-3.0);
    app.meter.set_dbm_ohm(50.0);
    let setup = app.meter.user_setup();
    press(&mut app, Action::Second(Some(Function::Acv)));
    press(&mut app, Action::Swap);
    assert_eq!(app.meter.user_setup(), setup, "the 2ND core took over the main read-out's setup");
    app.use_simulator(opendm858_hal::dm858::sim::Profile::Dm858);
    assert_eq!(app.meter.user_setup(), setup, "a new simulator too");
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
fn a_key_without_a_function_says_so() {
    let mut app = App::new();
    press(&mut app, Action::NoFunction("SAVE"));
    assert_eq!(app.toast, "SAVE has no function here");
}

#[test]
fn a_continuity_threshold_shows_as_it_was_typed_and_survives_a_restart() {
    let path = std::env::temp_dir().join(format!("opendm858-threshold-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let start = || App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let mut app = start();
    press(&mut app, Action::Function(Function::Cont));
    // (typed in the unit on show)
    for (typed, label) in [("12.5", "12.5Ω"), ("123.456", "123Ω"), ("0.25", "250mΩ"), ("0", "0Ω"), ("1000", "1kΩ")]
    {
        type_in(&mut app, crate::keyboard::KbTarget::ContThreshold, typed);
        assert_eq!(app.range_label(), format!("THR {label}"));
        assert_eq!(start().range_label(), format!("THR {label}"), "after a restart");
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn beeper_toggles_its_state() {
    let mut app = App::new();
    assert!(app.beeper, "on until it is switched off");
    press(&mut app, Action::Beeper);
    assert!(!app.beeper);
    press(&mut app, Action::Beeper);
    assert!(app.beeper);
}

#[test]
fn wifi_settings_type_and_survive_a_restart_once_applied() {
    let path = std::env::temp_dir().join(format!("opendm858-wifi-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let start = || App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let mut app = start();
    press(&mut app, Action::WifiToggle);
    assert!(app.network.config.wifi_on);
    type_in(&mut app, crate::keyboard::KbTarget::WifiSsid, "Lab-2G");
    assert_eq!(app.network.config.wifi_ssid, "Lab-2G");
    type_in(&mut app, crate::keyboard::KbTarget::WifiPsk, "secret123");
    assert_eq!(app.network.config.wifi_psk, "secret123");
    // not applied: a restart has the network as it was
    let again = start();
    assert!(!again.network.config.wifi_on && again.network.config.wifi_ssid.is_empty());
    press(&mut app, Action::NetApply);
    let again = start();
    let _ = std::fs::remove_file(&path);
    assert!(again.network.config.wifi_on);
    assert_eq!(again.network.config.wifi_ssid, "Lab-2G");
    assert_eq!(again.network.config.wifi_psk, "secret123");
}

#[test]
fn a_network_of_the_page_is_the_one_to_join() {
    // joined to Lab-2G over a pinned link, so the page's scan is the simulated one and answers at once (a real scan
    // on this machine would answer when it pleases)
    let mut app = App::new();
    app.network.pin(None, Some(("Lab-2G", "192.0.2.11", Some(-60))));
    app.network.config.wifi_psk = "secret123".into();
    press(&mut app, Action::SettingsOpen(Page::sub(crate::app::settings::Sub::Wifi)));
    assert_eq!(app.overlay_words(), "settings:network/wifi");
    assert_eq!(app.network.wifi_networks, crate::net::fake_networks());
    // another network: its own password is another one; Wi-Fi goes on; the page stays, its password on it
    press(&mut app, Action::WifiSsidSet(3));
    assert_eq!(
        (app.network.config.wifi_ssid.as_str(), app.network.config.wifi_psk.as_str(), app.network.config.wifi_on),
        ("Home", "", true)
    );
    assert_eq!(app.overlay_words(), "settings:network/wifi");
    // typed by hand the same way
    type_in(&mut app, crate::keyboard::KbTarget::WifiSsid, "hidden-net");
    assert_eq!(
        (app.network.config.wifi_ssid.as_str(), app.overlay_words().as_str()),
        ("hidden-net", "settings:network/wifi")
    );
}

#[test]
fn forget_and_reset_wait_for_a_second_tap() {
    use crate::app::Armed;
    let mut app = clocked();
    app.network.config.wifi_on = true;
    app.network.config.wifi_ssid = "lab-net".into();
    app.network.config.wifi_psk = "secret123".into();
    press(&mut app, Action::WifiForget);
    assert!(app.is_armed(Armed::Forget) && app.network.config.wifi_on, "armed, nothing done");
    press(&mut app, Action::WifiForget);
    assert!(
        !app.network.config.wifi_on
            && app.network.config.wifi_ssid.is_empty()
            && app.network.config.wifi_psk.is_empty()
    );
    assert!(!app.settings_pending(), "applied at once");
    // RESET: everything as a new install has it, the network too
    press(&mut app, Action::Theme(ThemeId::Light));
    press(&mut app, Action::DimAfter(5));
    press(&mut app, Action::NetModeSet(crate::net::NetMode::Static));
    press(&mut app, Action::SettingsReset);
    assert_eq!(app.theme_id, ThemeId::Light, "armed only");
    // three seconds later it has let go
    for _ in 0..31 {
        app.measure();
    }
    press(&mut app, Action::SettingsReset);
    assert_eq!(app.theme_id, ThemeId::Light);
    press(&mut app, Action::SettingsReset);
    assert_eq!(
        (app.theme_id, app.dim_after, app.network.config.mode),
        (ThemeId::default(), 0, crate::net::NetMode::Dhcp)
    );
    assert!(!app.settings_pending());
}

#[test]
fn a_screen_left_alone_dims_and_a_touch_only_wakes_it() {
    let mut app = clocked();
    press(&mut app, Action::DimAfter(1));
    for _ in 0..590 {
        app.measure();
    }
    assert!(!app.dimmed, "not yet a minute");
    for _ in 0..20 {
        app.measure();
    }
    assert!(app.dimmed);
    // the first touch wakes it, and is no more than that
    assert!(app.touched());
    assert!(!app.dimmed && !app.touched());
    // a key wakes it and acts
    for _ in 0..610 {
        app.measure();
    }
    assert!(app.dimmed);
    press(&mut app, Action::Function(Function::Acv));
    assert!(!app.dimmed && app.meter.settings().function == Function::Acv);
    // never while the keyboard is open
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Gw));
    for _ in 0..1300 {
        app.measure();
    }
    assert!(!app.dimmed);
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
    // backups are refused, as Files refuses them, and so is the boot image without its loader
    for name in ["dm858-p10-stock-recovery.img", "opendm858-boot.img"] {
        let file = dir.join(name);
        std::fs::write(&file, b"x").unwrap();
        assert!(app.install_from(file.to_str().unwrap()).is_err());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_control_names_the_address_the_meter_has() {
    let mut app = App::new();
    app.network.pin(Some("10.0.0.7"), None);
    assert_eq!(app.network.config.mode, crate::net::NetMode::Dhcp, "the settings' address is only Static's template");
    press(&mut app, Action::RemoteToggle);
    assert_eq!(app.toast, "Remote control: on - http://10.0.0.7/ (no password)");
    press(&mut app, Action::RemoteToggle);
    app.network.pin(None, None);
    press(&mut app, Action::RemoteToggle);
    assert_eq!(app.toast, "Remote control: on - no network");
}

#[test]
fn remote_control_toggles_and_survives_a_restart() {
    let mut app = App::new();
    press(&mut app, Action::RemoteToggle);
    assert!(app.remote_access.control);
    assert!(app.toast.contains("Remote control: on"));
    press(&mut app, Action::RemoteToggle);
    assert!(!app.remote_access.control);
    // the setting is kept through the state file
    let path = std::env::temp_dir().join(format!("opendm858-remote-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    press(&mut app, Action::RemoteToggle);
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    assert!(again.remote_access.control);
}

#[test]
fn a_switch_in_the_settings_file_reads_one_way_whatever_its_word() {
    let path = std::env::temp_dir().join(format!("opendm858-switch-test-{}.txt", std::process::id()));
    std::fs::write(&path, "beeper=0\nbar=No\nscpi=1\nmdns=TRUE\nupdate_check=maybe\nremote=yes\n").unwrap();
    let app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    assert!(!app.beeper, "0 is off, not \"anything but off\"");
    assert!(!app.bar_on && app.programs.on && app.programs.mdns.on && app.remote_access.control);
    assert!(app.ota.at_start, "a word that is no switch leaves the setting as it was");
}

#[test]
fn the_settings_survive_a_restart_only_through_a_state_file() {
    let path = std::env::temp_dir().join(format!("opendm858-state-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    press(&mut app, Action::Function(Function::DcPower));
    press(&mut app, Action::Sense);
    press(&mut app, Action::Function(Function::Acv));
    press(&mut app, Action::Theme(ThemeId::Light));
    press(&mut app, Action::Beeper);
    press(&mut app, Action::BrightnessSet(0));
    type_in(&mut app, crate::keyboard::KbTarget::UtcOffset, "-5:30");
    press(&mut app, Action::InputZSet(opendm858_dmm::InputZ::High));
    assert!(!app.warmup.checks, "off as it starts");
    press(&mut app, Action::WarmupChecksToggle);
    type_signed(&mut app, crate::keyboard::KbTarget::DbRef, "3.5");
    type_in(&mut app, crate::keyboard::KbTarget::DbmOhm, "50");
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    let _ = std::fs::remove_file(&path);
    assert_eq!(again.meter.settings().function, Function::Acv);
    assert_eq!(again.meter.settings().input_z, opendm858_dmm::InputZ::High);
    assert!(again.meter.settings().power_sense, "DC power's volts at the load");
    assert_eq!(again.theme_id, ThemeId::Light);
    assert_eq!((again.beeper, again.utc_offset_min, again.warmup.checks), (false, -330, true));
    assert_eq!(again.brightness, 0, "the slider's lowest");
    assert_eq!((again.meter.db_ref(), again.meter.dbm_ohm()), (-3.5, 50.0));
    // without a state file nothing is read back
    let fresh = App::new();
    assert_eq!(fresh.meter.settings().function, Function::Dcv);
    assert_eq!(fresh.theme_id, ThemeId::default());
    assert!(!fresh.warmup.checks);
}

/// DC volts shows the input impedance in effect on the range running: the divider's 10 MOhm on 100 mV and 1 V, more
/// than 10 GOhm there with it off, 11.2 MOhm from 10 V up whatever the setting. Other functions show none.
#[test]
fn dc_volts_shows_the_input_impedance_in_effect() {
    use opendm858_dmm::InputZ;
    let mut app = App::new();
    let shown = |app: &mut App, range: u8| {
        press(app, Action::Range(range));
        app.input_line().map(|(z, _)| z)
    };
    assert_eq!(shown(&mut app, 0).as_deref(), Some("Input 10 M\u{3a9}"));
    assert_eq!(shown(&mut app, 1).as_deref(), Some("Input 10 M\u{3a9}"));
    press(&mut app, Action::InputZSet(InputZ::High));
    assert_eq!(shown(&mut app, 0).as_deref(), Some("Input >10 G\u{3a9}"));
    assert_eq!(shown(&mut app, 1).as_deref(), Some("Input >10 G\u{3a9}"));
    assert_eq!(shown(&mut app, 2).as_deref(), Some("Input 11.2 M\u{3a9}"), "the divider is the 10 V range's input");
    press(&mut app, Action::Function(Function::Acv));
    assert_eq!(app.input_line(), None);
}

/// DC volts says why a reading is OL when its peaks were, not its value: over the input impedance, when the input's
/// peaks passed the range within it (the core's PEAKS_OVER, with OVERLOAD): mains hum on a high-impedance source, a
/// ripple - where the range's amplifier clips.
#[test]
fn dc_volts_says_why_peaks_over_the_range_are_ol() {
    use opendm858_dmm::core::Status;
    let mut app = App::new();
    app.last = Some(Reading::new(0.05, Function::Dcv, Range::Index(0), false, 0));
    assert_eq!(app.input_line().and_then(|(_, w)| w), None);
    let mut r = Reading::new(0.05, Function::Dcv, Range::Index(0), true, 0);
    r.status.insert(Status::PEAKS_OVER | Status::OVERLOAD);
    app.last = Some(r);
    assert_eq!(app.input_line().and_then(|(_, w)| w).as_deref(), Some("Peaks over range"));
    assert_eq!(app.spec().text(), "Overload");
    // AC volts and AC current: a crest AD2 clips - the warning alone, no impedance line
    for f in [Function::Aci, Function::Acv] {
        press(&mut app, Action::Function(f));
        app.last = Some(Reading::new(0.05, f, Range::Index(1), false, 0));
        assert_eq!(app.input_line(), None);
        let mut r = Reading::new(0.05, f, Range::Index(1), true, 0);
        r.status.insert(Status::PEAKS_OVER | Status::OVERLOAD);
        app.last = Some(r);
        assert_eq!(app.input_line(), Some((String::new(), Some("Peaks over range".into()))));
    }
    // ... and an input that does not stay where it is
    let mut r = Reading::new(0.5, Function::Acv, Range::Index(1), true, 0);
    r.status.insert(Status::UNSTEADY | Status::OVERLOAD);
    app.last = Some(r);
    assert_eq!(app.spec().text(), "Unsteady input | it changes below 20 Hz");
}

/// Too much current for the range set by hand: an overload that says how much flows, once the front end has gone to a
/// range that takes it; the range on show stays the one set. Over 7 A the time left, in DC current as in DC power.
#[test]
fn too_much_current_says_how_much_flows() {
    let clock = Clock::sim(std::time::Duration::from_millis(100));
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), None, clock);
    let line = |app: &mut App, amps: f64, frames: usize| {
        app.set_power_input(5.0, amps);
        for _ in 0..frames {
            app.measure();
        }
        app.input_line().and_then(|(_, w)| w)
    };
    press(&mut app, Action::Function(Function::Dci));
    press(&mut app, Action::Range(3));
    assert_eq!(line(&mut app, 0.1, 20), None);
    assert_eq!(line(&mut app, 0.15, 40).as_deref(), Some("Too much current: 150 mA"));
    assert!(crate::app::is_overload(&app.main_parts().0) && app.meter.snapshot().range == 3);
    assert_eq!(line(&mut app, -2.0, 20).as_deref(), Some("Too much current: 2.00 A"));
    assert_eq!(line(&mut app, 0.1, 20), None);
    assert!(!crate::app::is_overload(&app.main_parts().0));
    press(&mut app, Action::Range(6));
    assert_eq!(line(&mut app, 7.0, 50), None);
    assert_eq!(line(&mut app, 8.0, 100).as_deref(), Some("Over 7 A: switch off in 21 s"));
    assert_eq!(line(&mut app, 8.0, 300).as_deref(), Some("Over 7 A: switch off now"));
    press(&mut app, Action::Function(Function::DcPower));
    assert_eq!(line(&mut app, 8.0, 100), None);
    let t = app.power_text().unwrap();
    assert!(t.why.starts_with("Over 7 A: switch off") && t.means.is_empty() && t.amps.0.starts_with('8'), "{t:?}");
}

/// The counters' range is the input's volts, their reading hertz or seconds: one that is OL for its input says so, and
/// shows nothing that came with the count.
#[test]
fn the_counters_say_their_input_is_over_the_range() {
    use opendm858_dmm::core::Status;
    let mut app = App::new();
    for function in [Function::Freq, Function::Period] {
        press(&mut app, Action::Function(function));
        app.last = Some(Reading::new(50.0, function, Range::Index(0), false, 0));
        assert_eq!(app.input_line(), None);
        let mut r = Reading::new(50.0, function, Range::Index(0), true, 0);
        r.status.insert(Status::PEAKS_OVER | Status::OVERLOAD);
        r.duty_pct = Some(50.0);
        app.last = Some(r);
        assert_eq!(app.input_line(), Some((String::new(), Some("Peaks over range".into()))));
        assert_eq!(app.spec().text(), "Overload");
        let came = app.counter_text().unwrap();
        assert_eq!((came.other.as_str(), came.duty, came.width), ("---", None, None));
    }
}

/// A frequency or period at a power of ten: its point and its prefix do not move with every reading, nor do those of
/// the figures beside it.
#[test]
fn the_point_stays_when_a_counter_s_value_is_at_a_power_of_ten() {
    let mut app = App::new();
    let read = |app: &mut App, v: f64| {
        app.set_input(v);
        app.settle();
        app.settle();
        app.main_text()
    };
    press(&mut app, Action::Function(Function::Freq));
    let shown = [99_999.9, 100_000.0, 99_999.9, 100_000.2, 99_999.4, 95_000.4].map(|v| read(&mut app, v));
    assert_eq!(shown, ["99.9999 kHz", "100.000 kHz", "100.000 kHz", "100.000 kHz", "99.999 kHz", "95.000 kHz"]);
    assert_eq!(app.places().map(|p| (p.int, p.dec)), Some((3, 3)), "the statistics' and the chart's too");
    assert_eq!(read(&mut app, 94_999.0), "94.9990 kHz", "it has moved away");
    assert_eq!(read(&mut app, 99_999.9), "99.9999 kHz");
    // the prefix
    let shown = [999.999, 1000.0, 999.999, 960.0, 949.0, 5.0].map(|v| read(&mut app, v));
    assert_eq!(shown, ["999.999 Hz", "1.00000 kHz", "1.00000 kHz", "0.96000 kHz", "949.000 Hz", "5.00000 Hz"]);
    // what stands beside it
    let beside = [99_990.0, 100_010.0].map(|v| {
        read(&mut app, v);
        app.counter_text().unwrap().text()
    });
    assert_eq!(beside[0], "Period 10.001 \u{b5}s | Duty cycle 50.0 % | Pulse width 5.0005 \u{b5}s");
    assert_eq!(beside[1], "Period 9.999 \u{b5}s | Duty cycle 50.0 % | Pulse width 4.9995 \u{b5}s");
    // nothing on the input, then a new one: in its own places
    assert_eq!([0.0, 99_999.9].map(|v| read(&mut app, v)), ["---", "99.9999 kHz"]);
    // the period
    read(&mut app, 100_000.0);
    press(&mut app, Action::Function(Function::Period));
    let shown = [1e-5, 9.99999e-6, 9.4e-6].map(|v| read(&mut app, v));
    assert_eq!(shown, ["10.0000 \u{b5}s", "10.0000 \u{b5}s", "9.40000 \u{b5}s"]);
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
    press(&mut app, Action::SettingsToggle);
    press(&mut app, Action::SettingsOpen(Page::sub(crate::app::settings::Sub::Hardware)));
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::LimitLo));
    assert_eq!(app.overlay_words(), "settings:about/hardware keyboard");
    press(&mut app, Action::Back);
    assert_eq!(app.overlay_words(), "settings:about/hardware");
    // a page goes back to its section, the section closes
    press(&mut app, Action::Back);
    assert_eq!(app.overlay_words(), "settings:about");
    press(&mut app, Action::Back);
    assert_eq!(app.overlay_words(), "none");
    // and they open again on the section shown last
    press(&mut app, Action::SettingsToggle);
    assert_eq!(app.overlay_words(), "settings:about");
}

#[test]
fn closing_the_settings_closes_what_was_open_over_them() {
    let mut app = App::new();
    press(&mut app, Action::SettingsOpen(Page::section(SettingsSection::Display)));
    press(&mut app, Action::ThemeDropdown);
    assert_eq!(app.overlay_words(), "settings:display list:theme");
    press(&mut app, Action::SettingsToggle);
    assert_eq!(app.overlay_words(), "none");
}

#[test]
fn a_list_replaces_its_sibling_and_the_settings_replace_a_rail_list() {
    let mut app = App::new();
    press(&mut app, Action::RangeDropdown);
    press(&mut app, Action::RateDropdown);
    assert_eq!(app.overlay_words(), "list:rate");
    // the panel's Display key opens the settings: the rate list must not stay under them and take their taps
    press(&mut app, Action::SettingsOpen(Page::section(SettingsSection::Display)));
    assert_eq!(app.overlay_words(), "settings:display");
    press(&mut app, Action::ThemeDropdown);
    press(&mut app, Action::ValueFaceDropdown);
    assert_eq!(app.overlay_words(), "settings:display list:face");
    press(&mut app, Action::Dismiss);
    assert_eq!(app.overlay_words(), "settings:display");
    // Dismiss is for lists: it leaves the settings alone
    press(&mut app, Action::Dismiss);
    assert_eq!(app.overlay_words(), "settings:display");
    // the sensor types: over the settings too
    press(&mut app, Action::SensorTypeDropdown);
    assert_eq!(app.overlay_words(), "settings:display list:sensor");
}

#[test]
fn the_boot_choice_is_not_switched_from_a_pc() {
    // it writes the eMMC's loader area: on a PC /dev/mmcblk0 may be a card in a reader
    let mut app = App::new();
    let before = app.boot_default;
    press(&mut app, Action::BootDefaultSet(!before));
    assert_eq!(app.boot_default, before);
    assert!(app.toast.contains("only on the meter"), "{}", app.toast);
}

#[test]
fn reboot_restarts_only_a_meter() {
    // the simulated front end runs on a PC: RESTART, confirmed, says so and restarts nothing
    let mut app = App::new();
    press(&mut app, Action::PowerRestart);
    press(&mut app, Action::PowerRestart);
    assert!(app.toast.contains("only on the meter"), "{}", app.toast);
}

#[test]
fn pressing_the_current_function_again_keeps_the_trend() {
    let mut app = App::start(
        CoreMeter::stepped(Profile::Ideal, SIM_INPUT),
        None,
        crate::app::Clock::sim(std::time::Duration::from_millis(100)),
    );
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
    // the section's CLEAR: the trend's numbers and MIN/MAX/AVERAGE are one set of statistics to the user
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
    let mut app = App::start(
        CoreMeter::stepped(Profile::Ideal, SIM_INPUT),
        None,
        crate::app::Clock::sim(std::time::Duration::from_millis(100)),
    );
    app.set_input(0.05);
    for _ in 0..30 {
        app.measure();
    }
    // 12 s by a pinch, a cursor by a tap, the values magnified by two fingers
    let made = |app: &mut App| {
        press(app, Action::TrendZoom { seconds: 12.0, x: 400, width: 858 });
        press(app, Action::TrendTap { x: 400, width: 858 });
        press(app, Action::TrendValueZoom { zoom: 3.0 });
        assert!(app.trend.is_paused() && app.trend.cursors[0].is_some());
        assert_eq!((app.trend.span_label().as_str(), app.trend.zoom_y), ("12 s", 3.0));
    };
    made(&mut app);
    // a range keeps the readings, and so the view
    press(&mut app, Action::Range(1));
    assert!(app.trend.is_paused() && app.trend.cursors[0].is_some());
    assert_eq!((app.trend.span_label().as_str(), app.trend.zoom_y), ("12 s", 3.0));
    // another function starts them over
    press(&mut app, Action::Function(Function::Acv));
    assert!(!app.trend.is_paused(), "live again");
    assert_eq!(app.trend.cursors, [None, None]);
    assert_eq!(
        (app.trend.span, app.trend.free, app.trend.zoom_y),
        (TrendSpan::M1, None, 1.0),
        "as before the gestures"
    );
    // so does a clear; a span picked from the list is a setting, and stays
    press(&mut app, Action::TrendSpanSet(TrendSpan::M10));
    made(&mut app);
    press(&mut app, Action::TrendClear);
    assert!(!app.trend.is_paused() && app.trend.cursors == [None, None]);
    assert_eq!(
        (app.trend.span, app.trend.free, app.trend.zoom_y, app.trend.scale),
        (TrendSpan::M10, None, 1.0, TrendScale::Auto)
    );
}

/// A meter on a clock that moves 100 ms a frame from half past nine, as in the scripts.
fn clocked() -> App {
    App::start(
        CoreMeter::stepped(Profile::Ideal, SIM_INPUT),
        None,
        crate::app::Clock::sim(std::time::Duration::from_millis(100)),
    )
}

#[test]
fn a_toast_goes_by_itself_and_an_errors_stays_longer() {
    let mut app = clocked();
    let frames = |app: &mut App, n: usize| (0..n).for_each(|_| app.measure());
    // a word on what was done: three seconds
    press(&mut app, Action::TrendClear);
    assert_eq!(app.toast, "statistics cleared");
    frames(&mut app, 25);
    assert_eq!(app.toast, "statistics cleared", "still there after 2.5 s");
    frames(&mut app, 6);
    assert_eq!(app.toast, "", "gone after three");
    // a refused action: six
    let other = !app.boot_default;
    press(&mut app, Action::BootDefaultSet(other));
    assert!(app.toast.contains("only on the meter"), "{}", app.toast);
    frames(&mut app, 55);
    assert!(app.toast.contains("only on the meter"), "an error's stays: {}", app.toast);
    frames(&mut app, 6);
    assert_eq!(app.toast, "");
    // the same words again start their time again; another action's word takes the place at once
    press(&mut app, Action::TrendClear);
    frames(&mut app, 20);
    press(&mut app, Action::TrendClear);
    frames(&mut app, 20);
    assert_eq!(app.toast, "statistics cleared", "two seconds after the second");
    press(&mut app, Action::RunHold);
    assert_eq!(app.toast, "", "an action without a word clears it");
}

#[test]
fn the_messages_are_what_holds_and_what_happened() {
    use crate::app::{Mark, Pane, Severity};
    let mut app = clocked();
    assert!(app.messages().is_empty() && app.handle_mark() == Mark::Quiet && !app.has_events());
    // events: the newest first, with when; one like the last is that one again
    app.note(Severity::Info, "USB stick inserted: KINGSTON", Some(Pane::Usb));
    for _ in 0..600 {
        app.measure();
    }
    app.note(Severity::Error, "Front end: no answer", None);
    app.note(Severity::Error, "Front end: no answer", None);
    for _ in 0..600 {
        app.measure();
    }
    app.note(Severity::Error, "Front end: no answer", None);
    let m = app.messages();
    assert_eq!(
        m.iter().map(|m| (m.text.as_str(), m.detail.as_str())).collect::<Vec<_>>(),
        [("Front end: no answer", "3 times since 09:31"), ("USB stick inserted: KINGSTON", "09:30"),]
    );
    assert!(m.iter().all(|m| !m.holds && m.fresh && m.command.is_none()));
    assert_eq!((m[0].pane, m[1].pane), (None, Some(Pane::Usb)));
    assert_eq!(app.handle_mark(), Mark::Error, "an error came unseen");
    // the time is the meter's own: two hours east
    app.utc_offset_min = 120;
    assert_eq!(app.messages()[1].detail, "11:30");
    app.utc_offset_min = 0;
    // one of another day names it: by the clock as it is now, so one that is set puts right what came before
    let detail = |app: &App| app.messages().iter().map(|m| m.detail.clone()).collect::<Vec<_>>();
    let wall = app.clock.unix_ns();
    app.clock.set_sim_wall(wall + (14 * 3600 + 28 * 60 + 30) * 1_000_000_000);
    assert_eq!((app.local().date(), app.local().time()), ("2026-01-16".into(), "00:00:30".into()));
    assert_eq!(detail(&app), ["3 times since 15 Jan, 23:59", "15 Jan, 23:58"]);
    app.clock.set_sim_wall(wall);
    assert_eq!(detail(&app), ["3 times since 09:31", "09:30"]);
    // looked at: nothing is new, and an error that only happened leaves no mark
    app.measure();
    app.messages_seen();
    assert!(app.messages().iter().all(|m| !m.fresh));
    assert_eq!(app.handle_mark(), Mark::Quiet);
    app.measure();
    app.note(Severity::Info, "Screenshot saved", Some(Pane::Usb));
    assert_eq!(app.handle_mark(), Mark::Fresh, "something new, nothing wrong");
    // a condition: warming up holds, new until looked at, the worst first, and keeps its mark while it holds
    app.feed_internal_temp(30.0, 0.0).unwrap();
    app.measure();
    let m = app.messages();
    assert_eq!(
        (m[0].text.as_str(), m[0].severity, m[0].holds, m[0].fresh, m[0].pane),
        ("Warming up", Severity::Warn, true, true, Some(Pane::Accuracy))
    );
    assert_eq!(m.len(), 4);
    app.measure();
    app.messages_seen();
    assert!(!app.messages()[0].fresh);
    assert_eq!(app.handle_mark(), Mark::Warn, "it still holds");
    // CLEAR ALL takes the events; what holds is not the list's to end
    assert!(app.has_events());
    app.clear_messages();
    assert_eq!(app.messages().iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["Warming up"]);
    assert!(!app.has_events());
    // it ends by itself: settled is an event, and the condition is gone
    app.feed_internal_temp(30.0, 10.0).unwrap();
    app.measure();
    let m = app.messages();
    assert_eq!(
        m.iter().map(|m| (m.text.as_str(), m.holds)).collect::<Vec<_>>(),
        [("Warm-up done: the specification holds", false)]
    );
    assert_eq!(app.handle_mark(), Mark::Fresh);
    // the list keeps the last fifty
    for i in 0..60 {
        app.note(Severity::Info, format!("event {i}"), None);
    }
    let m = app.messages();
    assert_eq!((m.len(), m[0].text.as_str(), m[49].text.as_str()), (50, "event 59", "event 10"));
}

/// Types `text` on the keyboard that is open for `target` (in place of what it shows) and takes it.
fn type_in(app: &mut App, target: crate::keyboard::KbTarget, text: &str) {
    press(app, Action::KbOpen(target));
    for c in text.chars() {
        press(app, Action::KbInput(c));
    }
    press(app, Action::KbOk);
}

#[test]
fn the_clock_is_local_and_set_by_hand() {
    use crate::keyboard::KbTarget;
    let mut app = clocked();
    let unix = |app: &App| (app.clock.unix_ns() / 1_000_000_000) as i64;
    let t0 = unix(&app);
    assert!(app.clock_is_set());
    assert_eq!(
        (app.local().date(), app.local().hour_minute()),
        ("2026-01-15".into(), "09:30".into()),
        "UTC until it has an offset"
    );
    // the offset: the same moment, two hours later on the clock; kept in the settings
    type_in(&mut app, KbTarget::UtcOffset, "+2:00");
    assert_eq!(app.utc_offset_min, 120);
    assert_eq!(app.local().hour_minute(), "11:30");
    assert!(unix(&app) - t0 < 5, "the clock itself did not move");
    // the keypad opens on what stands there
    press(&mut app, Action::KbOpen(KbTarget::UtcOffset));
    assert_eq!(app.keyboard().map(|k| k.filled().0), Some("+02:00".into()));
    press(&mut app, Action::KbCancel);
    press(&mut app, Action::KbOpen(KbTarget::Date));
    assert_eq!(app.keyboard().map(|k| k.filled().0), Some("2026-01-15".into()));
    press(&mut app, Action::KbCancel);
    // the date by hand keeps the time of day; the time keeps the date
    type_in(&mut app, KbTarget::Date, "2026-03-01");
    assert_eq!((app.local().date(), app.local().hour_minute()), ("2026-03-01".into(), "11:30".into()));
    type_in(&mut app, KbTarget::Time, "14:05");
    assert_eq!((app.local().date(), app.local().time()), ("2026-03-01".into(), "14:05:00".into()));
    assert_eq!(
        unix(&app),
        crate::app::Civil { year: 2026, month: 3, day: 1, hour: 12, minute: 5, second: 0, weekday: 6 }.unix_s(0),
        "12:05 UTC"
    );
    assert!(app.messages().iter().any(|m| m.text == "The clock was set: 2026-03-01 14:05" && !m.holds));
    // what is no date, no time or no offset keeps the keypad open and says so
    for (target, bad, why) in [
        (KbTarget::Date, "2026-02-30", "no such date"),
        (KbTarget::Time, "25:00", "no such time"),
        (KbTarget::UtcOffset, "+2:10", "no such offset"),
    ] {
        type_in(&mut app, target, bad);
        assert_eq!(
            (app.overlay_words().as_str(), app.keyboard().map(|k| k.error.as_str())),
            ("keyboard", Some(why)),
            "{bad}"
        );
        press(&mut app, Action::KbCancel);
    }
    assert_eq!(app.local().date(), "2026-03-01", "nothing was set by them");
}

#[test]
fn a_clock_that_lost_its_time_says_so_until_it_is_set() {
    use crate::keyboard::KbTarget;
    let mut app = clocked();
    assert!(app.messages().is_empty());
    // the RTC lost power: the meter starts in 1970
    app.clock.set_sim_wall(40_000_000_000);
    app.measure();
    assert!(!app.clock_is_set());
    let m = app.messages();
    assert_eq!(
        (m[0].text.as_str(), m[0].holds, m[0].severity),
        ("The clock is not set", true, crate::app::Severity::Warn)
    );
    let date_time = Page::section(SettingsSection::DateTime);
    assert_eq!(m[0].command, Some(("SET", Action::SettingsOpen(date_time))));
    assert_eq!(app.handle_mark(), crate::app::Mark::Warn);
    // SET opens Date & time; its keypads start empty, not on 1970
    press(&mut app, Action::SettingsOpen(date_time));
    press(&mut app, Action::KbOpen(KbTarget::Time));
    assert_eq!(app.keyboard().map(|k| k.buf.clone()), Some(String::new()));
    press(&mut app, Action::KbCancel);
    // the time alone: on the first day it can be - the day this firmware's own time starts (half past nine on
    // 15 January here), or the one after for a time before that
    type_in(&mut app, KbTarget::Time, "10:40");
    assert!(app.clock_is_set(), "{:?}", app.local());
    assert_eq!((app.local().date(), app.local().hour_minute()), ("2026-01-15".into(), "10:40".into()));
    app.clock.set_sim_wall(40_000_000_000);
    type_in(&mut app, KbTarget::Time, "08:15");
    assert!(app.clock_is_set(), "{:?}", app.local());
    assert_eq!((app.local().date(), app.local().hour_minute()), ("2026-01-16".into(), "08:15".into()));
    type_in(&mut app, KbTarget::Date, "2026-06-30");
    assert_eq!((app.local().date(), app.local().hour_minute()), ("2026-06-30".into(), "08:15".into()));
    app.measure();
    assert!(app.messages().iter().all(|m| !m.holds), "the condition ended");
}

#[test]
fn a_pcs_own_clock_is_not_the_meters_to_set() {
    // the simulated front end on the system clock (the REPL, a PC running --live): setting it is refused
    let mut app = App::new();
    let before = app.clock.unix_ns();
    type_in(&mut app, crate::keyboard::KbTarget::Date, "2030-01-01");
    assert!(app.toast.contains("only on the meter"), "{}", app.toast);
    assert!((app.clock.unix_ns() - before).abs() < 60_000_000_000);
}

/// A folder that stands in for a USB stick, put into `app`.
fn stick_in(app: &mut App, tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("opendm858-stick-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let stick =
        crate::app::Stick { root: dir.clone(), name: "KINGSTON".into(), free: 14_200_000_000, total: 16_000_000_000 };
    app.usb.put(Some(stick)).unwrap();
    app.measure();
    dir
}

/// Frames until `done` says so (a worker thread is at it): two seconds at most.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let t = std::time::Instant::now();
    while !done(app) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "{what}: not within ten seconds");
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.measure();
    }
}

fn texts(app: &App) -> Vec<String> {
    app.messages().iter().map(|m| m.text.clone()).collect()
}

#[test]
fn the_curtain_opens_over_the_bare_screen_and_closes_with_what_is_over_it() {
    use crate::app::Pane;
    let mut app = clocked();
    press(&mut app, Action::SettingsOpen(Page::section(SettingsSection::Display)));
    press(&mut app, Action::CurtainToggle);
    assert_eq!(app.overlay_words(), "curtain", "the settings went");
    assert_eq!(app.curtain(), Some(None));
    // a status tile opens its pane in the messages' place; the same tile again closes it; another one takes over
    press(&mut app, Action::CurtainPane(Pane::Usb));
    assert_eq!((app.overlay_words().as_str(), app.curtain()), ("curtain:usb", Some(Some(Pane::Usb))));
    press(&mut app, Action::CurtainPane(Pane::Power));
    assert_eq!(app.overlay_words(), "curtain:power");
    press(&mut app, Action::CurtainPane(Pane::Power));
    assert_eq!(app.overlay_words(), "curtain");
    press(&mut app, Action::CurtainPane(Pane::Network));
    press(&mut app, Action::CurtainPaneClose);
    assert_eq!(app.overlay_words(), "curtain");
    // the theme list opens over it, and picking a theme leaves the curtain open
    press(&mut app, Action::ThemeDropdown);
    assert_eq!(app.overlay_words(), "curtain list:theme");
    press(&mut app, Action::Theme(ThemeId::Light));
    assert_eq!((app.overlay_words().as_str(), app.theme_id), ("curtain", ThemeId::Light));
    // Back: the list, then the pane, then the curtain
    press(&mut app, Action::CurtainPane(Pane::Accuracy));
    press(&mut app, Action::ThemeDropdown);
    for after in ["curtain:accuracy", "curtain", "none"] {
        press(&mut app, Action::Back);
        assert_eq!(app.overlay_words(), after);
    }
    // the settings opened from it take its place (All settings, the clock's SET)
    press(&mut app, Action::CurtainToggle);
    press(&mut app, Action::SettingsOpen(Page::section(SettingsSection::DateTime)));
    assert_eq!(app.overlay_words(), "settings:time");
    press(&mut app, Action::SettingsToggle);
    // a function key under it works and leaves it open
    press(&mut app, Action::CurtainToggle);
    press(&mut app, Action::Function(Function::Acv));
    assert_eq!((app.overlay_words().as_str(), app.meter.settings().function), ("curtain", Function::Acv));
    // left alone for a minute it closes; touched, its minute starts again
    for _ in 0..590 {
        app.measure();
    }
    press(&mut app, Action::CurtainPane(Pane::Usb));
    for _ in 0..590 {
        app.measure();
    }
    assert_eq!(app.overlay_words(), "curtain:usb");
    for _ in 0..20 {
        app.measure();
    }
    assert_eq!(app.overlay_words(), "none");
}

#[test]
fn opening_and_closing_the_curtain_is_looking_at_its_messages() {
    use crate::app::{Mark, Severity};
    let mut app = clocked();
    app.note(Severity::Error, "Front end: no answer", None);
    assert_eq!(app.handle_mark(), Mark::Error);
    app.measure();
    press(&mut app, Action::CurtainToggle);
    assert!(app.messages().iter().all(|m| !m.fresh));
    // what comes while it is open is seen when it closes
    app.note(Severity::Info, "Screenshot saved", None);
    assert!(app.messages()[0].fresh);
    app.measure();
    press(&mut app, Action::CurtainToggle);
    assert_eq!(app.handle_mark(), Mark::Quiet);
    // CLEAR ALL
    press(&mut app, Action::MessagesClear);
    assert!(app.messages().is_empty());
}

#[test]
fn the_touch_lock_closes_the_curtain_and_a_held_handle_opens_it() {
    let mut app = clocked();
    press(&mut app, Action::CurtainToggle);
    press(&mut app, Action::TouchLock);
    assert!(app.touch_lock);
    assert_eq!(app.overlay_words(), "none");
    assert!(app.toast.contains("hold the handle"), "{}", app.toast);
    // a finger on the handle: two seconds of it unlock; lifted before, nothing
    app.lock_hold = Some(app.clock.now());
    for _ in 0..15 {
        app.measure();
    }
    app.lock_hold = None;
    for _ in 0..30 {
        app.measure();
    }
    assert!(app.touch_lock, "let go after a second and a half");
    app.lock_hold = Some(app.clock.now());
    for _ in 0..19 {
        app.measure();
    }
    assert!(app.touch_lock);
    for _ in 0..2 {
        app.measure();
    }
    assert!(!app.touch_lock && app.lock_hold.is_none());
    assert_eq!(app.toast, "Touch is unlocked");
}

#[test]
fn a_power_button_is_armed_by_one_tap_and_done_by_the_next() {
    use crate::app::Pane;
    let mut app = clocked();
    press(&mut app, Action::CurtainToggle);
    press(&mut app, Action::CurtainPane(Pane::Power));
    let armed = |app: &App| app.armed.map(|(a, _)| a);
    press(&mut app, Action::PowerDown);
    assert_eq!(armed(&app), Some(crate::app::Armed::ShutDown));
    assert_eq!(app.toast, "", "armed, nothing done");
    // the other button: that one is armed instead
    press(&mut app, Action::PowerRestart);
    assert_eq!(armed(&app), Some(crate::app::Armed::Restart));
    // three seconds later it has let go
    for _ in 0..31 {
        app.measure();
    }
    assert_eq!(armed(&app), None);
    press(&mut app, Action::PowerRestart);
    assert!(armed(&app).is_some() && app.toast.is_empty());
    // the second tap does it (which a simulated meter refuses)
    press(&mut app, Action::PowerRestart);
    assert!(armed(&app).is_none() && app.toast.contains("Reboot: only on the meter"), "{}", app.toast);
    press(&mut app, Action::PowerDown);
    press(&mut app, Action::PowerDown);
    assert!(app.toast.contains("Shut down: only on the meter"), "{}", app.toast);
    // closing the pane or the curtain disarms
    press(&mut app, Action::PowerDown);
    press(&mut app, Action::CurtainPaneClose);
    assert_eq!(armed(&app), None);
}

#[test]
fn the_power_key_opens_its_menu_and_a_second_press_shuts_down() {
    let mut app = clocked();
    let menu = |app: &App| matches!(app.overlays().last(), Some(Overlay::PowerMenu));
    press(&mut app, Action::PowerKey);
    assert!(menu(&app) && app.toast.is_empty(), "the menu, nothing done yet");
    // CANCEL and Back close it and tell the panel's controller, once
    press(&mut app, Action::PowerMenuCancel);
    assert!(app.overlays().is_empty() && app.toast.is_empty());
    assert!(app.take_power_cancel() && !app.take_power_cancel());
    press(&mut app, Action::PowerKey);
    assert!(!app.take_power_cancel(), "opening it tells nothing");
    press(&mut app, Action::Back);
    assert!(app.overlays().is_empty() && app.toast.is_empty() && app.take_power_cancel());
    // the key again shuts down at once (which a simulated meter refuses), however long the menu stood open
    press(&mut app, Action::PowerKey);
    for _ in 0..300 {
        app.measure();
    }
    press(&mut app, Action::PowerKey);
    assert!(app.overlays().is_empty() && app.toast.contains("Shut down: only on the meter"), "{}", app.toast);
    // the tiles: one tap each, nothing armed
    press(&mut app, Action::PowerKey);
    press(&mut app, Action::PowerMenuRestart);
    assert!(app.overlays().is_empty() && app.toast.contains("Reboot: only on the meter"), "{}", app.toast);
    press(&mut app, Action::PowerKey);
    press(&mut app, Action::PowerMenuDown);
    assert!(app.toast.contains("Shut down: only on the meter") && app.armed.is_none(), "{}", app.toast);
    assert!(!app.take_power_cancel(), "shutting down or restarting cancels nothing");
}

#[test]
fn the_power_menu_opens_over_whatever_is_open_and_leaves_it_there() {
    let mut app = clocked();
    press(&mut app, Action::CurtainToggle);
    press(&mut app, Action::PowerKey);
    assert_eq!(app.overlay_words(), "curtain power");
    press(&mut app, Action::PowerMenuCancel);
    assert_eq!(app.overlay_words(), "curtain");
    press(&mut app, Action::CurtainToggle);
    // the keyboard stays under it, as it was
    press(&mut app, Action::KbOpen(crate::keyboard::KbTarget::Gw));
    assert!(app.keyboard().is_some());
    press(&mut app, Action::PowerKey);
    assert!(app.power_menu_open() && app.keyboard().is_some(), "{}", app.overlay_words());
    press(&mut app, Action::Back);
    assert!(!app.power_menu_open() && app.keyboard().is_some());
}

#[test]
fn a_stick_comes_and_goes_as_messages() {
    let mut app = clocked();
    assert!(app.stick().is_none() && app.messages().is_empty());
    let dir = stick_in(&mut app, "comes");
    assert_eq!(texts(&app), ["USB stick inserted: KINGSTON, 14.2 GB free"]);
    assert_eq!(app.messages()[0].pane, Some(crate::app::Pane::Usb));
    // EJECT: unmounted by a worker, then it is safe to pull
    press(&mut app, Action::UsbEject);
    until(&mut app, "the eject", |a| a.messages().len() == 2);
    assert_eq!(texts(&app)[0], "USB stick ejected: it is safe to remove");
    assert!(app.stick().is_none());
    press(&mut app, Action::UsbEject);
    assert_eq!(app.toast, "No USB stick");
    // pulled without an eject: a warning
    stick_in(&mut app, "comes");
    app.usb.put(None).unwrap();
    app.measure();
    assert_eq!(texts(&app)[0], "USB stick removed without EJECT");
    assert_eq!(app.messages()[0].severity, crate::app::Severity::Warn);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_screenshot_is_the_frame_after_the_curtain_closed_on_the_stick() {
    let mut app = clocked();
    press(&mut app, Action::CurtainToggle);
    // without a stick: refused, and the curtain stays
    press(&mut app, Action::Screenshot);
    assert!(app.toast.starts_with("No USB stick"), "{}", app.toast);
    assert_eq!(app.overlay_words(), "curtain");
    assert!(!app.take_shot());
    let dir = stick_in(&mut app, "shot");
    press(&mut app, Action::Screenshot);
    assert_eq!(app.overlay_words(), "none", "the curtain is not in the picture");
    assert!(app.take_shot() && !app.take_shot(), "the next frame, once");
    // a frame of 4 x 2: one red pixel
    let mut frame = vec![0x101010u32; 8];
    frame[5] = 0xff0000;
    // named by the meter's own time
    let name = format!("{}.png", app.local().stamp());
    assert!(name.starts_with("2026-01-15_09300"), "{name}");
    app.save_shot(frame, 4);
    until(&mut app, "the screenshot", |a| a.messages().iter().any(|m| m.text.starts_with("Screenshot saved")));
    assert_eq!(texts(&app)[0], format!("Screenshot saved: {name}"));
    assert_eq!(app.toast, format!("Screenshot saved: {name}"));
    let png = std::fs::read(dir.join("OpenDM858/screenshots").join(&name)).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[16..24], [0, 0, 0, 4, 0, 0, 0, 2], "4 x 2");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_log_is_started_and_stopped_from_the_curtain_and_ends_with_its_stick() {
    let mut app = clocked();
    press(&mut app, Action::LogToggle);
    assert!(app.toast.starts_with("No USB stick") && !app.is_logging(), "{}", app.toast);
    let dir = stick_in(&mut app, "log");
    press(&mut app, Action::LogToggle);
    assert!(app.is_logging());
    for _ in 0..30 {
        app.measure();
    }
    // it holds as a condition, with what it has and a STOP (the log's thread has its own time: every reading so
    // far is waited for)
    app.settle_files();
    let m = app.messages();
    assert_eq!(
        (m[0].text.as_str(), m[0].holds, m[0].command),
        ("Logging to the USB stick", true, Some(("STOP", Action::LogToggle)))
    );
    assert!(m[0].detail.contains("readings, 0:0"), "{}", m[0].detail);
    press(&mut app, Action::LogToggle);
    assert!(!app.is_logging());
    let stopped = texts(&app)[0].clone();
    assert!(stopped.starts_with("Logging stopped: ") && stopped.ends_with("in 2026-01-15_093000.csv"), "{stopped}");
    let text = std::fs::read_to_string(dir.join("OpenDM858/logs/2026-01-15_093000.csv")).unwrap();
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!(rows[0], opendm858_dmm::core::csv::HEADER.trim_end());
    assert!(rows.len() > 20, "a reading a frame: {}", rows.len());
    assert!(rows[1].contains(",2026-01-15T09:30:0") && rows[1].contains(",V,DCV,"), "{}", rows[1]);
    // EJECT closes a log that runs before the stick goes
    press(&mut app, Action::LogToggle);
    for _ in 0..5 {
        app.measure();
    }
    press(&mut app, Action::UsbEject);
    assert!(!app.is_logging());
    until(&mut app, "the eject", |a| a.messages().iter().any(|m| m.text.starts_with("USB stick ejected")));
    // pulled while it logs: the log ends, and says why
    stick_in(&mut app, "log");
    press(&mut app, Action::LogToggle);
    app.usb.put(None).unwrap();
    app.measure();
    assert!(!app.is_logging());
    assert!(
        texts(&app).iter().any(|t| t.starts_with("Logging stopped, ") && t.ends_with(": the stick was removed")),
        "{:?}",
        texts(&app)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_browser_with_the_controls_is_named_and_can_be_shut_out() {
    let mut app = clocked();
    app.remote_access.control = true;
    app.remote_access.viewers = 2;
    app.remote_access.controller = Some("192.0.2.50".into());
    app.measure();
    let m = app.messages();
    assert_eq!(
        (m[0].text.as_str(), m[0].holds, m[0].command),
        ("192.0.2.50 controls the meter", true, Some(("TAKE BACK", Action::RemoteTakeBack)))
    );
    press(&mut app, Action::RemoteTakeBack);
    assert!(!app.remote_access.control);
    assert_eq!(
        texts(&app),
        ["Control is back at the meter: remote control is blocked"],
        "blocked: nobody has the controls"
    );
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
    // but a current's 5.5 at every rate
    for rate in [Rate::Slow, Rate::Medium, Rate::Fast] {
        assert_eq!(read(F::Dci, 3, -0.084_598_2, rate), p("- 84.598", "mA"));
        assert_eq!(read(F::Dci, 6, 5.006_93, rate), p("  5.0069", "A"));
        assert_eq!(read(F::Aci, 0, 50e-6, rate), p("  50.000", "\u{b5}A"));
    }
    // the fixed ones: continuity, the diode and capacitance 4.5, the counters 5.5 in significant digits
    assert_eq!(read(F::Cont, 0, 1.3, Rate::Medium), p("    1.3", "\u{3a9}"));
    assert_eq!(read(F::Diode, 0, 0.6123, Rate::Slow), p(" 0.612", "V"));
    assert_eq!(read(F::Cap, 0, 4.7e-10, Rate::Medium), p(" 0.4700", "nF"));
    assert_eq!(read(F::Freq, 0, 1234.56, Rate::Medium), p(" 1.23456", "kHz"));
    assert_eq!(read(F::Freq, 0, 999_999.6, Rate::Medium), p(" 1.00000", "MHz"));
    assert_eq!(read(F::Freq, 0, 99.999_996, Rate::Medium), p(" 100.000", "Hz"));
}

/// The block beside the reading: the data sheet's figure in the range's own places while the specification holds,
/// else the reason in a word (docs/accuracy.md).
#[test]
fn the_spec_is_the_data_sheets_and_says_when_it_does_not_hold() {
    use super::text::trust;
    use opendm858_dmm::core::Status;
    use opendm858_dmm::{Function as F, Rate, WarmupState as W};
    use opendm858_hal::dm858::model::Model::{DM858, DM858E};
    let at = |f: F, range: u8, v: f64| Reading::new(v, f, Range::Index(range), false, 0);
    // 64.52 mV on 100 mV at Slow: 23.356 uV, rounded up to the range's tenth of a microvolt
    let t = trust(&at(F::Dcv, 0, 0.06452), Rate::Slow, DM858, W::Settled);
    assert_eq!(t.text(), "\u{b1} 23.4 \u{b5}V | 0.03 % + 0.004 % | 1 year");
    assert_eq!(t.shape, "40.0", "the widest figure of the range, at its overload point");
    assert_eq!(
        trust(&at(F::Dcv, 0, -0.06452), Rate::Slow, DM858, W::Settled).figure,
        t.figure,
        "the sign does not matter"
    );
    // Medium and Fast add counts of their 4.5 digits, and say so; without a temperature sensor nothing is held back
    assert_eq!(
        trust(&at(F::Dcv, 0, 0.06452), Rate::Medium, DM858, W::Unknown).text(),
        "\u{b1} 34 \u{b5}V | 0.03 % + 0.004 % | + 1 count | 1 year"
    );
    assert_eq!(
        trust(&at(F::Dcv, 0, 0.06452), Rate::Fast, DM858E, W::Settled).text(),
        "\u{b1} 63 \u{b5}V | 0.06 % + 0.004 % | + 2 counts | 1 year"
    );
    // a current shows a digit more than these rates' rating: the same allowance, in counts of what it shows
    for (rate, counts) in [(Rate::Medium, "+ 10 counts"), (Rate::Fast, "+ 20 counts")] {
        assert_eq!(trust(&at(F::Dci, 3, 0.05), rate, DM858, W::Settled).lines[1], counts);
    }
    // above 500 V the sheet's extra term has its own line, shared with the counts where both apply
    assert_eq!(
        trust(&at(F::Dcv, 4, 800.0), Rate::Slow, DM858, W::Settled).text(),
        "\u{b1} 276 mV | 0.03 % + 0.003 % | + 0.02 mV per V over 500 | 1 year"
    );
    assert_eq!(trust(&at(F::Dcv, 4, 800.0), Rate::Medium, DM858, W::Settled).lines[1], "+ 1 count + 0.02 mV/V");
    // the leads on 2-wire, the band on AC, a frequency by its own size
    assert_eq!(
        trust(&at(F::Ohm2, 1, 470.0), Rate::Slow, DM858, W::Settled).text(),
        "\u{b1} 0.64 \u{3a9} | 0.05 % + 0.02 % + 0.2 \u{3a9} | 1 year"
    );
    assert_eq!(
        trust(&at(F::Acv, 2, 5.0), Rate::Slow, DM858, W::Settled).text(),
        "\u{b1} 20 mV | 0.2 % + 0.1 % | 1 year, 45 Hz to 1 kHz"
    );
    assert_eq!(
        trust(&at(F::Freq, 0, 1e3), Rate::Slow, DM858, W::Settled).text(),
        "\u{b1} 0.16 Hz | 0.01 % + 0.003 % | 1 year"
    );
    assert_eq!(
        trust(&at(F::Period, 0, 1e-3), Rate::Slow, DM858, W::Settled).text(),
        "\u{b1} 0.16 \u{b5}s | 0.01 % + 0.003 % | 1 year"
    );
    // what stops the specification from holding, as a word in the figure's place
    assert_eq!(
        trust(&at(F::Dcv, 0, 0.06452), Rate::Slow, DM858, W::Warming).text(),
        "Warming up | 0.03 % + 0.004 % | 1 year"
    );
    let mut r = at(F::Dcv, 0, 0.06452);
    r.status = Status::UNCAL;
    assert_eq!(trust(&r, Rate::Slow, DM858, W::Settled).why, "Uncalibrated");
    r.status = Status::EXTRAPOLATED;
    assert_eq!(trust(&r, Rate::Slow, DM858, W::Settled).why, "Beyond calibration");
    // a range just switched to, still in its filter's tail: the word, the sheet's lines under it - over warming up
    let mut s = at(F::Dcv, 2, 1.0);
    s.status = Status::SETTLING;
    for w in [W::Settled, W::Warming] {
        let t = trust(&s, Rate::Slow, DM858, w);
        assert!(t.why == "Settling" && t.figure.is_none() && !t.lines.is_empty(), "{}", t.text());
    }
    assert_eq!(
        trust(&Reading::new(1.0, F::Dcv, Range::Index(0), true, 0), Rate::Slow, DM858, W::Settled).text(),
        "Overload"
    );
    // what the sheet leaves out
    assert_eq!(trust(&at(F::Sensor, 0, 23.5), Rate::Slow, DM858, W::Settled).text(), "No spec | set by the sensor");
    assert_eq!(
        trust(&at(F::Cap, 3, 0.47e-6), Rate::Slow, DM858, W::Settled).text(),
        "Needs REL | specified with REL on"
    );
    assert_eq!(
        trust(&at(F::Acv, 2, 0.2), Rate::Slow, DM858, W::Settled).text(),
        "Low input | specified from 5 % of range"
    );
    assert_eq!(
        trust(&at(F::Dci, 5, 2.0), Rate::Slow, DM858, W::Settled).text(),
        "No spec | not specified for this range"
    );
    assert_eq!(
        trust(&at(F::Freq, 0, 5.0), Rate::Slow, DM858, W::Settled).text(),
        "Out of band | specified 20 Hz to 100 kHz"
    );
    // the app's own: a figure for the reading on show (Medium, no temperature sensor on the PC), nothing before one
    let mut app = App::new();
    app.run(Action::Range(0));
    app.set_input(0.06452);
    app.settle();
    assert_eq!(app.spec().text(), "\u{b1} 34 \u{b5}V | 0.03 % + 0.004 % | + 1 count | 1 year");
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
    assert_eq!(
        (p.finer(0.050_460_6), p.finer(0.000_004_4), p.finer(-0.957_557_4)),
        ("50.461".into(), "0.004".into(), "-957.557".into())
    );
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
    for (v, shown) in [
        (-0.012_34, "- 12.34"),
        (0.012_34, "  12.34"),
        (-0.001_23, "-  1.23"),
        (0.000_12, "   0.12"),
        (-0.000_001, "   0.00"),
        (0.1, " 100.00"),
        (-0.119_99, "-119.99"),
    ] {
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
/// rate, so the guide and the code cannot drift apart.
#[test]
fn the_resolution_guide_matches_the_read_out() {
    use opendm858_dmm::{Function as F, Rate};
    use opendm858_hal::dm858::range;
    let guide = include_str!("../../../../../docs/resolution.md");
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
        assert_eq!(
            cells[2],
            match f {
                F::Cont => "1 kOhm",
                F::Diode => "2 V",
                _ => cells[2],
            },
            "{line}"
        );
        let show = |rate| {
            let (v, u) = super::text::read_parts(Some(&Reading::new(fs, f, Range::Index(index), false, 0)), rate);
            format!("`{}`", ascii(format!("{} {u}", v.split_whitespace().collect::<String>())))
        };
        assert_eq!(
            (show(Rate::Slow), show(Rate::Medium), show(Rate::Fast)),
            (cells[3].into(), cells[4].into(), cells[4].into()),
            "{line}"
        );
        assert!(seen.insert((f.name(), index)), "listed twice: {line}");
    }
    for f in functions {
        for i in 0..range::range_count(f.wire()).max(1) as u8 {
            assert!(seen.contains(&(f.name(), i)), "{} range {i} is not in the guide", f.name());
        }
    }
}

/// A meter whose clock moves 10 ms a frame, with the curtain's sheet moving as on the running meter.
fn sheeted() -> App {
    let mut app = App::start(
        CoreMeter::stepped(Profile::Ideal, SIM_INPUT),
        None,
        crate::app::Clock::sim(std::time::Duration::from_millis(10)),
    );
    app.animate = true;
    app
}

/// Frames until the sheet is at rest: it only ever goes one way meanwhile; where it ends.
fn settle(app: &mut App) -> i32 {
    let (from, mut last) = (app.curtain_reveal(), app.curtain_reveal());
    for _ in 0..60 {
        if !app.curtain_moving() {
            return last;
        }
        app.measure();
        let h = app.curtain_reveal();
        assert!((h - from).signum() * (h - last).signum() >= 0, "from {from}: {h} after {last}");
        last = h;
    }
    panic!("the sheet is still on its way after 600 ms, at {last}");
}

#[test]
fn the_sheet_follows_the_finger_and_goes_to_the_end_it_is_let_go_for() {
    use crate::app::SHEET;
    let mut app = sheeted();
    // (a step of the finger and one frame, 10 ms: `press` would wait for a reading)
    let step = |app: &mut App, a: Action| app.run(a);
    let stand = |app: &mut App| (0..12).for_each(|_| app.measure());
    assert_eq!((app.curtain_reveal(), app.curtain_shown()), (0, None));
    // a finger on the rail's handle: nothing moves until it has
    step(&mut app, Action::CurtainPullStart(20));
    step(&mut app, Action::CurtainPull(23));
    assert_eq!((app.curtain_reveal(), app.curtain_shown()), (0, None));
    // then the sheet's edge goes with it. The curtain is not open yet: its messages show, the screen is in use
    step(&mut app, Action::CurtainPull(120));
    assert_eq!((app.curtain_reveal(), app.curtain(), app.curtain_shown()), (100, None, Some(None)));
    step(&mut app, Action::CurtainPull(900));
    assert_eq!(app.curtain_reveal(), SHEET, "no further than all of it");
    step(&mut app, Action::CurtainPull(120));
    // let go at rest above the middle: back up, by itself
    stand(&mut app);
    step(&mut app, Action::CurtainPullEnd(true));
    assert!(app.curtain().is_none() && app.curtain_moving());
    assert!((1..100).contains(&app.curtain_reveal()), "{}", app.curtain_reveal());
    assert_eq!((settle(&mut app), app.curtain_shown()), (0, None));
    // let go below the middle: open
    step(&mut app, Action::CurtainPullStart(20));
    step(&mut app, Action::CurtainPull(300));
    stand(&mut app);
    step(&mut app, Action::CurtainPullEnd(true));
    assert_eq!((app.curtain(), app.curtain_moving()), (Some(None), true));
    assert_eq!(settle(&mut app), SHEET);
    // flicked up by its own handle, it closes from nearly all the way down
    step(&mut app, Action::CurtainPullStart(506));
    step(&mut app, Action::CurtainPull(480));
    step(&mut app, Action::CurtainPull(440));
    assert_eq!(app.curtain_reveal(), SHEET - 66);
    step(&mut app, Action::CurtainPullEnd(true));
    assert_eq!(app.curtain(), None);
    assert_eq!(settle(&mut app), 0);
    // and flicked down it opens from nearly shut; a finger that was lost flicks nothing
    for (lifted, open) in [(false, false), (true, true)] {
        step(&mut app, Action::CurtainPullStart(20));
        step(&mut app, Action::CurtainPull(40));
        step(&mut app, Action::CurtainPull(80));
        step(&mut app, Action::CurtainPullEnd(lifted));
        assert_eq!(app.curtain().is_some(), open, "lifted {lifted}");
        assert_eq!(settle(&mut app), if open { SHEET } else { 0 });
    }
    // a tap on a handle: the other end; a lost finger tapped nothing
    for (lifted, open) in [(false, true), (true, false), (false, false), (true, true)] {
        step(&mut app, Action::CurtainPullStart(20));
        step(&mut app, Action::CurtainPullEnd(lifted));
        assert_eq!(app.curtain().is_some(), open, "lifted {lifted}");
        assert_eq!(settle(&mut app), if open { SHEET } else { 0 });
    }
    // caught on its way up, it stops under the finger, and let go there it goes to the nearer end
    step(&mut app, Action::CurtainToggle);
    assert!(app.curtain().is_none() && app.curtain_moving());
    app.measure();
    let caught = app.curtain_reveal();
    assert!((1..SHEET).contains(&caught), "{caught}");
    step(&mut app, Action::CurtainPullStart(100));
    stand(&mut app);
    assert_eq!((app.curtain_reveal(), app.curtain_moving()), (caught, false));
    step(&mut app, Action::CurtainPullEnd(true));
    assert_eq!(app.curtain().is_some(), caught >= SHEET / 2);
    settle(&mut app);
}

#[test]
fn the_sheet_goes_up_with_what_it_showed_whatever_closed_it() {
    use crate::app::{Pane, SHEET};
    let mut app = sheeted();
    // a tap: it comes down by itself
    app.run(Action::CurtainToggle);
    assert!(app.curtain_moving() && app.curtain_reveal() < SHEET);
    assert_eq!(settle(&mut app), SHEET);
    // closed with a pane open: on its way up it still shows the pane
    app.run(Action::CurtainPane(Pane::Power));
    app.run(Action::CurtainToggle);
    assert_eq!((app.curtain(), app.curtain_shown()), (None, Some(Some(Pane::Power))));
    assert!(app.curtain_moving());
    assert_eq!((settle(&mut app), app.curtain_shown()), (0, None));
    // closed by the Back key, by a key that goes to a page: up it goes
    for close in [Action::Back, Action::Screen(Screen::Functions)] {
        app.run(Action::CurtainToggle);
        settle(&mut app);
        app.run(close);
        assert!(app.curtain().is_none() && app.curtain_moving(), "{close:?}");
        assert_eq!(settle(&mut app), 0);
    }
    app.run(Action::Screen(Screen::Main));
    // a screenshot waits for the sheet to be gone: it is not in the picture
    let dir = stick_in(&mut app, "sheet");
    app.run(Action::CurtainToggle);
    settle(&mut app);
    app.run(Action::Screenshot);
    assert!(app.curtain().is_none() && app.curtain_reveal() > 0);
    assert!(!app.take_shot(), "not while the sheet is in sight");
    settle(&mut app);
    assert!(app.take_shot() && !app.take_shot());
    let _ = std::fs::remove_dir_all(dir);
    // in a script it is there in one step, pulled or tapped
    app.animate = false;
    app.run(Action::CurtainToggle);
    assert_eq!((app.curtain_reveal(), app.curtain_moving()), (SHEET, false));
    app.run(Action::CurtainPullStart(506));
    app.run(Action::CurtainPull(200));
    assert_eq!(app.curtain_reveal(), SHEET - 306);
    app.run(Action::CurtainPullEnd(true));
    assert_eq!((app.curtain(), app.curtain_reveal(), app.curtain_moving()), (None, 0, false));
}

/// MATH opens its list under the button: the calculations and ZERO, two columns, above the function keys, the one on
/// show marked; a pick sets it and closes the list - refused in AUTO, as math always was.
#[test]
fn math_opens_the_calculations_under_its_button() {
    let mut app = App::new();
    press(&mut app, Action::MathDropdown);
    assert!(app.list_open(ListKind::Math) && app.screen == Screen::Main, "a list over the main screen, not a page");
    let items = crate::ui::layout::list_items(&app, ListKind::Math);
    let names: Vec<&str> = items.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(names, ["NONE", "DB", "DBM", "MIN", "MAX", "AVERAGE"], "REL is the rail's");
    assert!(items.iter().all(|b| b.rect.y + b.rect.h <= crate::ui::layout::LIST_END), "above the function keys");
    assert_eq!(items.iter().map(|b| b.rect.x).collect::<std::collections::BTreeSet<_>>().len(), 2, "two columns");
    assert_eq!(items.iter().filter(|b| b.active).map(|b| b.label.as_str()).collect::<Vec<_>>(), ["NONE"]);
    press(&mut app, Action::Calc(Calculation::Max));
    assert!(app.toast.contains("AUTO") && !app.list_open(ListKind::Math), "refused in AUTO: {}", app.toast);
    assert_eq!(app.meter.calculation(), Calculation::None);
    press(&mut app, Action::Range(1));
    press(&mut app, Action::MathDropdown);
    press(&mut app, Action::Calc(Calculation::Max));
    assert_eq!(app.meter.calculation(), Calculation::Max);
    assert!(!app.list_open(ListKind::Math));
    press(&mut app, Action::MathDropdown);
    let items = crate::ui::layout::list_items(&app, ListKind::Math);
    assert_eq!(items.iter().filter(|b| b.active).map(|b| b.label.as_str()).collect::<Vec<_>>(), ["MAX"]);
    // the button again closes it
    press(&mut app, Action::MathDropdown);
    assert!(!app.list_open(ListKind::Math));
}

/// What a reading reads as on the read-out, after a few frames.
fn shown_after(app: &mut App) -> f64 {
    for _ in 0..12 {
        app.measure();
    }
    app.meter.reading().unwrap().value
}

/// REL from the list or the rail goes on zeroed on the reading on show, every time - also coming from dB, where the
/// reading is a dB number (that took the number for volts: 1 V read 65.5 V) - and on AUTO, as the rail's REL did.
/// A value below zero on its keypad: the sign key, then the digits.
fn type_signed(app: &mut App, target: crate::keyboard::KbTarget, digits: &str) {
    press(app, Action::KbOpen(target));
    press(app, Action::KbSign);
    for c in digits.chars() {
        press(app, Action::KbInput(c));
    }
    press(app, Action::KbOk);
}

#[test]
fn rel_goes_on_zeroed_on_the_reading_in_volts() {
    let mut app = App::new();
    app.set_input(0.000594);
    press(&mut app, Action::Range(0));
    press(&mut app, Action::Calc(Calculation::Db));
    let db = shown_after(&mut app);
    assert!((db - (10.0 * (0.000594f64.powi(2) / 600.0 / 1e-3).log10())).abs() < 1e-9, "dB at 600 ohm, 0 dBm: {db}");
    press(&mut app, Action::Rel);
    assert_eq!((app.meter.rel(), app.meter.calculation()), (true, Calculation::None), "dB goes off");
    app.set_input(1.0);
    press(&mut app, Action::Range(2));
    let rel = shown_after(&mut app);
    assert!((rel - (1.0 - 0.000594)).abs() < 1e-9, "the 0.594 mV, not the dB number: {rel}");
    // off and on again: zeroed on the reading on show, not the old reference
    press(&mut app, Action::Rel);
    assert!(!app.meter.rel());
    app.set_input(2.0);
    shown_after(&mut app);
    press(&mut app, Action::Rel);
    assert!(shown_after(&mut app).abs() < 1e-12);
    // on AUTO too
    press(&mut app, Action::Rel);
    press(&mut app, Action::Auto);
    app.set_input(3.0);
    shown_after(&mut app);
    press(&mut app, Action::Rel);
    assert!(app.meter.rel(), "REL on AUTO");
    assert!(shown_after(&mut app).abs() < 1e-12);
    press(&mut app, Action::Calc(Calculation::Max));
    assert!(app.toast.contains("AUTO"), "the calculations stay off on AUTO: {}", app.toast);
    assert!(app.meter.rel(), "and REL stays");
}

/// REL stays on beside the MATH list's statistics, as the DM858's Relative: MAX of the relative readings, the
/// read-out's REL light and MATH light both on; dB turns it off.
#[test]
fn rel_stays_on_beside_the_statistics() {
    let mut app = App::new();
    app.set_input(1.0);
    press(&mut app, Action::Range(2));
    shown_after(&mut app);
    press(&mut app, Action::Rel);
    press(&mut app, Action::Calc(Calculation::Max));
    press(&mut app, Action::TrendClear);
    app.set_input(1.75);
    shown_after(&mut app);
    app.set_input(1.5);
    let max = shown_after(&mut app);
    assert!((max - 0.75).abs() < 1e-12, "MAX of the relative readings: {max}");
    assert_eq!((app.meter.rel(), app.meter.calculation()), (true, Calculation::Max));
    let r = app.meter.reading().unwrap();
    assert_eq!((r.calculation, r.rel), (Some("MAX"), Some(1.0)));
    press(&mut app, Action::Calc(Calculation::Db));
    assert!(!app.meter.rel(), "dB turns REL off");
}

/// SET 0 dB, in the reading card while dB is on: the level on show becomes the dB reference - it reads 0 dB, twice the
/// voltage +6.02 dB - and the setting follows, kept with the others.
#[test]
fn set_0_db_makes_the_level_on_show_the_reference() {
    let mut app = App::new();
    app.set_input(2.0);
    press(&mut app, Action::Range(2));
    shown_after(&mut app);
    press(&mut app, Action::ZeroDb);
    assert_eq!(app.toast, "SET 0 dB is for dB");
    press(&mut app, Action::Calc(Calculation::Db));
    shown_after(&mut app);
    press(&mut app, Action::ZeroDb);
    assert!(
        (app.meter.db_ref() - 8.239_087_409_443_188).abs() < 1e-9,
        "the power of 2 V at 600 ohm: {}",
        app.meter.db_ref()
    );
    assert_eq!(app.toast, "0 dB = 8.23909 dBm");
    assert!(shown_after(&mut app).abs() < 1e-9, "0 dB");
    app.set_input(4.0);
    assert!((shown_after(&mut app) - 20.0 * 2f64.log10()).abs() < 1e-9, "twice the voltage: +6.02 dB");
}

/// The dB reference and the reference resistance: Measurement's rows, typed on their keypads, and dBm and dB take them.
#[test]
fn the_db_reference_and_the_resistance_are_settings() {
    use crate::keyboard::KbTarget;
    let mut app = App::new();
    app.set_input(1.0);
    press(&mut app, Action::Range(2));
    press(&mut app, Action::Calc(Calculation::Dbm));
    assert!((shown_after(&mut app) - 2.218_487_496_163_564).abs() < 1e-9, "1 V at 600 ohm, as the DM858 starts");
    type_in(&mut app, KbTarget::DbmOhm, "50");
    assert_eq!(app.meter.dbm_ohm(), 50.0);
    assert!((shown_after(&mut app) - 13.010_299_956_639_812).abs() < 1e-9);
    press(&mut app, Action::Calc(Calculation::Db));
    type_in(&mut app, KbTarget::DbRef, "10");
    assert!((shown_after(&mut app) - 3.010_299_956_639_812).abs() < 1e-9, "dBm less 10");
    type_signed(&mut app, KbTarget::DbRef, "200");
    assert_eq!(app.meter.db_ref(), 10.0, "refused past -120 dBm");
    assert!(app.keyboard().is_some(), "the keypad stays, saying why");
}

/// While dB or dBm is on the limits judge decibels, and that is what they are typed and shown in; an overload has no
/// sign there: it is over the range, whichever way the volts go.
#[test]
fn the_limits_are_decibels_while_db_is_on() {
    use crate::app::settings;
    use crate::keyboard::KbTarget;
    let mut app = App::new();
    app.set_input(1.0);
    press(&mut app, Action::Range(2));
    press(&mut app, Action::LimitToggle);
    let texts = |app: &App| -> Vec<String> {
        let typed = |r: settings::Row| match r.kind {
            settings::Kind::Typed { value, .. } => Some(value),
            _ => None,
        };
        settings::limit_rows(app, false).0.into_iter().filter_map(typed).collect()
    };
    assert_eq!(texts(&app), ["0 V", "1 V"]);
    press(&mut app, Action::Calc(Calculation::Dbm));
    press(&mut app, Action::KbOpen(KbTarget::LimitHi));
    assert_eq!(app.keyboard().unwrap().hint(), "-240 dBm to 240 dBm");
    press(&mut app, Action::KbCancel);
    type_in(&mut app, KbTarget::LimitHi, "2.3");
    assert_eq!(texts(&app), ["0 dBm", "2.3 dBm"]);
    shown_after(&mut app);
    assert_eq!(app.limit.pass, Some(true), "1 V at 600 ohm is 2.218 dBm");
    press(&mut app, Action::Calc(Calculation::Db));
    assert_eq!(texts(&app), ["0 dB", "2.3 dB"]);
    press(&mut app, Action::Calc(Calculation::Dbm));
    press(&mut app, Action::Range(0));
    app.set_input(-0.5);
    shown_after(&mut app);
    assert_eq!(app.main_parts(), (" OL".to_string(), "dBm".to_string()));
    press(&mut app, Action::Calc(Calculation::None));
    shown_after(&mut app);
    assert_eq!((app.main_parts().0.as_str(), texts(&app)[1].as_str()), ("-OL", "2.3 V"));
}

/// A limit takes any value the function reads - power's in watts, below zero where it flows back - and while REL is on
/// either side of zero, as it judges a difference.
#[test]
fn a_limit_takes_what_the_function_reads() {
    use crate::keyboard::{KbKind, KbTarget, Keyboard};
    let mut app = App::new();
    let hint = |app: &App| Keyboard::open(KbTarget::LimitLo, app).hint();
    for (f, takes) in [
        (Function::Dcv, "-1200 V to 1200 V"),
        (Function::Acv, "0 V to 900 V"),
        (Function::DcPower, "-480 W to 480 W"),
        (Function::AcPower, "0 W to 480 W"),
        (Function::Freq, "0 Hz to 1.2 MHz"),
        (Function::Ohm2, "0 \u{3a9} to 60 M\u{3a9}"),
    ] {
        press(&mut app, Action::Function(f));
        assert_eq!(hint(&app), takes);
    }
    app.set_input(100.0);
    shown_after(&mut app);
    press(&mut app, Action::Rel);
    assert!(app.meter.rel());
    assert_eq!(hint(&app), "-60 M\u{3a9} to 60 M\u{3a9}");
    assert!(matches!(Keyboard::kind_of(KbTarget::LimitLo, &app), KbKind::Si { negative: true, .. }), "its sign key");
}

/// The Sensor function's thermistor and 1N4148 on the simulated input: a part from the list, its own B typed, the
/// diode calibrated at a known temperature and its slope typed - kept with the settings, and back to the defaults by
/// Reset, with the dB reference and resistance and the warm-up checks.
#[test]
fn the_thermistor_and_the_diode_sensors() {
    use crate::keyboard::KbTarget;
    use opendm858_dmm::core::sensor::SensorParams;
    use opendm858_hal::dm858::sensor::SensorType;
    let path = std::env::temp_dir().join(format!("opendm858-sensor-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    press(&mut app, Action::Function(Function::Sensor));
    press(&mut app, Action::SensorTypeSet(SensorType::Thermistor));
    app.set_input(10_000.0);
    // the second part: Semitec's 103AT-2, 10k and B 3435
    press(&mut app, Action::NtcPresetSet(1));
    let p = app.meter.sensor_params();
    assert_eq!((p.ntc_r25, p.ntc_beta), (10_000.0, 3435.0));
    assert!((shown_after(&mut app) - 25.0).abs() < 1e-3, "25 C at its R25");
    assert!((app.meter.sensor_raw().unwrap() - 10_000.0).abs() < 1e-6, "the ohms it read");
    type_in(&mut app, KbTarget::NtcBeta, "3500");
    assert_eq!(app.meter.sensor_params().ntc_beta, 3500.0);
    // the diode: 0.618 V is 26 C on the default line (0.620 V at 25 C, -2 mV/K)
    press(&mut app, Action::SensorTypeSet(SensorType::Diode));
    app.set_input(0.618);
    assert!((shown_after(&mut app) - 26.0).abs() < 1e-6);
    type_in(&mut app, KbTarget::DiodeCal, "21.5");
    assert_eq!(app.toast, "1N4148: 0.6180 V at 21.5 \u{b0}C");
    assert!((shown_after(&mut app) - 21.5).abs() < 1e-6, "calibrated where it is");
    type_in(&mut app, KbTarget::DiodeSlope, "-2.5");
    assert!((app.meter.sensor_params().diode.slope + 0.0025).abs() < 1e-12);
    let kept = app.meter.sensor_params();
    // kept with the settings
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    assert_eq!(again.meter.sensor_params(), kept);
    // Reset: the defaults, the dB ones and the warm-up checks too
    type_in(&mut app, KbTarget::DbmOhm, "50");
    press(&mut app, Action::WarmupChecksToggle);
    app.reset_settings();
    assert_eq!(app.meter.sensor_params(), SensorParams::default());
    assert_eq!((app.meter.dbm_ohm(), app.meter.db_ref(), app.warmup.checks), (600.0, 0.0, false));
    let _ = std::fs::remove_file(&path);
}

/// An RTD on its curve and R0, a thermistor on a YSI part's curve, both on four wires, a thermocouple's fixed reference
/// junction: what each reads, the card's label, and all of it kept with the settings and put back by Reset.
#[test]
fn the_rtd_curves_the_ysi_parts_the_wires_and_the_junction() {
    use crate::keyboard::KbTarget;
    use opendm858_dmm::core::sensor::SensorParams;
    use opendm858_hal::dm858::sensor::{rtd_temp, RtdCurve, SensorType, ThermistorCurve};
    let path = std::env::temp_dir().join(format!("opendm858-sensor-curves-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    press(&mut app, Action::Function(Function::Sensor));
    press(&mut app, Action::SensorTypeSet(SensorType::Rtd));
    // a Pt100 at 100 C on IEC 60751's curve: 138.5055 ohm
    app.set_input(138.5055);
    assert!((shown_after(&mut app) - 100.0).abs() < 1e-3);
    assert_eq!(app.range_label(), "RTD");
    press(&mut app, Action::RtdCurveSet(RtdCurve::Its3926));
    let on_392 = rtd_temp(1.385055, RtdCurve::Its3926).unwrap();
    assert!((shown_after(&mut app) - on_392).abs() < 1e-6, "the same ohms on 392's curve");
    assert!(on_392 < 99.0, "a steeper curve: fewer degrees");
    // a Pt1000: R0 typed
    type_in(&mut app, KbTarget::RtdR0, "1000");
    app.set_input(1385.055);
    assert!((shown_after(&mut app) - on_392).abs() < 1e-6, "ten times the ohms on ten times R0");
    press(&mut app, Action::SensorWiresSet(true));
    assert_eq!(app.range_label(), "RTD 4W");
    assert!((shown_after(&mut app) - on_392).abs() < 1e-6, "four wires read the same ohms");
    // a YSI 44006 on its Steinhart-Hart curve: 25 C at 10 kohm; a part on the beta model leaves the curve
    press(&mut app, Action::SensorTypeSet(SensorType::Thermistor));
    press(&mut app, Action::NtcCurveSet(ThermistorCurve::Ysi44006));
    assert_eq!(app.range_label(), "Thermistor 4W");
    app.set_input(10_000.0);
    assert!((shown_after(&mut app) - 25.0).abs() < 0.05);
    assert_eq!(app.toast, "Thermistor: YSI 44006");
    // a thermocouple with its hot end at the simulated junction's 25 C makes no EMF: it reads the junction's
    // temperature - the TMP275's, or the one typed
    press(&mut app, Action::SensorTypeSet(SensorType::TcK));
    assert_eq!(app.range_label(), "TC K", "a thermocouple has two wires whatever the setting");
    app.set_input(25.0);
    assert!((shown_after(&mut app) - 25.0).abs() < 0.05);
    press(&mut app, Action::JunctionFixedSet(true));
    type_in(&mut app, KbTarget::JunctionC, "0");
    assert!(shown_after(&mut app).abs() < 0.05);
    type_in(&mut app, KbTarget::JunctionC, "23.5");
    assert!((shown_after(&mut app) - 23.5).abs() < 0.05);
    let kept = app.meter.sensor_params();
    assert_eq!((kept.rtd_curve, kept.rtd_r0, kept.four_wire), (RtdCurve::Its3926, 1000.0, true));
    assert_eq!((kept.ntc_curve, kept.junction_fixed, kept.junction_c), (Some(ThermistorCurve::Ysi44006), true, 23.5));
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    assert_eq!(again.meter.sensor_params(), kept, "kept with the settings");
    // a part on the beta model, from the same list: the curve goes
    press(&mut app, Action::NtcPresetSet(1));
    assert_eq!(app.meter.sensor_params().ntc_curve, None);
    app.reset_settings();
    assert_eq!(app.meter.sensor_params(), SensorParams::default());
    let _ = std::fs::remove_file(&path);
}

/// Sound > Tone: the beeper's tones, the stock's 2 kHz as it starts; a pick is kept with the settings, and Reset
/// brings back 2 kHz.
#[test]
fn the_beeper_tone_is_a_setting() {
    let path = std::env::temp_dir().join(format!("opendm858-tone-test-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut app = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    assert_eq!(app.beeper_hz, 2000);
    press(&mut app, Action::BeeperTone(3000));
    assert_eq!((app.beeper_hz, app.toast.as_str()), (3000, "Beeper tone: 3 kHz"));
    let again = App::start(CoreMeter::stepped(Profile::Ideal, SIM_INPUT), Some(path.clone()), Clock::System);
    assert_eq!(again.beeper_hz, 3000, "kept");
    app.reset_settings();
    assert_eq!(app.beeper_hz, 2000);
    let _ = std::fs::remove_file(&path);
}

/// A folder of the temp dir as the USB stick: OpenDM858/logs/a.csv and notes.txt in it.
fn files_stick(tag: &str) -> (App, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("opendm858-app-stick-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("OpenDM858/logs")).unwrap();
    std::fs::write(root.join("OpenDM858/logs/a.csv"), b"seq,t\n").unwrap();
    std::fs::write(root.join("notes.txt"), b"hello").unwrap();
    let mut app = clocked();
    app.usb
        .put(Some(crate::app::Stick {
            root: root.clone(),
            name: "KINGSTON".into(),
            free: 14_200_000_000,
            total: 16_000_000_000,
        }))
        .unwrap();
    app.run(Action::FilesOpen);
    (app, root)
}

fn file_names(app: &App) -> Vec<String> {
    app.files_view.list.iter().map(|e| e.name.clone()).collect()
}

/// The stick's Files: folders open, a file's menu opens, Rename takes a free name, Delete takes two taps, and BACK
/// walks up to the section.
#[test]
fn the_stick_files_open_rename_and_delete() {
    use crate::app::settings::Sub;
    let (mut app, root) = files_stick("walk");
    let sub = |app: &App| app.settings_page().and_then(|p| p.sub);
    assert_eq!(sub(&app), Some(Sub::Files));
    assert_eq!(file_names(&app), ["OpenDM858", "notes.txt"], "a folder first");
    app.run(Action::FilesEnter(0));
    assert_eq!(app.page_title(Sub::Files), "OpenDM858");
    app.run(Action::FilesEnter(0));
    app.run(Action::FilesEnter(0));
    assert_eq!((sub(&app), app.files_view.target.as_deref()), (Some(Sub::Files), Some("a.csv")));
    assert!(app.list_open(crate::app::ListKind::FileMenu), "a touch on a file opens its menu");
    // a free name, then one the folder has already (FAT does not tell capitals apart)
    app.files_rename("b.csv").unwrap();
    assert!(root.join("OpenDM858/logs/b.csv").is_file() && !root.join("OpenDM858/logs/a.csv").exists());
    std::fs::write(root.join("OpenDM858/logs/c.csv"), b"").unwrap();
    assert!(app.files_rename("C.CSV").unwrap_err().contains("in this folder already"));
    assert!(app.files_rename("x/y").is_err());
    // Delete: the first tap arms it, the second deletes on a worker; the menu closes
    app.run(Action::FilesDelete);
    assert!(root.join("OpenDM858/logs/b.csv").exists(), "armed only");
    app.run(Action::FilesDelete);
    for _ in 0..50 {
        if !root.join("OpenDM858/logs/b.csv").exists() && app.files_view.deleting.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.measure();
    }
    assert!(!root.join("OpenDM858/logs/b.csv").exists());
    assert_eq!(sub(&app), Some(Sub::Files));
    assert_eq!(file_names(&app), ["c.csv"]);
    // BACK: logs, OpenDM858, the stick's root, then the section
    app.run(Action::SettingsBack);
    assert_eq!(app.page_title(Sub::Files), "OpenDM858");
    app.run(Action::SettingsBack);
    assert_eq!(app.page_title(Sub::Files), "Files");
    app.run(Action::SettingsBack);
    assert_eq!(app.settings_page(), Some(Page::section(SettingsSection::Usb)));
    let _ = std::fs::remove_dir_all(&root);
}

/// The folder the running log is written in is not deleted under it.
#[test]
fn the_running_log_is_not_deleted() {
    let (mut app, root) = files_stick("log");
    app.run(Action::LogToggle);
    assert!(app.is_logging());
    // (its folder's menu: Delete, twice)
    app.run(Action::FilesEnter(0));
    let logs = app.files_view.list.iter().position(|e| e.name == "logs").unwrap();
    app.run(Action::FilesMenu(logs));
    app.run(Action::FilesDelete);
    app.run(Action::FilesDelete);
    assert!(app.toast.contains("stop it first"), "{}", app.toast);
    assert!(root.join("OpenDM858/logs").is_dir());
    app.run(Action::LogToggle);
    let _ = std::fs::remove_dir_all(&root);
}

/// A program has the meter (REMOTE): what changes the measurement is refused with a note, looking stays free, the
/// settings are read and not changed, and LOCAL gives the meter back - unless the program locked it out too.
#[test]
fn a_program_with_the_meter_leaves_the_panel_for_looking() {
    use crate::app::settings::{groups, Kind};
    use opendm858_dmm::scpi::RemoteMode;
    let mut app = clocked();
    app.programs.mode = RemoteMode::Remote;
    app.programs.peers = vec![("10.0.0.9".into(), "VXI-11")];
    app.run(Action::Function(Function::Acv));
    assert_eq!(app.meter.settings().function, Function::Dcv, "the function stays the program's");
    assert_eq!(app.toast, crate::app::PROGRAM_LOCKED);
    app.run(Action::Rate);
    assert_eq!(app.toast, crate::app::PROGRAM_LOCKED);
    // the curtain and the settings open: to look
    app.run(Action::SettingsOpen(Page::section(SettingsSection::Measurement)));
    assert!(app.settings_page().is_some());
    let g = groups(&app, Page::section(SettingsSection::Measurement));
    assert!(g[0].report.as_ref().is_some_and(|(_, t)| t.starts_with("A program controls the meter")));
    let rows: Vec<_> = g.iter().flat_map(|g| g.rows.iter()).collect();
    // (a row that only leads to a page stays: the page's rows are locked in turn)
    let leads = |r: &&&crate::app::settings::Row| matches!(r.kind.action(), Some(Action::SettingsOpen(_)));
    assert!(
        rows.iter().filter(|r| !matches!(r.kind, Kind::Fact { .. }) && !leads(r)).all(|r| r.locked && r.off),
        "every control locked"
    );
    // how the screen looks is the panel's still
    let display = groups(&app, Page::section(SettingsSection::Display));
    assert!(display.iter().flat_map(|g| g.rows.iter()).all(|r| !r.locked));
    // what the curtain says, with LOCAL
    let m = app.messages();
    assert_eq!(m[0].text, "A program at 10.0.0.9 controls the meter");
    assert_eq!(m[0].detail, "over VXI-11; the panel is locked");
    assert_eq!(m[0].command.map(|c| c.1), Some(Action::Local));
    // LOCAL: asked of the loop that runs SCPI
    app.run(Action::Local);
    assert!(app.take_local_ask());
    // a lockout: LOCAL is the program's too
    app.programs.mode = RemoteMode::Lockout;
    app.run(Action::Local);
    assert!(!app.take_local_ask());
    assert!(app.toast.contains("locked LOCAL out"), "{}", app.toast);
    assert_eq!(app.messages()[0].command, None);
    // back with the panel: everything as before
    app.programs.mode = RemoteMode::Local;
    app.run(Action::Function(Function::Acv));
    assert_eq!(app.meter.settings().function, Function::Acv);
}

/// The panel's keys while a program has the meter: SHIFT is LOCAL, every other key says it is locked.
#[test]
fn shift_is_local_while_a_program_has_the_meter() {
    use opendm858_hal::dm858::panel::{get_group, key, Frame};
    let mut app = clocked();
    app.programs.mode = opendm858_dmm::scpi::RemoteMode::Remote;
    let press = |code| Frame::new(get_group::KEYCODE, code, 0x0a);
    let mut shift = false;
    assert_eq!(crate::input::panel::panel_action(&app, press(key::SHIFT), &mut shift), Some(Action::Local));
    assert_eq!(crate::input::panel::panel_action(&app, press(key::DCV), &mut shift), Some(Action::Locked));
    assert!(!shift, "SHIFT no shift then");
}

/// The temperature unit: the read-out comes in it, and the limits set for temperatures keep their meaning.
#[test]
fn the_temperature_unit_takes_the_limits_along() {
    use opendm858_dmm::settings::TempUnit;
    let mut app = clocked();
    app.run(Action::Function(Function::Sensor));
    app.meter.set_limits(opendm858_dmm::core::limits::Limits { lo: 20.0, hi: 30.0, ..app.meter.limits() });
    app.run(Action::TempUnitSet(TempUnit::F));
    assert_eq!(app.meter.settings().temp_unit, TempUnit::F);
    assert!(
        (app.meter.limits().lo - 68.0).abs() < 1e-9 && (app.meter.limits().hi - 86.0).abs() < 1e-9,
        "{} {}",
        app.meter.limits().lo,
        app.meter.limits().hi
    );
    assert_eq!(app.meter.settings().unit(), opendm858_dmm::reading::Unit::DegreeFahrenheit);
    // another function's limits are not temperatures
    app.run(Action::Function(Function::Dcv));
    app.meter.set_limits(opendm858_dmm::core::limits::Limits { lo: 1.0, hi: 2.0, ..app.meter.limits() });
    app.run(Action::TempUnitSet(TempUnit::K));
    assert_eq!((app.meter.limits().lo, app.meter.limits().hi), (1.0, 2.0));
}

#[test]
fn the_lxi_identification_names_the_meter_and_its_addresses() {
    let mut app = clocked();
    app.network.host_name = "meter-a".into();
    app.network.lan = crate::net::LinkStatus { up: true, ip: "10.0.0.7".into() };
    let x = app.lxi_identification();
    assert!(x.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
    assert!(x.contains("<Manufacturer>RIGOL TECHNOLOGIES</Manufacturer>"));
    assert!(x.contains("<InstrumentAddressString>TCPIP::10.0.0.7::INSTR</InstrumentAddressString>"));
    assert!(x.contains("<InstrumentAddressString>TCPIP::10.0.0.7::5025::SOCKET</InstrumentAddressString>"));
    assert!(x.contains("<Hostname>meter-a</Hostname>"));
    assert!(x.contains(&format!("<FirmwareRevision>OpenDM858 {}</FirmwareRevision>", env!("CARGO_PKG_VERSION"))));
    // the elements in the schema's order, each once
    let order = [
        "<Manufacturer>",
        "<Model>",
        "<SerialNumber>",
        "<FirmwareRevision>",
        "<ManufacturerDescription>",
        "<HomepageURL>",
        "<DriverURL>",
        "<UserDescription>",
        "<IdentificationURL>",
        "<Interface ",
        "<LXIVersion>",
    ];
    let at: Vec<usize> = order.iter().map(|t| x.find(t).unwrap_or_else(|| panic!("{t}"))).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    // a name with markup characters stays text
    app.network.host_name = "a<b&c".into();
    assert!(app.lxi_identification().contains("<Hostname>a&lt;b&amp;c</Hostname>"));
}

/// While a measurement runs and the read-out has no reading of the input's path to show, it runs the busy pattern - at
/// once after another function, whose readings start with none (capacitance's window takes seconds to its first), half
/// a second after a range set by hand - a step a frame here, two neighbouring segments of a ring running clockwise;
/// the reading ends it. Held, the meter measures nothing: dashes, and nothing runs.
#[test]
fn a_new_path_without_a_reading_runs_the_busy_pattern() {
    let ring: Vec<u32> = (0..6).map(|s| busy_glyph(s) as u32 - 0xE000).collect();
    assert_eq!(ring, [0x21, 0x03, 0x06, 0x0c, 0x18, 0x30], "f a, a b, b c, c d, d e, e f");
    assert_eq!(busy_glyph(6), busy_glyph(0));
    let mut app = App::with_meter(CoreMeter::stepped(Profile::Dm858, SIM_INPUT));
    app.set_input(23e-6);
    for _ in 0..30 {
        app.measure();
    }
    assert_eq!(app.busy_step(), None, "DC volts read");
    app.run(Action::Function(Function::Cap));
    let mut steps = Vec::new();
    while let Some(s) = app.busy_step() {
        assert_eq!(app.main_text(), text::MEASURING);
        steps.push(s);
        assert!(steps.len() < 80, "no reading: {steps:?}");
        app.measure();
    }
    assert_eq!(app.main_text(), "23.00 µF", "capacitance's first reading ends it: {steps:?}");
    assert!(steps.len() >= 15, "seconds without a reading: {steps:?}");
    assert!(steps[0] <= 1, "from the change on, not half a second later: {steps:?}");
    assert!(steps.windows(2).all(|w| w[1] == w[0] + 1), "a step a frame: {steps:?}");
    // a range by hand keeps the reading for half a second; held, nothing is measured and nothing runs
    app.run(Action::Range(6));
    assert_eq!((app.busy_step(), app.main_text().as_str()), (None, "23.00 µF"));
    for _ in 0..8 {
        app.measure();
    }
    assert!(app.busy_step().is_some(), "the 1 mF range's window warms up");
    app.run(Action::RunHold);
    app.measure();
    assert!(app.meter.is_holding());
    assert_eq!(app.busy_step(), None, "held");
    app.run(Action::Function(Function::Cap));
    app.run(Action::Function(Function::Dcv));
    app.measure();
    assert_eq!((app.busy_step(), app.main_text().as_str()), (None, "---"), "held, nothing measured");
    // a Single measures: the pattern until its reading, which stays on show
    app.run(Action::Function(Function::Cap));
    app.measure();
    assert_eq!((app.busy_step(), app.main_text().as_str()), (None, "---"));
    app.run(Action::Single);
    let mut steps = 0;
    while app.busy_step().is_some() {
        steps += 1;
        assert!(steps < 80, "no reading");
        app.measure();
    }
    assert!(steps >= 10, "a Single's reading takes seconds: {steps} steps");
    assert_eq!(app.main_text(), "23.00 µF");
}

/// A capacitor too small for the range's charge ramp reads as UL - no number, the other way from OL - and the block
/// beside it says why.
#[test]
fn under_the_range_reads_ul_and_says_why() {
    use super::text::{read_parts, trust};
    use opendm858_dmm::core::Status;
    use opendm858_hal::dm858::model::Model::DM858;
    let mut r = Reading::new(0.0, Function::Cap, Range::Index(7), true, 0);
    r.status = Status::UNDERRANGE | Status::OVERLOAD;
    assert_eq!(read_parts(Some(&r), Rate::Slow), (" UL".to_string(), "mF".to_string()));
    assert!(!is_overload(" UL"), "not the overload's colour");
    assert_eq!(
        trust(&r, Rate::Slow, DM858, opendm858_dmm::WarmupState::Settled).text(),
        "Too small | below what this range measures"
    );
}

/// Resistance and the counter are a key each: it measures the variant measuring, else the one last measured; the
/// card's 4W and the counter's other value switch between the two, and the key follows.
#[test]
fn the_shared_keys_remember_their_variant() {
    let mut app = clocked();
    press(&mut app, Action::Key(Function::Ohm2));
    assert_eq!(app.meter.settings().function, Function::Ohm2);
    press(&mut app, Action::FourWire);
    assert_eq!(app.meter.settings().function, Function::Ohm4);
    press(&mut app, Action::Key(Function::Dcv));
    assert_eq!(app.key_function(Function::Ohm2), Function::Ohm4, "the key stands for 4-wire now");
    press(&mut app, Action::Key(Function::Ohm2));
    assert_eq!(app.meter.settings().function, Function::Ohm4);
    press(&mut app, Action::FourWire);
    assert_eq!(app.meter.settings().function, Function::Ohm2);
    // the counter: frequency first, the period after a swap, and again from another function
    press(&mut app, Action::Key(Function::Freq));
    assert_eq!(app.meter.settings().function, Function::Freq);
    press(&mut app, Action::CounterSwap);
    assert_eq!(app.meter.settings().function, Function::Period);
    press(&mut app, Action::Key(Function::Dcv));
    press(&mut app, Action::Key(Function::Freq));
    assert_eq!(app.meter.settings().function, Function::Period);
    // a key's function as a script or a program sets it: the key follows that too
    press(&mut app, Action::Function(Function::Freq));
    press(&mut app, Action::Key(Function::Dcv));
    assert_eq!(app.key_function(Function::Freq), Function::Freq);
    {
        use opendm858_dmm::scpi::{Change, Instrument};
        let mut program = super::Remote { app: &mut app, frame: None };
        program.apply(Change::Function(Function::Ohm4)).unwrap();
        program.apply(Change::Function(Function::Dcv)).unwrap();
    }
    assert_eq!(app.key_function(Function::Ohm2), Function::Ohm4, "4-wire, as the program last measured");
    // the switches only where they belong
    assert!(app.apply(Action::FourWire).is_err() && app.apply(Action::CounterSwap).is_err());
}

/// The Energy view only on the power functions; elsewhere the section shows the trend, and the energy's tab waits.
#[test]
fn the_energy_view_is_the_power_functions() {
    let mut app = clocked();
    press(&mut app, Action::Key(Function::DcPower));
    press(&mut app, Action::Section(Section::Energy));
    assert_eq!(app.section_shown(), Section::Energy);
    press(&mut app, Action::Key(Function::Dcv));
    assert_eq!((app.section, app.section_shown()), (Section::Energy, Section::Trend));
    press(&mut app, Action::Key(Function::AcPower));
    assert_eq!(app.section_shown(), Section::Energy);
}

/// The energy counts while a power function measures; its RESET starts it over and leaves the readings' statistics.
#[test]
fn the_energy_resets_apart_from_the_statistics() {
    let mut app = clocked();
    app.set_power_input(5.0, 0.008);
    press(&mut app, Action::Key(Function::DcPower));
    (0..40).for_each(|_| app.measure());
    let e = app.meter.energy();
    assert!(e.measured_ns > 1_000_000_000 && (e.mean_watts() - 0.04).abs() < 1e-6, "{e:?}");
    let n = app.meter.statistics().n();
    app.run(Action::EnergyReset);
    let after = app.meter.energy();
    assert!(after.measured_ns < 500_000_000 && after.start_ns > e.start_ns, "from the reset on: {after:?}");
    assert!(app.meter.statistics().n() >= n, "the readings' statistics stay");
}
