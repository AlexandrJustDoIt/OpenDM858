// Copyright (C) 2026 Julian Decker
// SPDX-License-Identifier: GPL-2.0-or-later

//! Test scripts for the meter UI: one command per line, run headless, with screenshots and checks.
//!
//!   key NAME            a front-panel key (dcv, acv, dci, aci, 2wr, 4wr, cap, cont, diode, freq, period, sensor,
//!                       auto, up, down, rate, runhold, run, single, math, trig, measure, display, utility, 2nd,
//!                       swap, back, save, help, preset)
//!   calc NAME           math: none, rel, db, dbm, min, max, average, total (same as the Math screen)
//!   second NAME|off     the 2ND measurement: a function name, or off
//!   zero                REL/dB reference from the current reading
//!   readad              read raw HY3131 AD1/AD2 acquisition data and print it (diagnostics)
//!   tap X Y             touch tap at a pixel of the 1024 x 600 screen
//!   press LABEL         touch tap on the control labelled LABEL, the topmost if several: works the same whatever
//!                       the layout (the function row's buttons are DCV, ACV, ...; the menu button is Menu)
//!   dpress LABEL        a double tap on that control (the trend's and the value's zoom: TREND, VALUE)
//!   drag X1 Y1 X2 Y2    a finger pressed at X1 Y1, moved to X2 Y2 in eight steps and lifted there (a slider)
//!   input VALUE         simulated input, in display units (volts, amps, ohms, farads, hertz, degrees), both meters
//!   frames N            N measurements without a control (time passing)
//!   itemp C [MINUTES]   simulated internal temperature: C degrees for the next MINUTES (default one 5 s sample);
//!                       refused on the meter, which reads its SoC sensor
//!   warmup              print the warm-up state, the internal temperature and its drift
//!   shot PATH           write the screen as PNG (PATH relative to the working directory)
//!   expect WHAT VALUE   check: function, range (auto | index N | label TEXT), rate (S|M|F), calc, screen,
//!                       hold (true|false), display (main read-out text, e.g. "100.00 mV"), second (name or off),
//!                       second_display (2ND read-out text), beeper (on|off), toast (contains),
//!                       warmup (unknown|warming|settled), itemp (internal temperature, one decimal, or none),
//!                       overlays (what is open, bottom first: list:range|rate|sensor|size|face|theme, menu:PAGE,
//!                       keyboard, confirm; or none), brightness (percent), remote (local|remote|lockout),
//!                       chart (trend|histogram live|back), bins (the histogram's)
//!   scpi LINE           a SCPI program message, as VXI-11 or the socket would send it (the answer is printed)
//!   echo TEXT           print a line
//!   # ...               comment
//!
//! A failing `expect` stops the script with the line number; the exit status is then 1.
//!
//! `opendm858 --script` starts from the default settings and saves none, unless `OPEN_DM_STATE_PATH` names a settings
//! file. It runs on a simulated clock: each measurement is [`FRAME`] after the one before, so the display smoothing and
//! the trend come out the same on every machine and every run.

use crate::app::{Action, App, MenuPage, Screen};
use crate::input::touch::Touch;
use crate::view::View;
use opendm858_dmm::{Calculation, Function, Range, Rate};

/// The simulated time from one measurement of a script to the next.
pub const FRAME: std::time::Duration = std::time::Duration::from_millis(100);

/// Runs `text` on the screen of this thread (one per thread: Slint's platform is set once); returns the first
/// failure as `line N: message`.
#[cfg(test)]
pub fn run(app: &mut App, text: &str) -> Result<(), String> {
    thread_local! {
        static VIEW: std::cell::RefCell<Option<crate::ui::SlintView>> = const { std::cell::RefCell::new(None) };
    }
    VIEW.with(|v| {
        let mut v = v.borrow_mut();
        let view = v.get_or_insert_with(|| crate::make_view(app, true));
        run_in(app, view, text)
    })
}

/// Runs `text` on `view`; returns the first failure as `line N: message`.
pub fn run_in(app: &mut App, view: &mut dyn View, text: &str) -> Result<(), String> {
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        command(app, view, line).map_err(|e| format!("line {}: {e}: {line}", i + 1))?;
    }
    Ok(())
}

/// One command, as the REPL and the scripts run it.
pub fn line(app: &mut App, view: &mut dyn View, line: &str) -> Result<(), String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return Ok(());
    }
    command(app, view, line)
}

thread_local! {
    /// The SCPI engine of `scpi` lines: one per script (thread), as one VXI-11 client would have it.
    static SCPI: std::cell::RefCell<Option<(std::sync::mpsc::Sender<crate::remote::Msg>, crate::remote::Scpi)>> =
        const { std::cell::RefCell::new(None) };
}

/// A SCPI program message through the engine VXI-11 and the socket use; its answer (empty for a command).
fn scpi(app: &mut App, text: &str) -> Result<String, String> {
    use crate::remote::{Msg, Scpi, Shared};
    SCPI.with(|c| {
        let mut c = c.borrow_mut();
        let (tx, eng) = c.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            (tx, Scpi::new(rx, std::sync::Arc::new(Shared { stb: std::sync::atomic::AtomicU8::new(0) })))
        });
        let (rtx, rrx) = std::sync::mpsc::channel();
        tx.send(Msg::Line { text: text.to_string(), reply: rtx }).map_err(|e| e.to_string())?;
        // a measuring query takes measurements: the engine runs on the frames as on the meter's loop
        for _ in 0..5000 {
            eng.poll(app);
            if let Ok(a) = rrx.try_recv() {
                return Ok(a);
            }
            app.measure();
        }
        Err(format!("scpi {text}: no answer"))
    })
}

fn command(app: &mut App, view: &mut dyn View, line: &str) -> Result<(), String> {
    let w: Vec<&str> = line.split_whitespace().collect();
    let arg = |n: usize| w.get(n).copied().ok_or_else(|| format!("missing argument {n}"));
    match w[0] {
        // PROBE RUSH: three fuses blown at once, to look at its OL screen
        "gameover" => {
            if let Some(g) = app.game.as_mut() {
                g.blow_all();
            }
            if let Some(b) = app.blocks.as_mut() {
                b.overflow();
            }
        }
        "scpi" => {
            let answer = scpi(app, line[w[0].len()..].trim())?;
            if !answer.is_empty() {
                println!("{answer}");
            }
        }
        "key" => app.run(key(arg(1)?).ok_or_else(|| format!("unknown key {}", arg(1).unwrap_or("")))?),
        "theme" => {
            let name = arg(1)?;
            let id = crate::theme::ThemeId::parse(name)
                .ok_or_else(|| format!("unknown theme {name}"))?;
            app.run(Action::Theme(id));
        }
        "calc" => app.run(Action::Calc(calc(arg(1)?)?)),
        "zero" => app.run(Action::Zero),
        "readad" | "ad" => {
            app.run(Action::ReadAd);
            if let Some(ad) = app.ad.as_ref() {
                let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
                println!("AD1: {}  AD2: {}  RAW: {}", hex(ad.ad1()), hex(ad.ad2()), hex(ad.as_slice()));
            } else if !app.toast.is_empty() {
                println!("{}", app.toast);
            }
        }
        "dbg" => {
            // The hardware front end's last decode trace (cap cta/ctb, cal path, ...).
            match app.front.hw_last_debug() {
                Some(d) => println!("{d}"),
                None => println!("dbg: none"),
            }
            if let Some(e) = app.front.hw_last_error() {
                println!("dbg error: {e}");
            }
        }
        "rawcfg" => {
            // Debug: apply an arbitrary HY3131 row + 595 byte:
            // `rawcfg <104 hex chars: 26 {reg,val} pairs> <595 byte hex>`.
            let hex = arg(1)?;
            if hex.len() != 104 {
                return Err("rawcfg: want 104 hex chars (52 bytes)".into());
            }
            let mut row = [0u8; 52];
            for (i, b) in row.iter_mut().enumerate() {
                *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(|_| "rawcfg: bad hex")?;
            }
            let byte = u8::from_str_radix(arg(2)?, 16).map_err(|_| "rawcfg: bad 595 byte")?;
            app.front.apply_raw(row, byte).map_err(|e| format!("rawcfg: {e}"))?;
            println!("rawcfg applied 595={byte:02x}");
        }
        "reg" => {
            // Debug: one HY3131 register - `reg 20 f7` writes, `reg 20` reads back (hex).
            let r = u8::from_str_radix(arg(1)?, 16).map_err(|_| "reg: register is not hex")?;
            if w.len() > 2 {
                let v = u8::from_str_radix(arg(2)?, 16).map_err(|_| "reg: value is not hex")?;
                app.front.write_reg(r, v).map_err(|e| format!("reg: {e}"))?;
                println!("reg {r:02x} = {v:02x}");
            } else {
                let v = app.front.read_reg(r).map_err(|e| format!("reg: {e}"))?;
                println!("reg {r:02x} -> {v:02x}");
            }
        }
        "tap" => {
            let x: i32 = arg(1)?.parse().map_err(|_| "tap X is not a number")?;
            let y: i32 = arg(2)?.parse().map_err(|_| "tap Y is not a number")?;
            view.tap(app, x, y);
        }
        "drag" => {
            let n = |i: usize| -> Result<i32, String> {
                arg(i)?.parse().map_err(|_| format!("drag: argument {i} is not a number"))
            };
            let (x0, y0, x1, y1) = (n(1)?, n(2)?, n(3)?, n(4)?);
            view.touch(app, Touch::Down(x0, y0));
            for k in 1..=8 {
                view.touch(app, Touch::Move(x0 + (x1 - x0) * k / 8, y0 + (y1 - y0) * k / 8));
            }
            view.touch(app, Touch::Up(x1, y1));
        }
        "dpress" => {
            let label = line.trim_start().strip_prefix("dpress").unwrap_or("").trim();
            if label.is_empty() {
                return Err("missing argument 1".into());
            }
            view.double_press(app, label)?;
        }
        "press" => {
            let label = line.trim_start().strip_prefix("press").unwrap_or("").trim();
            if label.is_empty() {
                return Err("missing argument 1".into());
            }
            view.press(app, label)?;
        }
        "second" => {
            let f = match arg(1)?.to_ascii_lowercase().as_str() {
                "off" => None,
                name => Some(function(name).ok_or_else(|| format!("unknown function {name}"))?),
            };
            app.run(Action::Second(f));
        }
        "input" => {
            let v: f64 = arg(1)?.parse().map_err(|_| "input is not a number")?;
            app.set_input(v);
            app.measure();
        }
        "install" => {
            // install PATH: the "Install this update?" question on a file that is already on the meter - what the
            // network upload and `echo install ... > /tmp/opendm858-cmd` end up running.
            app.install_from(arg(1)?)?;
        }
        "model" => {
            use opendm858_hal::dm858::model::{model, set_model, Model};
            match w.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("858") | Some("dm858") => set_model(Model::DM858),
                Some("858e") | Some("dm858e") | Some("e") => set_model(Model::DM858E),
                _ => {}
            }
            println!("model {}", model().name());
        }
        "frames" => {
            let n: u32 = arg(1)?.parse().map_err(|_| "frames is not a number")?;
            for _ in 0..n {
                app.measure_unclocked();
            }
        }
        "itemp" => {
            let c: f64 = arg(1)?.parse().map_err(|_| "itemp: the temperature is not a number")?;
            let minutes: f64 = match w.get(2) {
                Some(m) => m.parse().map_err(|_| "itemp: the minutes are not a number")?,
                None => 0.0,
            };
            app.feed_internal_temp(c, minutes)?;
        }
        "warmup" => println!("{}", app.warmup_text()),
        "shot" => {
            let path = arg(1)?;
            let cv = view.canvas(app);
            std::fs::write(path, opendm858_render::png::png_of(cv)).map_err(|e| format!("{path}: {e}"))?;
            println!("shot {path}");
        }
        "expect" => expect(app, &w[1..])?,
        "echo" => println!("{}", w[1..].join(" ")),
        other => return Err(format!("unknown command {other}")),
    }
    Ok(())
}

fn key(name: &str) -> Option<Action> {
    Some(match name.to_ascii_lowercase().as_str() {
        "dcv" => Action::Function(Function::Dcv),
        "acv" => Action::Function(Function::Acv),
        "dci" => Action::Function(Function::Dci),
        "aci" => Action::Function(Function::Aci),
        "2wr" => Action::Function(Function::Ohm2),
        "4wr" => Action::Function(Function::Ohm4),
        "cap" => Action::Function(Function::Cap),
        "cont" => Action::Function(Function::Cont),
        "diode" => Action::Function(Function::Diode),
        "freq" => Action::Function(Function::Freq),
        "period" => Action::Function(Function::Period),
        "sensor" => Action::Function(Function::Sensor),
        "auto" => Action::Auto,
        "up" => Action::RangeUp,
        "down" => Action::RangeDown,
        "rate" => Action::Rate,
        "runhold" => Action::RunHold,
        "run" => Action::Run,
        "single" => Action::Single,
        "math" => Action::Screen(Screen::Math),
        "trig" => Action::Screen(Screen::Trigger),
        "measure" => Action::Screen(Screen::Functions),
        "display" => Action::MenuOpen(MenuPage::Display),
        "beeper" => Action::Beeper,
        "utility" => Action::MenuToggle,
        "2nd" => Action::Screen(Screen::Second),
        "swap" => Action::Swap,
        "back" => Action::Back,
        "save" => Action::Screen(Screen::Save),
        "help" => Action::Screen(Screen::Help),
        "preset" => Action::Preset,
        "game" => Action::GameStart,
        "rush" => Action::GamePick(0),
        "blocks" => Action::GamePick(1),
        _ => return None,
    })
}

pub fn function_action(name: &str) -> Option<crate::app::Action> {
    function(name).map(crate::app::Action::Function)
}

fn function(name: &str) -> Option<Function> {
    Function::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(name))
}

fn calc(name: &str) -> Result<Calculation, String> {
    let c = match name.to_ascii_lowercase().as_str() {
        "none" => Calculation::None,
        "rel" => Calculation::Rel,
        "db" => Calculation::Db,
        "dbm" => Calculation::Dbm,
        "min" => Calculation::Min,
        "max" => Calculation::Max,
        "average" | "avg" => Calculation::Average,
        "total" => Calculation::Total,
        _ => return Err(format!("unknown calculation {name}")),
    };
    Ok(c)
}

fn expect(app: &App, w: &[&str]) -> Result<(), String> {
    let what = *w.first().ok_or("expect what?")?;
    let rest = w[1..].join(" ");
    let s = app.meter.settings();
    let (got, want) = match what {
        "function" => (s.function.name().to_string(), rest.to_ascii_uppercase()),
        "range" => {
            let got = match s.range {
                Range::Auto => "auto".to_string(),
                Range::Index(i) => format!("index {i}"),
            };
            if let Some(label) = rest.strip_prefix("label ") {
                (app.range_label(), label.to_string())
            } else {
                (got, rest.to_ascii_lowercase())
            }
        }
        "rate" => {
            let c = match s.rate {
                Rate::Slow => "S",
                Rate::Medium => "M",
                Rate::Fast => "F",
            };
            (c.to_string(), rest.to_ascii_uppercase())
        }
        "calc" => (app.meter.calculation().name().to_string(), rest.to_ascii_uppercase()),
        "screen" => (app.screen.name().to_string(), rest.to_ascii_lowercase()),
        "zoom" => (format!("{:?}", app.zoom).to_ascii_lowercase(), rest.to_ascii_lowercase()),
        "menu" => {
            let got = app.menu_page().map_or("none".to_string(), |m| format!("{m:?}").to_ascii_lowercase());
            (got, rest.to_ascii_lowercase())
        }
        "overlays" => (app.overlay_words(), rest.to_ascii_lowercase()),
        "brightness" => (app.brightness.to_string(), rest),
        "remote" => (app.remote.name().to_string(), rest.to_ascii_lowercase()),
        "chart" => (
            format!("{} {}", app.chart.view.name(), if app.chart_live() { "live" } else { "back" }),
            rest.to_ascii_lowercase(),
        ),
        "bins" => (app.chart.bins.to_string(), rest),
        "hold" => (app.meter.is_holding().to_string(), rest.to_ascii_lowercase()),
        "display" => (app.main_text(), rest.clone()),
        "second_display" => (app.second_text(), rest.clone()),
        "second" => {
            let got = app.second.as_ref().map_or("OFF".to_string(), |s| s.meter.settings().function.name().to_string());
            (got, rest.to_ascii_uppercase())
        }
        "beeper" => (if app.beeper { "on" } else { "off" }.to_string(), rest.to_ascii_lowercase()),
        "warmup" => (app.warmup.state().word().to_string(), rest.to_ascii_lowercase()),
        "itemp" => (app.internal_temp_text(), rest.to_ascii_lowercase()),
        "toast" => {
            return if app.toast.contains(&rest) {
                Ok(())
            } else {
                Err(format!("toast is {:?}, expected it to contain {:?}", app.toast, rest))
            };
        }
        other => return Err(format!("unknown check {other}")),
    };
    if got == want {
        Ok(())
    } else {
        Err(format!("{what} is {got:?}, expected {want:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_drives_the_meter_and_checks_it() {
        let mut app = App::new();
        // 10 V sits on the 10 V range (the auto range keeps 10 % overrange); one step up is the 100 V range, which
        // still reads 10 V
        let script = "\
key dcv
input 10
expect function DCV
expect range auto
expect range label AUTO 10 V
expect display 10.000 V
key up
expect range index 3
expect range label 100 V
expect display 10.00 V
key math
expect screen math
calc rel
expect calc REL
key auto
expect calc NONE
expect range auto
";
        run(&mut app, script).unwrap();
    }

    #[test]
    fn a_failing_check_names_its_line() {
        let mut app = App::new();
        let err = run(&mut app, "key dcv\nexpect function ACV\n").unwrap_err();
        assert!(err.starts_with("line 2:"), "{err}");
        assert!(err.contains("ACV"), "{err}");
    }

    #[test]
    fn taps_go_through_the_same_controls_as_the_keys() {
        let mut app = App::new();
        run(&mut app, "press Trigger\nexpect screen trigger\n").unwrap();
        let single = crate::ui::layout::body(&app).into_iter().find(|b| b.label == "Single").unwrap().rect;
        run(&mut app, &format!("tap {} {}\nexpect hold true\n", single.x + 4, single.y + 4)).unwrap();
    }

    #[test]
    fn the_2nd_display_swap_and_the_beeper_are_scriptable() {
        let mut app = App::new();
        run(
            &mut app,
            "key 2nd\nexpect screen second\nsecond acv\nexpect second ACV\ninput 2.5\nexpect second_display 2.500 V\n\
             key display\nexpect menu display\nkey back\nkey beeper\nexpect beeper on\nkey beeper\nexpect beeper off\n",
        )
        .unwrap();
        run(&mut app, "key back\nkey swap\nexpect function ACV\nexpect second DCV\n").unwrap();
    }

    #[test]
    fn the_rate_button_opens_a_dropdown_that_sets_the_rate() {
        let mut app = App::new();
        run(&mut app, "press MEDIUM").unwrap();
        assert!(app.list_open(crate::app::ListKind::Rate));
        run(&mut app, "press FAST\nexpect rate F\n").unwrap();
        assert!(!app.list_open(crate::app::ListKind::Rate));
    }

    #[test]
    fn a_script_on_the_simulated_clock_fills_the_trend_the_same_way_every_run() {
        let trend = || {
            let mut app = App::start(crate::app::Front::sim_default(), None, crate::app::Clock::sim(FRAME));
            run(&mut app, "input 0.05\nframes 20\ninput 0.07\nframes 20\nkey rate\n").unwrap();
            app.trend.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        };
        let first = trend();
        assert!(first.len() >= 30, "{} samples", first.len());
        assert_eq!(first, trend());
    }

    #[test]
    fn the_internal_temperature_and_the_warmup_are_scriptable() {
        let mut app = App::new();
        run(
            &mut app,
            "expect warmup unknown\nexpect itemp none\n\
             itemp 30 5\nitemp 35 5\nexpect warmup warming\nexpect itemp 35.0\n\
             itemp 38.24 10\nexpect warmup settled\nexpect itemp 38.2\n\
             itemp 45 5\nexpect warmup warming\n",
        )
        .unwrap();
        let err = run(&mut app, "itemp warm\n").unwrap_err();
        assert!(err.contains("not a number"), "{err}");
    }

    #[test]
    fn the_reference_read_out_is_checked_as_text() {
        let mut app = App::new();
        run(&mut app, "expect display 100.00 mV\nexpect rate M\nexpect calc NONE\n").unwrap();
    }
}
